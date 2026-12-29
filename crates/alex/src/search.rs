use std::time::{Duration, Instant};

use super::{
    eval::{Evaluator, HYBRID},
    movegen::{GenType, MoveList},
    movepick::{MoveOrdering, MovePicker},
    position::{Position, Repetition},
    tt::{Entry, EvalTable, Table},
    types::{
        get_capture, get_move_type, is_demise, Move, MoveType, PieceType, Value, MAX_PLY,
        VALUE_INF, VALUE_WIN,
    },
};

/// Cumulative counters including retries and interrupted work.
#[derive(Default, Clone, Copy, Debug, serde::Serialize)]
pub struct SearchStats {
    pub qnodes: u64,
    pub qtt_probes: u64,
    pub qtt_cutoffs: u64,
    pub q_futility_prunes: u64,
    pub q_see_prunes: u64,
    pub see_prunes: u64,
    pub correction_updates: u64,
    pub iir_reductions: u64,
    pub probcut_probes: u64,
    pub probcut_verifications: u64,
    pub probcut_cutoffs: u64,
    pub singular_probes: u64,
    pub singular_extensions: u64,
    pub beta_cutoffs: u64,
    pub first_move_cutoffs: u64,
    pub lmr_probes: u64,
    pub lmr_researches: u64,
    pub tt_probes: u64,
    pub tt_hits: u64,
    pub cross_history_cutoffs: u64,
    pub tt_cutoffs: u64,
    pub aspiration_attempts: u64,
    pub fail_low: u64,
    pub fail_high: u64,
}

/// Fractions in [0, 1]. None means no eligible sample was observed.
#[derive(Default, Debug, serde::Serialize)]
pub struct SearchRates {
    pub first_move_cutoff_share: Option<f64>,
    pub lmr_research_rate: Option<f64>,
    pub tt_hit_rate: Option<f64>,
    pub tt_cutoff_rate: Option<f64>,
    pub qtt_cutoff_rate: Option<f64>,
    pub quiescence_share: Option<f64>,
    pub aspiration_failure_rate: Option<f64>,
}

impl SearchInfo {
    /// Ranked root moves, scores and continuations excluding the root move.
    pub fn variations(&self) -> impl Iterator<Item = &(Move, Value, Vec<Move>)> {
        self.ranked.iter().map(|&i| &self.root_moves[i])
    }

    pub fn rates(&self) -> SearchRates {
        let ratio = |a: u64, b: u64| (b != 0).then(|| a as f64 / b as f64);
        let s = &self.stats;
        SearchRates {
            first_move_cutoff_share: ratio(s.first_move_cutoffs, s.beta_cutoffs),
            lmr_research_rate: ratio(s.lmr_researches, s.lmr_probes),
            tt_hit_rate: ratio(s.tt_hits, s.tt_probes),
            tt_cutoff_rate: ratio(s.tt_cutoffs, s.tt_probes),
            qtt_cutoff_rate: ratio(s.qtt_cutoffs, s.qtt_probes),
            quiescence_share: ratio(s.qnodes, self.nodes),
            aspiration_failure_rate: ratio(s.fail_low + s.fail_high, s.aspiration_attempts),
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct Iteration {
    pub depth: usize,
    pub nodes: u64,
    pub cumulative_nodes: u64,
    pub seldepth: usize,
}

// See the timed parameter comparisons in docs/search-experiments.md.
const ASPIRATION_HALF_WIDTH: Value = 80;
const REVERSE_FUTILITY_PER_PLY: Value = 220;
const REVERSE_FUTILITY_ADJUSTMENT: Value = 40;

struct TimeKeeper<'a> {
    cancelled: &'a dyn Fn() -> bool,
    visited: u64,
    static_scores: [Option<Value>; MAX_PLY],
    stats: SearchStats,
    qtable: Option<Table>,
    evaluations: EvalTable,
    evaluator: &'a Evaluator,
    accumulator: Option<Box<crate::nnue::Accumulator<'a>>>,
    limit: u64,
    start: Instant,
    duration: Duration,
    nodes: u64,
    seldepth: usize,
}

impl<'a> TimeKeeper<'a> {
    fn new(duration: Duration, evaluator: &'a Evaluator) -> Self {
        Self {
            evaluator,
            cancelled: &|| false,
            visited: 0,
            static_scores: [None; MAX_PLY],
            stats: SearchStats::default(),
            qtable: None,
            evaluations: EvalTable::default(),
            accumulator: None,
            limit: u64::MAX,
            start: Instant::now(),
            duration,
            nodes: 0,
            seldepth: 0,
        }
    }

    fn expired(&self) -> bool {
        self.start.elapsed() >= self.duration || (self.cancelled)()
    }

    fn evaluate(&mut self, position: &Position) -> Value {
        let slots = if self.limit == u64::MAX {
            1 << 17
        } else {
            1 << 12
        };
        self.evaluations
            .get_or_evaluate(position.table_keys().0, slots, || match self.evaluator {
                Evaluator::Classical(_) => self.evaluator.evaluate(position),
                Evaluator::Neural(network) | Evaluator::Hybrid(network) => {
                    let score = self
                        .accumulator
                        .get_or_insert_with(|| Box::new(network.accumulator()))
                        .evaluate(position);
                    self.evaluator.adjust(position, score)
                }
            })
    }

    fn visit_node(&mut self, ply: usize) -> Option<()> {
        if self.nodes >= self.limit {
            return None;
        }
        self.nodes += 1;
        self.seldepth = self.seldepth.max(ply);
        if self.nodes.is_multiple_of(256) && self.expired() {
            return None;
        }
        Some(())
    }
}

// Share a bounded residual among positions with similar infantry and hands.
// Keep it local to this search and separate from the raw evaluation cache.
struct Corrections(Vec<Value>);

impl Corrections {
    fn new() -> Self {
        Self(vec![0; 1 << 14])
    }

    fn index(p: &Position) -> usize {
        let us = p.side;
        let key = p.pieces_pt_side(PieceType::Light, us)
            ^ p.pieces_pt_side(PieceType::Heavy, us).rotate_left(11)
            ^ p.pieces_pt_side(PieceType::Light, !us).rotate_left(23)
            ^ p.pieces_pt_side(PieceType::Heavy, !us).rotate_left(37)
            ^ (p.hands[us as usize] as u64).rotate_left(19)
            ^ (p.hands[!us as usize] as u64).rotate_left(43)
            ^ (p.crown_sq(us) as u64).rotate_left(7)
            ^ (p.crown_sq(!us) as u64).rotate_left(31);
        (us as usize) << 13 | (key.wrapping_mul(0x9e3779b97f4a7c15) >> 51) as usize
    }

    fn apply(&self, p: &Position, raw: Value) -> Value {
        (raw + self.0[Self::index(p)]).clamp(1 - VALUE_WIN, VALUE_WIN - 1)
    }

    fn learn(
        &mut self,
        p: &Position,
        depth: usize,
        score: Value,
        estimate: Value,
        window: Window,
    ) -> bool {
        // A bound is informative only if it proves the direction of error.
        if score.abs() >= VALUE_WIN
            || (score >= window.beta && score <= estimate)
            || (score <= window.alpha && score >= estimate)
        {
            return false;
        }
        let residual = (i32::from(score) - i32::from(estimate)).clamp(-400, 400);
        let slot = &mut self.0[Self::index(p)];
        let delta = (residual * depth.min(8) as i32 / 32) as Value;
        let next = (*slot + delta).clamp(-160, 160);
        let changed = next != *slot;
        *slot = next;
        changed
    }
}

struct SearchContext<'a> {
    corrections: Corrections,
    singular_busy: bool,
    null_disabled: bool,
    timer: TimeKeeper<'a>,
    ordering: MoveOrdering,
    table: Table,
}

impl SearchContext<'_> {
    fn new(duration: Duration) -> Self {
        Self {
            singular_busy: false,
            null_disabled: false,
            corrections: Corrections::new(),
            ordering: MoveOrdering::new(),
            table: Table::new(),
            timer: TimeKeeper::new(duration, &HYBRID),
        }
    }
}

#[derive(Default)]
pub struct SearchInfo {
    pub stats: SearchStats,
    pub iterations: Vec<Iteration>,
    pub mv: Move,
    pub depth: usize,
    /// Maximum ply visited in the last completed iteration, including quiescence.
    pub seldepth: usize,
    /// Search visits across all iterations, including re-searches and timeouts.
    pub nodes: u64,
    pub nps: u64,
    pub elapsed: Duration,
    /// Occupied transposition table slots in parts per thousand.
    pub hashfull: usize,
    pub value: Value,
    ranked: Vec<usize>,
    /// Scores outside the ranked variations may be upper bounds.
    pub root_moves: Vec<(Move, Value, Vec<Move>)>,
}

impl Repetition {
    pub fn score(self, side: crate::types::Side) -> Value {
        match self {
            Repetition::Draw => 0,
            Repetition::PerpetualCheck { loser } if loser == side => -VALUE_WIN,
            Repetition::PerpetualCheck { .. } => VALUE_WIN,
        }
    }
}

pub fn search(position: &mut Position, time: f64) -> Option<SearchInfo> {
    search_with_progress(position, Some(time), 1, || false, |_| {})
}

/// Publish up to multipv distinct lines after each fully completed depth.
/// None removes the time limit. The depth limit and cancellation still apply.
/// Final counters also include work interrupted by timeout or cancellation.
pub fn search_with_progress(
    position: &mut Position,
    time: Option<f64>,
    multipv: usize,
    cancelled: impl Fn() -> bool,
    report: impl FnMut(&SearchInfo),
) -> Option<SearchInfo> {
    run(
        position,
        multipv,
        || {
            let duration = match time {
                Some(seconds) => Duration::try_from_secs_f64(seconds).ok()?,
                None => Duration::MAX,
            };
            let mut context = SearchContext::new(duration);
            context.timer.cancelled = &cancelled;
            Some(context)
        },
        report,
    )
}

/// Deterministic search for training. Returns None if no iteration completed.
pub fn search_nodes(
    position: &mut Position,
    nodes: u64,
    evaluator: &Evaluator,
) -> Option<SearchInfo> {
    run(
        position,
        1,
        || Some(training_context(nodes, evaluator)),
        |_| {},
    )
}

fn training_context(nodes: u64, evaluator: &Evaluator) -> SearchContext<'_> {
    SearchContext {
        timer: TimeKeeper {
            limit: nodes,
            ..TimeKeeper::new(Duration::MAX, evaluator)
        },
        singular_busy: false,
        null_disabled: false,
        corrections: Corrections::new(),
        ordering: MoveOrdering::new(),
        table: Table::with_slots(1 << 13),
    }
}

/// Return the top k moves at a common, completed depth. A fail-low below
/// the current kth score is sufficient to discard a move, never to sample it.
pub fn search_candidates(
    position: &mut Position,
    nodes: u64,
    k: usize,
    evaluator: &Evaluator,
) -> Vec<(Move, Value)> {
    if position.repetition().is_some() {
        return Vec::new();
    }
    let mut moves = MoveList::new();
    moves.generate(position, GenType::Legal);
    let k = k.min(moves.size);
    if k == 0 {
        return Vec::new();
    }
    let mut context = training_context(nodes, evaluator);
    let mut completed = Vec::new();
    for depth in 1..=MAX_MOVE {
        let node = Node {
            depth,
            ply: 0,
            cut_node: false,
            pv: &[],
        };
        let Some((lines, ranked)) = search_top(&moves, position, &mut context, node, k) else {
            break;
        };
        prioritize(&mut moves, &lines, &ranked);
        completed = ranked
            .into_iter()
            .map(|i| (lines[i].0, lines[i].1))
            .collect();
    }
    completed
}

fn prioritize(moves: &mut MoveList, lines: &RootLines, ranked: &[usize]) {
    for (rank, &index) in ranked.iter().enumerate() {
        let rest = moves.slice_mut(rank);
        let pos = rest.iter().position(|m| m.mv == lines[index].0).unwrap();
        rest[..=pos].rotate_right(1);
    }
}

// A fail-low can tie the kth score but cannot displace a verified line.
fn search_top(
    moves: &MoveList,
    position: &mut Position,
    context: &mut SearchContext,
    node: Node<'_>,
    k: usize,
) -> Option<(RootLines, Vec<usize>)> {
    let mut lines = RootLines::with_capacity(moves.size);
    let mut ranked: Vec<usize> = Vec::with_capacity(k + 1);
    let mut window = Window::FULL;
    for (i, m) in moves.slice(0).iter().enumerate() {
        if context.timer.expired() {
            return None;
        }
        let mut line = Line::new();
        let score = node.search_root_move(position, context, window, m.mv, 0, &mut line)?;
        lines.push((m.mv, score, line));
        if score > window.alpha {
            let rank = ranked.partition_point(|&j| lines[j].1 >= score);
            ranked.insert(rank, i);
            ranked.truncate(k);
            if ranked.len() == k {
                window.alpha = lines[ranked[k - 1]].1;
            }
        }
    }
    Some((lines, ranked))
}

fn run<'a>(
    position: &mut Position,
    multipv: usize,
    start: impl FnOnce() -> Option<SearchContext<'a>>,
    mut report: impl FnMut(&SearchInfo),
) -> Option<SearchInfo> {
    if multipv == 0 || position.repetition().is_some() {
        return None;
    }
    // All wins score VALUE_WIN. Search a proven mate first to win ties,
    // and skip the other moves if only one variation was requested.
    let mate = position.mate_in_one();
    let mut moves = MoveList::new();
    if let Some(mv) = mate.filter(|_| multipv == 1) {
        moves.push(mv);
    } else {
        moves.generate(position, GenType::Legal);
        if moves.size == 0 {
            return None;
        }
        if let Some(mv) = mate {
            let first = moves.slice(0).iter().position(|m| m.mv == mv)?;
            moves.slice_mut(0)[..=first].rotate_right(1);
        }
    }
    let k = multipv.min(moves.size);
    // Keep move generation and table construction outside the thinking time.
    let mut context = start()?;
    let mut pv = Vec::new();
    let mut info = SearchInfo::default();
    for depth in 1..=MAX_MOVE {
        let start_nodes = context.timer.nodes;
        context.timer.seldepth = 0;
        let node = Node {
            depth,
            ply: 0,
            cut_node: false,
            pv: &pv,
        };
        let iteration = if k == 1 {
            search_iteration(&moves, position, &mut context, node, info.value)
                .map(|(lines, index)| (lines, vec![index]))
        } else {
            search_top(&moves, position, &mut context, node, k)
        };
        let Some((lines, ranked)) = iteration else {
            break;
        };
        if context.timer.expired() {
            break;
        }

        info.iterations.push(Iteration {
            depth,
            nodes: context.timer.nodes - start_nodes,
            cumulative_nodes: context.timer.nodes,
            seldepth: context.timer.seldepth,
        });
        prioritize(&mut moves, &lines, &ranked);
        let best = &lines[ranked[0]];
        pv.clear();
        pv.push(best.0);
        pv.extend_from_slice(best.2.as_slice());
        info.depth = depth;
        info.seldepth = context.timer.seldepth;
        info.mv = best.0;
        info.value = best.1;
        info.ranked = ranked;
        info.root_moves.clear();
        info.root_moves.extend(
            lines
                .into_iter()
                .map(|(mv, score, line)| (mv, score, line.as_slice().to_vec())),
        );
        info.update_counters(&context);
        report(&info);
        if mate.is_some() && k == 1 {
            break;
        }
    }
    info.update_counters(&context);
    (info.depth > 0).then_some(info)
}

impl SearchInfo {
    fn update_counters(&mut self, context: &SearchContext) {
        self.stats = context.timer.stats;
        self.elapsed = context.timer.start.elapsed();
        self.nodes = context.timer.nodes;
        self.nps = (self.nodes as f64 / self.elapsed.as_secs_f64()) as u64;
        self.hashfull = context.table.hashfull();
    }
}

const MAX_MOVE: usize = 64;

/// Exclude checks, unresolved tactics and positions with expensive capture trees.
pub fn quiet_for_training(position: &mut Position, evaluator: &Evaluator) -> bool {
    if position.checkers() != 0 || position.repetition().is_some() {
        return false;
    }
    let alpha = evaluator.evaluate(position) + 30;
    let mut timer = TimeKeeper::new(Duration::MAX, evaluator);
    timer.limit = 5000;
    qsearch(position, alpha, alpha + 1, 0, 0, &mut timer).is_some_and(|v| v <= alpha)
}

struct Line {
    moves: [Move; MAX_MOVE],
    size: usize,
}

impl Line {
    fn new() -> Self {
        Line {
            moves: [0; MAX_MOVE],
            size: 0,
        }
    }

    fn as_slice(&self) -> &[Move] {
        &self.moves[..self.size]
    }
}

#[derive(Clone, Copy)]
struct Window {
    alpha: Value,
    beta: Value,
}

impl Window {
    const FULL: Self = Self {
        alpha: -VALUE_INF,
        beta: VALUE_INF,
    };
}

#[derive(Clone, Copy)]
struct Node<'a> {
    depth: usize,
    ply: usize,
    cut_node: bool,
    pv: &'a [Move],
}

enum Probe {
    First,
    Scout(usize),
}

impl Node<'_> {
    // A missing comparison (root or check) gets the usual margins.
    fn improving(self, timer: &TimeKeeper) -> Option<bool> {
        let previous = timer.static_scores[self.ply.checked_sub(2)?]?;
        Some(timer.static_scores[self.ply]? > previous)
    }

    // None means a reverse futility cutoff. Otherwise the first move is
    // always searched, and the limit counts only subsequent quiet moves.
    fn quiet_limit(
        self,
        position: &Position,
        window: Window,
        timer: &mut TimeKeeper,
    ) -> Option<usize> {
        let Window { alpha, beta } = window;
        // Preserve root replies, check evasions and sparse endings where
        // being forced to move can invalidate the static evaluation.
        if self.ply < 2
            || self.depth > 4
            || beta != alpha + 1
            || position.checkers() != 0
            || position.sides[position.side as usize].count_ones() <= 1
            || alpha <= -VALUE_WIN + 1
            || beta >= VALUE_WIN - 1
        {
            return Some(usize::MAX);
        }
        let eval = timer.static_scores[self.ply].unwrap();
        let improving = self.improving(timer);
        let aggressive = self.cut_node && improving == Some(false);
        let margin = REVERSE_FUTILITY_PER_PLY
            + match improving {
                Some(true) => REVERSE_FUTILITY_ADJUSTMENT,
                _ if aggressive => -REVERSE_FUTILITY_ADJUSTMENT,
                _ => 0,
            };
        if eval >= beta + margin * self.depth as Value {
            None
        } else if eval.saturating_add(240 * self.depth as Value) <= alpha {
            Some(self.depth)
        } else {
            Some((3 + self.depth * self.depth) / if aggressive { 2 } else { 1 })
        }
    }

    // A pass is useful only when the opponent cannot refute the static
    // advantage. Disable nested passes throughout the probe and verification.
    fn null_cutoff(
        self,
        position: &mut Position,
        window: Window,
        context: &mut SearchContext,
    ) -> Option<bool> {
        let Window { alpha, beta } = window;
        let mobile = position.pieces_side(position.side) & !position.pieces_pt(PieceType::Arrow);
        if context.null_disabled
            || self.depth < 5
            || self.ply < 2
            || beta != alpha + 1
            || alpha <= -VALUE_WIN + 1
            || beta >= VALUE_WIN - 1
            || position.checkers() != 0
            || mobile.count_ones() < 4
            || context.timer.static_scores[self.ply]
                .unwrap_or_else(|| context.timer.evaluate(position))
                < beta
        {
            return Some(false);
        }

        let depth = self.depth - 3 - self.depth / 5;
        context.null_disabled = true;
        context.ordering.set_previous(self.ply + 1, None);
        let probe = search_node(
            &mut position.null_position(),
            -beta,
            -alpha,
            Node {
                depth,
                ply: self.ply + 1,
                cut_node: false,
                pv: &[],
            },
            context,
            &mut Line::new(),
        );
        let result = match probe {
            None => None,
            Some(score) if -score < beta => Some(false),
            Some(_) if self.depth < 8 => Some(true),
            Some(_) => search_node(
                position,
                alpha,
                beta,
                Node {
                    depth: depth + 1,
                    ..self
                },
                context,
                &mut Line::new(),
            )
            .map(|score| score >= beta),
        };
        context.null_disabled = false;
        result
    }

    // Search every alternative at the exclusion node without probing or
    // overwriting the unrestricted bound. Allow one extension per path.
    fn singular(
        self,
        position: &mut Position,
        context: &mut SearchContext,
        entry: Entry,
        mv: Move,
    ) -> Option<bool> {
        if self.depth < 6
            || self.depth + self.ply >= MAX_MOVE
            || context.singular_busy
            || context.null_disabled
        {
            return Some(false);
        }
        let Some(score) = entry.singular_score(position.table_keys().1, self.depth, mv) else {
            return Some(false);
        };
        let threshold = score - 24 * self.depth as Value;
        if threshold <= -VALUE_WIN + 1 {
            return Some(false);
        }
        context.timer.stats.singular_probes += 1;
        let probe = Node {
            depth: (self.depth - 1) / 2,
            pv: &[],
            cut_node: false,
            ..self
        };
        let saved = context.timer.static_scores[self.ply];
        context.singular_busy = true;
        let alternative = normal_search(
            position,
            threshold - 1,
            threshold,
            probe,
            context,
            &mut Line::new(),
            Some(mv),
        );
        context.singular_busy = false;
        context.timer.static_scores[self.ply] = saved;
        Some(alternative? < threshold)
    }

    // A tactical scout must clear a raised threshold twice. Do not publish
    // the result as a full-depth table bound.
    fn probcut(
        self,
        position: &mut Position,
        window: Window,
        context: &mut SearchContext,
    ) -> Option<bool> {
        let Window { alpha, beta } = window;
        if self.depth < 5
            || self.ply < 2
            || beta != alpha + 1
            || position.checkers() != 0
            || alpha <= -VALUE_WIN
            || beta >= VALUE_WIN - 300
            || context.null_disabled
        {
            return Some(false);
        }
        let threshold = beta + 300;
        let mut picker = MovePicker::qsearch();
        while let Some(mv) = picker.next_move(position) {
            if is_demise(mv) || get_capture(mv) == PieceType::None || !position.is_legal(mv) {
                continue;
            }
            position.do_move(mv, None);
            let ply = self.ply + 1;
            context.timer.visited |= crate::position::history_bit(position.table_keys().0);
            if position.search_repetition(ply).is_some() {
                context.timer.visited = u64::MAX;
                position.undo_move(mv);
                continue;
            }
            context.timer.stats.probcut_probes += 1;
            let result = qsearch(
                position,
                -threshold,
                1 - threshold,
                0,
                ply,
                &mut context.timer,
            )
            .and_then(|v| {
                if -v < threshold {
                    return Some(false);
                }
                context.timer.stats.probcut_verifications += 1;
                context.ordering.set_previous(ply, Some(mv));
                let child = Node {
                    depth: self.depth - 4,
                    ply,
                    pv: &[],
                    cut_node: false,
                };
                search_node(
                    position,
                    -threshold,
                    1 - threshold,
                    child,
                    context,
                    &mut Line::new(),
                )
                .map(|v| -v >= threshold)
            });
            position.undo_move(mv);
            if result? {
                context.timer.stats.probcut_cutoffs += 1;
                return Some(true);
            }
        }
        Some(false)
    }

    // Scale with depth and move number. Give special moves and wide
    // windows one extra ply each, and always leave at least one reply.
    fn reduction(self, mv: Move, index: usize, pv_node: bool, history: i32) -> usize {
        if self.depth < 3 || index == 0 {
            return 0;
        }
        let special = get_move_type(mv) != MoveType::Normal;
        let scale = self.depth * (index + 1);
        let reduction =
            2 + usize::from(scale >= 36) + usize::from(scale >= 100) + usize::from(scale >= 240);
        // Trust a history score only after repeated updates.
        // A promising reply gets extra depth even in a scout window.
        let adjustment = 128;
        let extra = usize::from(history <= -adjustment && !pv_node);
        let protected =
            usize::from(pv_node) + usize::from(special) + usize::from(history >= adjustment);
        (reduction + extra)
            .saturating_sub(protected)
            .min(4)
            .min(self.depth - 2)
    }

    fn search_root_move(
        self,
        position: &mut Position,
        context: &mut SearchContext,
        window: Window,
        mv: Move,
        index: usize,
        line: &mut Line,
    ) -> Option<Value> {
        let mode = if index == 0 {
            Probe::First
        } else {
            Probe::Scout(0)
        };
        position.do_move(mv, None);
        let score = self.search_child(position, context, window, mv, mode, line);
        position.undo_move(mv);
        score
    }

    // Search the first candidate with the full window. Later candidates only
    // need to beat alpha before we spend time finding their exact score.
    fn search_child(
        self,
        position: &mut Position,
        context: &mut SearchContext,
        window: Window,
        mv: Move,
        mode: Probe,
        line: &mut Line,
    ) -> Option<Value> {
        let Window { alpha, beta } = window;
        context.ordering.set_previous(self.ply + 1, Some(mv));
        let child = Node {
            depth: self.depth - 1,
            ply: self.ply + 1,
            cut_node: beta == alpha + 1 && !self.cut_node,
            pv: self.pv.strip_prefix(&[mv]).unwrap_or_default(),
        };
        let mut probe = |upper: Value, node: Node<'_>, context: &mut SearchContext| {
            search_node(position, -upper, -alpha, node, context, line).map(|v| -v)
        };
        let Probe::Scout(reduction) = mode else {
            return probe(beta, child, context);
        };
        let scout = Node {
            depth: child.depth - reduction,
            cut_node: true,
            ..child
        };
        if reduction > 0 {
            context.timer.stats.lmr_probes += 1;
        }
        let mut score = probe(alpha + 1, scout, context)?;
        // Verify any reduced fail-high before accepting a cutoff.
        if reduction > 0 && score > alpha {
            context.timer.stats.lmr_researches += 1;
            score = probe(
                alpha + 1,
                Node {
                    cut_node: !self.cut_node,
                    ..child
                },
                context,
            )?;
        }
        if score > alpha && score < beta {
            probe(beta, child, context)
        } else {
            Some(score)
        }
    }
}

type RootLines = Vec<(Move, Value, Line)>;

fn search_iteration(
    moves: &MoveList,
    position: &mut Position,
    context: &mut SearchContext,
    node: Node<'_>,
    previous: Value,
) -> Option<(RootLines, usize)> {
    let mut margin = ASPIRATION_HALF_WIDTH;
    let mut window = if node.depth < 4 {
        Window::FULL
    } else {
        Window {
            alpha: previous.saturating_sub(margin).max(-VALUE_INF),
            beta: previous.saturating_add(margin).min(VALUE_INF),
        }
    };
    loop {
        let lines = search_root(moves, position, context, node, window)?;
        if node.depth >= 4 {
            context.timer.stats.aspiration_attempts += 1;
        }
        // Keep the first move on ties. A later score may be an upper bound.
        let (index, best) = lines
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, entry)| entry.1)?;
        if best.1 <= window.alpha && window.alpha > -VALUE_INF {
            context.timer.stats.fail_low += 1;
            window.alpha = best.1.saturating_sub(margin).max(-VALUE_INF);
        } else if best.1 >= window.beta && window.beta < VALUE_INF {
            context.timer.stats.fail_high += 1;
            window.beta = best.1.saturating_add(margin).min(VALUE_INF);
        } else {
            return Some((lines, index));
        }
        // An out-of-window score is only a bound. Widen the failed side
        // and retry this depth before publishing any result.
        margin = margin.saturating_mul(2);
    }
}

fn search_root(
    moves: &MoveList,
    position: &mut Position,
    context: &mut SearchContext,
    node: Node<'_>,
    mut window: Window,
) -> Option<RootLines> {
    let mut vec = Vec::with_capacity(moves.size);
    for i in 0..moves.size {
        if context.timer.expired() {
            return None;
        }
        let mut line = Line::new();
        let mv = moves.at(i).mv;
        let ev = node.search_root_move(position, context, window, mv, i, &mut line)?;
        vec.push((mv, ev, line));
        window.alpha = window.alpha.max(ev);
        if window.alpha >= window.beta {
            break;
        }
    }

    Some(vec)
}

fn search_node(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    node: Node<'_>,
    context: &mut SearchContext,
    pline: &mut Line,
) -> Option<Value> {
    let Node { depth, ply, .. } = node;
    pline.size = 0;
    // Count the horizon node only once, in qsearch.
    if depth == 0 {
        return qsearch(position, alpha, beta, 0, ply, &mut context.timer);
    }
    let parent = std::mem::replace(
        &mut context.timer.visited,
        crate::position::history_bit(position.table_keys().0),
    );
    let result = normal_search(position, alpha, beta, node, context, pline, None);
    context.timer.visited |= parent;
    result
}

fn normal_search(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    node: Node<'_>,
    context: &mut SearchContext,
    pline: &mut Line,
    excluded: Option<Move>,
) -> Option<Value> {
    let Node { depth, ply, pv, .. } = node;
    context.timer.visit_node(ply)?;
    if let Some(result) = position.search_repetition(ply) {
        context.timer.visited = u64::MAX;
        return Some(result.score(position.side));
    }
    let (key, history_key) = position.table_keys();
    let hit = if excluded.is_none() {
        context.timer.stats.tt_probes += 1;
        context.table.probe(key)
    } else {
        None
    };
    context.timer.stats.tt_hits += u64::from(hit.is_some());
    if let Some((value, changed)) =
        hit.and_then(|entry| entry.scout_cutoff(position, depth, alpha, beta))
    {
        context.timer.visited |= hit.unwrap().visited;
        context.timer.stats.cross_history_cutoffs += u64::from(changed);
        context.timer.stats.tt_cutoffs += 1;
        return Some(value);
    }
    // A stored search already tested for mate. Singular verification must
    // never return a win from the move it is excluding.
    if excluded.is_none() && hit.is_none() && position.checkers() == 0 {
        if let Some(mv) = position.mate_in_one() {
            pline.moves[0] = mv;
            pline.size = 1;
            return Some(VALUE_WIN);
        }
    }
    // A deep scout with no ordering hint gets a smaller budget. Propagate
    // the effective depth to every pruning rule and the stored bound.
    let node = if excluded.is_none()
        && depth >= 5
        && ply >= 2
        && beta == alpha + 1
        && alpha > -VALUE_WIN
        && beta < VALUE_WIN
        && hit.is_none()
        && pv.is_empty()
        && position.checkers() == 0
    {
        context.timer.stats.iir_reductions += 1;
        Node {
            depth: depth - 1,
            ..node
        }
    } else {
        node
    };
    let depth = node.depth;
    let original_alpha = alpha;

    let mut line = Line::new();

    let mut bestvalue = -VALUE_INF;
    let mut alpha = alpha;

    let mut picker =
        MovePicker::for_search(position, pv.first().copied(), hit.map(|entry| entry.mv));
    let mut best_move = None;
    let mut index = 0;
    let mut quiets = 0;
    let in_check = position.checkers() != 0;
    let estimate = (!in_check).then(|| {
        context
            .corrections
            .apply(position, context.timer.evaluate(position))
    });
    context.timer.static_scores[ply] = estimate;
    let mut best_quiet = false;
    let pv_node = beta != alpha + 1;
    let mut quiet_limit = usize::MAX;
    while let Some(mv) = picker.next_ordered(position, Some((&context.ordering, ply))) {
        if excluded == Some(mv) || !position.is_legal(mv) {
            continue;
        }

        // Wait for a legal move: even outside check, immobility is a loss.
        let mut extend = false;
        if index == 0 && excluded.is_none() {
            let Some(limit) =
                node.quiet_limit(position, Window { alpha, beta }, &mut context.timer)
            else {
                return Some(beta);
            };
            quiet_limit = limit;
            if node.null_cutoff(position, Window { alpha, beta }, context)?
                || node.probcut(position, Window { alpha, beta }, context)?
            {
                return Some(beta);
            }
            if let Some(entry) = hit {
                extend = node.singular(position, context, entry, mv)?;
            }
        }

        if quiets >= quiet_limit && bestvalue > -VALUE_WIN {
            if let Some(key) = position.skippable_key(mv) {
                context.timer.visited |= crate::position::history_bit(key);
                continue;
            }
        }
        position.do_move(mv, None);
        // Preserve the first legal reply and any move that could escape a
        // proven loss. SEE uses the board after the capture (including shots).
        if excluded.is_none()
            && index > 0
            && !pv_node
            && depth <= 3
            && ply >= 2
            && bestvalue > -VALUE_WIN
            && alpha > -VALUE_WIN
            && beta < VALUE_WIN
            && !in_check
            && position.checkers() == 0
            && !is_demise(mv)
            && get_capture(mv) != PieceType::None
            && crate::see::losing_capture(position, mv)
            && position.search_repetition(ply + 1).is_none()
        {
            context.timer.visited |= crate::position::history_bit(position.table_keys().0);
            context.timer.stats.see_prunes += 1;
            position.undo_move(mv);
            continue;
        }
        let quiet = !in_check
            && position.checkers() == 0
            && get_capture(mv) == PieceType::None
            && !is_demise(mv);
        let mode = if index == 0 {
            Probe::First
        } else if quiet && excluded.is_none() {
            quiets += 1;
            if quiets > quiet_limit
                && bestvalue > -VALUE_WIN
                && position.search_repetition(ply + 1).is_none()
            {
                context.timer.visited |= crate::position::history_bit(position.table_keys().0);
                position.undo_move(mv);
                continue;
            }
            // The move is already made. History belongs to its mover.
            let history = context.ordering.quiet_score(!position.side, ply, mv);
            Probe::Scout(node.reduction(mv, index, pv_node, history))
        } else {
            Probe::Scout(0)
        };
        let effective = if extend {
            context.timer.stats.singular_extensions += 1;
            context.singular_busy = true;
            Node {
                depth: depth + 1,
                ..node
            }
        } else {
            node
        };
        let score = effective.search_child(
            position,
            context,
            Window { alpha, beta },
            mv,
            mode,
            &mut line,
        );
        if extend {
            context.singular_busy = false;
        }
        // Unwind even on timeout during a full-depth re-search.
        position.undo_move(mv);
        let ev = score?;
        index += 1;

        if ev > bestvalue {
            bestvalue = ev;
            best_move = Some(mv);
            best_quiet = quiet;
        }
        if ev > alpha {
            alpha = ev;
            if alpha < beta {
                pline.moves[0] = mv;
                pline.moves[1..=line.size].copy_from_slice(line.as_slice());
                pline.size = line.size + 1;
            }
        }
        if excluded.is_none() && !in_check && (alpha >= beta || !pv_node) {
            context
                .ordering
                .record_probe(position, ply, depth, mv, alpha >= beta);
        }
        if alpha >= beta {
            context.timer.stats.beta_cutoffs += 1;
            context.timer.stats.first_move_cutoffs += u64::from(index == 1);
            break;
        }
    }

    if excluded.is_some() {
        return Some(bestvalue.max(-VALUE_WIN));
    }
    if let Some(mv) = best_move {
        if best_quiet
            && depth >= 2
            && !position.synthetic_history()
            && context.timer.visited != u64::MAX
            && context.corrections.learn(
                position,
                depth,
                bestvalue,
                estimate.unwrap(),
                Window {
                    alpha: original_alpha,
                    beta,
                },
            )
        {
            context.timer.stats.correction_updates += 1;
        }
        let mut entry = Entry::new(key, history_key, depth, mv, bestvalue, original_alpha, beta);
        if !position.synthetic_history() {
            entry.visited = context.timer.visited;
        }
        context.table.store(entry);
        Some(bestvalue)
    } else {
        Some(-VALUE_WIN)
    }
}

fn qsearch(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    ply: usize,
    base: usize,
    keeper: &mut TimeKeeper,
) -> Option<Value> {
    if keeper.nodes < keeper.limit {
        keeper.stats.qnodes += 1;
    }
    keeper.visit_node(base + ply)?;
    keeper.visited |= crate::position::history_bit(position.table_keys().0);
    if let Some(result) = position.search_repetition(base + ply) {
        keeper.visited = u64::MAX;
        return Some(result.score(position.side));
    }
    if ply >= MAX_PLY {
        return Some(0);
    }

    // The opponent can stand pat after a non-checking capture. This gives
    // a real upper bound for the mover even when the network values a
    // capture far above its material gain. Avoid a table write in this case.
    let stand_pat = if position.checkers() == 0 {
        keeper.evaluate(position)
    } else {
        -VALUE_INF
    };
    if stand_pat >= beta {
        if ply > 0 && beta == alpha + 1 {
            keeper.stats.q_futility_prunes += 1;
        }
        return Some(stand_pat);
    }

    // Only reuse selective bounds in other zero-window probes.
    let (key, history) = position.table_keys();
    let scout = beta == alpha + 1;
    if scout {
        keeper.stats.qtt_probes += 1;
        if let Some(entry) = keeper.qtable.as_ref().and_then(|table| table.probe(key)) {
            if let Some(value) = entry.cutoff(history, 0, alpha, beta) {
                keeper.stats.qtt_cutoffs += 1;
                keeper.visited |= entry.visited;
                return Some(value);
            }
        }
    }
    // A stand-pat or table cutoff already proves the requested bound.
    // In check the tactical picker searches every legal evasion.
    if position.checkers() == 0 && position.mate_in_one().is_some() {
        return Some(VALUE_WIN);
    }
    let parent = std::mem::take(&mut keeper.visited);
    let result = quiescence_moves(
        position,
        Window { alpha, beta },
        stand_pat,
        ply,
        base,
        keeper,
    );
    if let Some(value) = result.filter(|_| scout) {
        let mut entry = Entry::new(key, history, 0, 0, value, alpha, beta);
        entry.visited = keeper.visited;
        let slots = if keeper.limit == u64::MAX {
            1 << 17
        } else {
            1 << 12
        };
        keeper
            .qtable
            .get_or_insert_with(|| Table::with_slots(slots))
            .store(entry);
    }
    keeper.visited |= parent;
    result
}

fn quiescence_moves(
    position: &mut Position,
    window: Window,
    mut best: Value,
    ply: usize,
    base: usize,
    keeper: &mut TimeKeeper,
) -> Option<Value> {
    let Window { alpha, beta } = window;
    let in_check = position.checkers() != 0;
    let mut alpha = alpha.max(best);
    let mut picker = MovePicker::qsearch();
    while let Some(mv) = picker.next_move(position) {
        if !position.is_legal(mv) {
            continue;
        }
        position.do_move(mv, None);
        if !in_check
            && beta == alpha + 1
            && !is_demise(mv)
            && position.checkers() == 0
            && alpha > -VALUE_WIN
            && beta < VALUE_WIN
            && crate::see::losing_capture(position, mv)
            && position.search_repetition(base + ply + 1).is_none()
        {
            keeper.stats.q_see_prunes += 1;
            keeper.visited |= crate::position::history_bit(position.table_keys().0);
            position.undo_move(mv);
            continue;
        }
        let child = qsearch(position, -beta, -alpha, ply + 1, base, keeper);
        position.undo_move(mv);
        best = best.max(-child?);
        alpha = alpha.max(best);
        if alpha >= beta {
            break;
        }
    }

    // Only a checked position without legal evasions has no candidate score.
    Some(if best == -VALUE_INF { -VALUE_WIN } else { best })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::eval::{eval, DEFAULT, STAGE5};

    const START: &str = crate::position::INITIAL;

    const KNIGHT: &str = "8/4k3/8/8/3N4/8/8/K7 b - 0 0";
    const CHECKS: [&str; 4] = ["D4F5", "E7E6", "F5D4", "E6E7"];
    const QUIET: [&str; 4] = ["A1A2", "E7D7", "A2A1", "D7E7"];

    fn play(p: &mut Position, moves: &[&str]) {
        for name in moves {
            let mv = p.read_move(name.to_string()).unwrap();
            let mut legal = MoveList::new();
            legal.generate(p, GenType::Legal);
            assert!(legal.slice(0).iter().any(|m| m.mv == mv), "{name} at {p}");
            p.do_move(mv, None);
        }
    }

    #[test]
    fn repetition_requires_three_occurrences_at_or_before_root() {
        let mut p: Position = KNIGHT.parse().unwrap();
        play(&mut p, &QUIET);
        assert_eq!(p.repetition(), None);
        assert_eq!(p.search_repetition(3), None);
        assert_eq!(p.search_repetition(4), None);
        play(&mut p, &QUIET[..1]);
        assert_eq!(p.search_repetition(5), Some(Repetition::Draw));
        assert_eq!(p.repetition(), None);
        play(&mut p, &QUIET[1..]);
        assert_eq!(p.repetition(), Some(Repetition::Draw));
        assert!(search_nodes(&mut p, 500, &DEFAULT).is_none());
        assert!(search_candidates(&mut p, 500, 1, &DEFAULT).is_empty());
    }

    #[test]
    fn interrupted_checks_draw_even_if_the_final_cycle_is_all_checks() {
        let mut p: Position = KNIGHT.parse().unwrap();
        play(&mut p, &QUIET);
        play(&mut p, &CHECKS);
        assert_eq!(p.repetition(), Some(Repetition::Draw));
        assert_eq!(p.search_repetition(5), Some(Repetition::Draw));
    }

    #[test]
    fn perpetual_check_loses_for_the_checker_in_both_searches() {
        use crate::types::Side;
        let mut p: Position = KNIGHT.parse().unwrap();
        play(&mut p, &CHECKS);
        play(&mut p, &CHECKS[..1]);
        let mut context = training_context(100, &DEFAULT);
        let mut line = Line::new();
        // White is checked. The first occurrence was one ply below the root.
        for depth in [0, 1] {
            let node = Node {
                depth,
                ply: 5,
                cut_node: false,
                pv: &[],
            };
            assert_eq!(
                search_node(&mut p, -VALUE_INF, VALUE_INF, node, &mut context, &mut line),
                Some(VALUE_WIN)
            );
        }
        assert_eq!(context.timer.nodes, 2);
        assert!(context.table.probe(p.zobrist_key()).is_none());
        assert_eq!(p.repetition(), None);
        play(&mut p, &CHECKS[1..]);
        assert_eq!(
            p.repetition(),
            Some(Repetition::PerpetualCheck { loser: Side::Black })
        );
        assert_eq!(
            qsearch(&mut p, -VALUE_INF, VALUE_INF, 0, 1, &mut context.timer),
            Some(-VALUE_WIN)
        );
    }

    #[test]
    fn root_move_can_win_by_escaping_the_last_check() {
        let mut p: Position = KNIGHT.parse().unwrap();
        play(&mut p, &CHECKS);
        play(&mut p, &CHECKS[..3]);
        let winning_move = p.read_move(CHECKS[3].into()).unwrap();
        let original = p.clone();
        let info = search_nodes(&mut p, 500, &DEFAULT).unwrap();
        assert_eq!((info.mv, info.value), (winning_move, VALUE_WIN));
        assert!(p == original);
    }

    #[test]
    fn timed_search_uses_hybrid_and_preserves_the_classical_baseline() {
        let position: Position = START.parse().unwrap();
        let mut context = SearchContext::new(Duration::MAX);
        assert!(std::ptr::eq(context.timer.evaluator, &*HYBRID));
        let stage6 =
            crate::nnue::Network::load(include_bytes!("../../../training/nnue/stage6.nnue"))
                .unwrap();
        assert_eq!(
            context.timer.evaluate(&position),
            stage6.evaluate(&position)
        );
        assert!(context.timer.accumulator.is_some());
        assert!(matches!(*DEFAULT, Evaluator::Classical(_)));
    }

    #[test]
    fn incremental_search_distinguishes_saturated_endgames() {
        // Before and after White advances the H-file heavy infantry.
        let before: Position = "n1ak1h2/n1hpha2/2hl3h/1l4a1/1b1n4/2ngghL1/4h1G1/6GK w R3l5h 0 0"
            .parse()
            .unwrap();
        let after: Position = "n1ak1h2/n1hpha2/2hl4/1l4a1/1b1n3h/2ngghL1/4h2G/6GK w R3l5h 0 0"
            .parse()
            .unwrap();
        assert_eq!(STAGE5.evaluate(&before), STAGE5.evaluate(&after));
        let mut context = SearchContext::new(Duration::MAX);
        let first = context.timer.evaluate(&before);
        let second = context.timer.evaluate(&after);
        assert_eq!(first, HYBRID.evaluate(&before));
        assert_eq!(second, HYBRID.evaluate(&after));
        assert!(second > first);
    }

    #[test]
    fn multipv_reports_complete_legal_lines_and_keeps_the_last_depth_on_timeout() {
        let mut p: Position = START.parse().unwrap();
        let original = p.clone();
        let mut completed = Vec::new();
        let result = run(
            &mut p,
            4,
            || Some(training_context(5000, &DEFAULT)),
            |info| {
                assert_eq!(info.depth, completed.len() + 1);
                let lines: Vec<_> = info.variations().cloned().collect();
                assert_eq!(lines.len(), 4);
                assert_eq!((lines[0].0, lines[0].1), (info.mv, info.value));
                assert!(lines.windows(2).all(|pair| pair[0].1 >= pair[1].1));
                for (i, (mv, _, replies)) in lines.iter().enumerate() {
                    assert!(lines[..i].iter().all(|other| other.0 != *mv));
                    let mut replay = original.clone();
                    for &m in std::iter::once(mv).chain(replies) {
                        assert!(replay.playable_moves().contains(&m));
                        replay.do_move(m, None);
                    }
                    if info.depth == 2 {
                        assert_eq!(replies.len(), 1);
                    }
                }
                completed.push(lines);
            },
        )
        .unwrap();
        assert!(completed.len() >= 2);
        assert_eq!(result.depth, completed.len());
        assert_eq!(
            result.variations().cloned().collect::<Vec<_>>(),
            completed.pop().unwrap()
        );
        assert!(result.nodes > result.iterations.last().unwrap().cumulative_nodes);
        // Captures can reorder pieces of the same type when undone.
        assert_eq!(p.to_string(), START);
        assert_eq!(p.table_keys(), original.table_keys());
        assert!(p.states == original.states);
        assert_eq!(p.effects, original.effects);
        assert_eq!(p.boards, original.boards);
        assert_eq!(p.piece_count, original.piece_count);
    }

    #[test]
    fn multipv_caps_the_count_and_prioritizes_mate() {
        let mut p: Position = "k7/3N4/1K6/3N4/8/8/8/8 b - 0 0".parse().unwrap();
        let mate = p.mate_in_one().unwrap();
        let count = p.playable_moves().len();
        let stop = std::cell::Cell::new(false);
        let info =
            search_with_progress(&mut p, None, usize::MAX, || stop.get(), |_| stop.set(true))
                .unwrap();
        assert_eq!(info.depth, 1);
        assert_eq!(info.mv, mate);
        assert_eq!(info.value, VALUE_WIN);
        assert_eq!(info.variations().count(), count);
    }

    #[test]
    fn candidates_match_the_top_four_full_window_scores() {
        for evaluator in [&*DEFAULT, &*STAGE5] {
            check_candidates(evaluator);
        }
    }

    fn check_candidates(evaluator: &Evaluator) {
        let mut p: Position = START.parse().unwrap();
        let mut moves = MoveList::new();
        moves.generate(&p, GenType::Legal);
        let mut expected = Vec::new();
        let mut timer = TimeKeeper::new(Duration::MAX, evaluator);
        for m in moves.slice(0) {
            p.do_move(m.mv, None);
            let value = -qsearch(&mut p, -VALUE_INF, VALUE_INF, 0, 1, &mut timer).unwrap();
            p.undo_move(m.mv);
            expected.push((m.mv, value));
        }
        expected.sort_by_key(|&(_, value)| -value);
        assert_eq!(
            search_candidates(&mut p, timer.nodes, 4, evaluator),
            expected[..4]
        );
        assert_eq!(p.to_string(), START);
        assert!(search_candidates(&mut p, 1, 4, evaluator).is_empty());
        assert_eq!(p.to_string(), START);
    }

    #[test]
    fn node_budget_restores_position_and_uses_selected_evaluator() {
        let mut position: Position = START.parse().unwrap();
        assert!(search_nodes(&mut position, 1, &DEFAULT).is_none());
        assert_eq!(position.to_string(), START);
        let zero = Evaluator::new([0; 19]);
        let run = || {
            let mut p = START.parse().unwrap();
            let info = search_nodes(&mut p, 1234, &zero).unwrap();
            assert_eq!(p.to_string(), START);
            assert_eq!(info.nodes, 1234);
            assert_eq!(info.value, 0);
            (info.mv, info.depth)
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn pvs_matches_exhaustive_two_ply_search() {
        let mut position: Position = START.parse().unwrap();
        let mut moves = MoveList::new();
        moves.generate(&position, GenType::Legal);
        let mut timer = TimeKeeper::new(Duration::MAX, &HYBRID);
        let mut expected = None;
        let mut best = -VALUE_INF;
        for candidate in moves.slice(0) {
            position.do_move(candidate.mv, None);
            let mut replies = MoveList::new();
            replies.generate(&position, GenType::Legal);
            let mut worst = VALUE_INF;
            for reply in replies.slice(0) {
                position.do_move(reply.mv, None);
                let score =
                    qsearch(&mut position, -VALUE_INF, VALUE_INF, 0, 2, &mut timer).unwrap();
                position.undo_move(reply.mv);
                worst = worst.min(score);
            }
            position.undo_move(candidate.mv);
            if worst > best {
                best = worst;
                expected = Some(candidate.mv);
            }
        }
        let mut context = SearchContext::new(Duration::MAX);
        let node = Node {
            depth: 2,
            ply: 0,
            cut_node: false,
            pv: &[],
        };
        let (lines, index) =
            search_iteration(&moves, &mut position, &mut context, node, 0).unwrap();
        assert_eq!((lines[index].0, lines[index].1), (expected.unwrap(), best));
        assert_eq!(lines[index].2.size, 1);
        assert!(context.timer.nodes < timer.nodes);
    }

    #[test]
    fn failed_aspiration_windows_recover_the_full_root_result() {
        let mut position: Position = "7k/8/8/8/8/8/8/K7 b - 0 0".parse().unwrap();
        let mut moves = MoveList::new();
        moves.generate(&position, GenType::Legal);
        let node = Node {
            depth: 4,
            ply: 0,
            cut_node: false,
            pv: &[],
        };
        let expected = search_root(
            &moves,
            &mut position,
            &mut SearchContext::new(Duration::MAX),
            node,
            Window::FULL,
        )
        .unwrap();
        let best = expected.iter().rev().max_by_key(|e| e.1).unwrap();
        for previous in [-VALUE_WIN, VALUE_WIN] {
            let mut context = SearchContext::new(Duration::MAX);
            let (lines, index) =
                search_iteration(&moves, &mut position, &mut context, node, previous).unwrap();
            assert_eq!(lines.len(), moves.size);
            assert_eq!((lines[index].0, lines[index].1), (best.0, best.1));
            assert_eq!(lines[index].2.size, node.depth - 1);
            assert!(context.timer.seldepth >= node.depth);
        }
    }

    #[test]
    fn singular_probe_excludes_the_hint_and_preserves_the_original_bound() {
        let mut p: Position = START.parse().unwrap();
        let key = p.table_keys().0;
        let mv = p.read_move("A2A3".into()).unwrap();
        let node = Node {
            depth: 6,
            ply: 2,
            pv: &[],
            cut_node: false,
        };
        for (budget, score, expected) in [
            (0, 15000, None),
            (10000, 15000, Some(true)),
            (10000, -15000, Some(false)),
        ] {
            let mut ctx = training_context(budget, &HYBRID);
            let entry = Entry::new(key, 0, 5, mv, score, -VALUE_INF, VALUE_INF);
            ctx.table.store(entry);
            assert_eq!(node.singular(&mut p, &mut ctx, entry, mv), expected);
            assert!(!ctx.singular_busy);
            assert_eq!(p.to_string(), START);
            assert_eq!(
                ctx.table.probe(key).unwrap().singular_score(0, 6, mv),
                Some(score)
            );
        }
    }

    #[test]
    fn probcut_requires_verification_and_unwinds_both_probes() {
        let mut p: Position = "7k/8/8/8/8/2l5/8/1N5K b - 0 0".parse().unwrap();
        let original = p.clone();
        let node = Node {
            depth: 5,
            ply: 2,
            pv: &[],
            cut_node: true,
        };
        let window = Window {
            alpha: -10001,
            beta: -10000,
        };
        for (budget, expected) in [(0, None), (1, None), (500, Some(true))] {
            let mut context = training_context(budget, &DEFAULT);
            assert_eq!(node.probcut(&mut p, window, &mut context), expected);
            assert_eq!(
                context.timer.stats.probcut_verifications,
                u64::from(budget > 0)
            );
            assert_eq!(
                context.timer.stats.probcut_cutoffs,
                u64::from(expected == Some(true))
            );
            assert!(p == original);
        }
    }

    #[test]
    fn internal_reduction_stores_only_the_searched_depth() {
        let mut p: Position = START.parse().unwrap();
        let mut context = training_context(50000, &HYBRID);
        let node = Node {
            depth: 5,
            ply: 2,
            pv: &[],
            cut_node: true,
        };
        search_node(&mut p, 2000, 2001, node, &mut context, &mut Line::new()).unwrap();
        assert_eq!(context.timer.stats.iir_reductions, 1);
        let entry = context.table.probe(p.table_keys().0).unwrap();
        assert!(entry.cutoff(0, 4, 2000, 2001).is_some());
        assert!(entry.cutoff(0, 5, 2000, 2001).is_none());
    }

    #[test]
    fn correction_requires_informative_bounds_and_stays_bounded() {
        let p: Position = START.parse().unwrap();
        let mut history = Corrections::new();
        let window = Window { alpha: 0, beta: 1 };
        assert!(!history.learn(&p, 5, 10, 30, window));
        assert!(!history.learn(&p, 5, -10, -30, window));
        assert!(!history.learn(&p, 5, VALUE_WIN, 30, window));
        for _ in 0..10 {
            history.learn(&p, 8, 600, 0, window);
        }
        assert_eq!(history.apply(&p, 0), 160);
        assert_eq!(history.apply(&p, VALUE_WIN - 1), VALUE_WIN - 1);
        assert_eq!(history.apply(&p.null_position(), 0), 0);
    }

    #[test]
    fn reverse_futility_scales_the_adjusted_margin_by_depth() {
        let p: Position = START.parse().unwrap();
        let mut timer = TimeKeeper::new(Duration::MAX, &HYBRID);
        timer.static_scores[3] = Some(0);
        for depth in 1..=4 {
            let node = Node {
                depth,
                ply: 3,
                pv: &[],
                cut_node: true,
            };
            for (previous, margin) in [(None, 220), (Some(-1), 260), (Some(1), 180)] {
                timer.static_scores[1] = previous;
                let beta = -(depth as Value) * margin;
                let scout = |beta| Window {
                    alpha: beta - 1,
                    beta,
                };
                assert_eq!(node.quiet_limit(&p, scout(beta), &mut timer), None);
                assert!(node.quiet_limit(&p, scout(beta + 1), &mut timer).is_some());
            }
        }
    }

    #[test]
    fn improving_and_cut_prediction_adjust_quiet_budgets() {
        let p: Position = START.parse().unwrap();
        let mut timer = TimeKeeper::new(Duration::MAX, &HYBRID);
        let node = Node {
            depth: 3,
            ply: 3,
            pv: &[],
            cut_node: true,
        };
        let window = Window { alpha: 0, beta: 1 };
        timer.static_scores[3] = Some(0);
        assert_eq!(node.improving(&timer), None);
        timer.static_scores[1] = Some(-1);
        assert_eq!(node.quiet_limit(&p, window, &mut timer), Some(12));
        timer.static_scores[1] = Some(1);
        assert_eq!(node.quiet_limit(&p, window, &mut timer), Some(6));
        assert_eq!(
            Node {
                cut_node: false,
                ..node
            }
            .quiet_limit(&p, window, &mut timer),
            Some(12)
        );
    }

    #[test]
    fn reductions_scale_with_depth_and_move_order() {
        let position: Position = "3k4/8/8/8/8/8/R7/B2PK3 b R2A 0 0".parse().unwrap();
        let node = Node {
            depth: 6,
            ply: 1,
            cut_node: false,
            pv: &[],
        };
        let quiet = position.read_move("E1E2".into()).unwrap();
        assert_eq!(node.reduction(quiet, 0, false, 0), 0);
        assert_eq!(node.reduction(quiet, 1, false, 0), 2);
        assert_eq!(node.reduction(quiet, 20, false, 0), 4);
        assert_eq!(node.reduction(quiet, 20, true, 0), 3);
        assert_eq!(node.reduction(quiet, 20, false, 128), 3);
        assert_eq!(node.reduction(quiet, 6, false, -128), 4);
        assert_eq!(node.reduction(quiet, 6, true, -128), 2);
        assert_eq!(node.reduction(quiet, 50, false, -512), 4);
        for depth in [2, 3] {
            assert_eq!(
                Node { depth, ..node }.reduction(quiet, 100, false, 0),
                depth - 2
            );
        }
        for action in ["A1B1S", "F3C", "A2A1", "A1R"] {
            let mv = position.read_move(action.into()).unwrap();
            assert_eq!(node.reduction(mv, 3, false, 0), 1, "{action}");
            assert_eq!(node.reduction(mv, 20, false, 0), 3, "{action}");
        }
    }

    #[test]
    fn null_probe_isolated_and_unwound_even_on_timeout() {
        let mut p: Position = START.parse().unwrap();
        play(&mut p, &["A2A3", "A7A6"]);
        let original = p.clone();
        let node = Node {
            depth: 5,
            ply: 2,
            cut_node: false,
            pv: &[],
        };
        let window = Window {
            alpha: -15001,
            beta: -15000,
        };
        {
            let q = p.null_position();
            assert_eq!(q.side, !original.side);
            assert_eq!(q.states.len(), 1);
            assert_eq!(q.table_keys().0, q.zobrist_key());
            assert_ne!(q.table_keys().1, 0);
            assert_eq!(q.repetition(), None);
        }
        for (budget, expected) in [(0, None), (1000, Some(true))] {
            let mut context = training_context(budget, &HYBRID);
            assert_eq!(node.null_cutoff(&mut p, window, &mut context), expected);
            assert!(!context.null_disabled);
            assert!(p == original);
        }
    }

    #[test]
    fn null_move_guards_sparse_positions_checks_and_wide_windows() {
        let mut context = training_context(1000, &HYBRID);
        for (mfen, width) in [
            (KNIGHT, 1),
            ("3kb3/8/8/8/8/8/8/B2PKG1N b - 0 0", 1),
            (START, 2),
        ] {
            let mut p: Position = mfen.parse().unwrap();
            let window = Window {
                alpha: -15000 - width,
                beta: -15000,
            };
            let node = Node {
                depth: 6,
                ply: 2,
                cut_node: false,
                pv: &[],
            };
            assert_eq!(node.null_cutoff(&mut p, window, &mut context), Some(false));
            assert_eq!(context.timer.nodes, 0);
        }
    }

    #[test]
    fn reverse_futility_requires_a_legal_move_and_a_quiet_zero_window() {
        let node = Node {
            depth: 1,
            ply: 2,
            cut_node: false,
            pv: &[],
        };
        for (mfen, width, cutoff) in [
            (START, 1, true),
            (START, 2, false),
            ("3kb3/8/8/8/8/8/8/B2PK3 b - 0 0", 1, false),
        ] {
            let mut p: Position = mfen.parse().unwrap();
            let mut context = training_context(1000, &HYBRID);
            let beta = HYBRID.evaluate(&p) - REVERSE_FUTILITY_PER_PLY;
            let value = search_node(
                &mut p,
                beta - width,
                beta,
                node,
                &mut context,
                &mut Line::new(),
            );
            assert!(value.is_some());
            assert_eq!(context.timer.nodes == 1, cutoff);
            assert_eq!(p.to_string(), mfen);
        }

        // The enemy king covers A2 and B2, and a knight covers B1.
        let mut p: Position = "8/8/8/8/8/1k6/3n4/K6R b - 0 0".parse().unwrap();
        assert_eq!(p.checkers(), 0);
        let mut context = training_context(1000, &HYBRID);
        assert_eq!(
            search_node(&mut p, -15001, -15000, node, &mut context, &mut Line::new()),
            Some(-VALUE_WIN)
        );
    }

    #[test]
    fn early_skip_preserves_checks_and_repetitions() {
        for mfen in [
            START,
            "1bgkpgb1/llhhhh2/6l1/5la1/2H1h3/1L1N2LL/L7/B2PKG1G b HRhn3 0 0",
            "3k4/8/8/3N4/8/8/8/3B3K b AR2H 0 0",
            "7k/8/8/8/8/8/8/4K3 w ar2h 0 0",
        ] {
            let mut p: Position = mfen.parse().unwrap();
            let mut moves = MoveList::new();
            moves.generate(&p, GenType::Legal);
            let mut skipped = 0;
            for candidate in moves.slice(0) {
                if p.skippable_key(candidate.mv).is_some() {
                    skipped += 1;
                    p.do_move(candidate.mv, None);
                    assert!(!p.is_attacked(p.crown_sq(p.side), p.side));
                    p.undo_move(candidate.mv);
                }
            }
            assert!(skipped > 0);
        }
        let mut p: Position = KNIGHT.parse().unwrap();
        play(&mut p, &QUIET[..3]);
        assert!(p
            .skippable_key(p.read_move(QUIET[3].into()).unwrap())
            .is_none());
    }

    #[test]
    fn mate_in_one_precedes_quiet_pruning() {
        // The king covers A7 and B7, and the knight on D7 covers B8.
        // D5C7 mates even though quiet king moves come first in move order.
        let mut p: Position = "k7/3N4/1K6/3N4/8/8/8/8 b - 0 0".parse().unwrap();
        let original = p.clone();
        let node = Node {
            depth: 1,
            ply: 2,
            cut_node: false,
            pv: &[],
        };
        let mut context = training_context(1000, &HYBRID);
        let mut line = Line::new();
        let score = search_node(&mut p, 15000, 15001, node, &mut context, &mut line).unwrap();
        assert_eq!(score, VALUE_WIN);
        assert_eq!(line.as_slice(), &[p.read_move("D5C7".into()).unwrap()]);
        assert_eq!(context.timer.nodes, 1);
        assert!(p == original);

        // A table hit bypasses the mate probe. Late quiet pruning must
        // still keep the mating check after the quiet limit is exhausted.
        let mut context = training_context(1000, &HYBRID);
        let (key, history) = p.table_keys();
        let quiet = p.read_move("B6A5".into()).unwrap();
        context
            .table
            .store(Entry::new(key, history, 0, quiet, 0, -1, 1));
        let score = search_node(&mut p, 15000, 15001, node, &mut context, &mut line).unwrap();
        assert_eq!(score, VALUE_WIN);
        assert_eq!(context.timer.nodes, 4);
        assert!(p == original);
    }

    #[test]
    fn archer_drop_mates_at_the_horizon_and_takes_priority_at_root() {
        // After move 604 the static score favors White, but Black can mate
        // with a loaded archer. A longer win has the same terminal score.
        let mut p: Position = "7R/4g3/H4H2/1h6/3lL3/2H3B1/4k3/P1Hr4 b RA2l6h3g3n4a 1 0"
            .parse()
            .unwrap();
        let mut timer = TimeKeeper::new(Duration::MAX, &HYBRID);
        assert_eq!(
            qsearch(&mut p, -VALUE_INF, VALUE_INF, 0, 0, &mut timer),
            Some(VALUE_WIN)
        );
        assert_eq!(timer.nodes, 1);
        let info = search_nodes(&mut p, 1, &HYBRID).unwrap();
        assert_eq!(info.value, VALUE_WIN);
        p.do_move(info.mv, None);
        assert_ne!(p.checkers(), 0);
        assert!(p.playable_moves().is_empty());
    }

    #[test]
    fn only_a_reduced_fail_low_can_skip_the_full_depth_search() {
        let mut position: Position = START.parse().unwrap();
        let mv = position.read_move("A2A3".into()).unwrap();
        let node = Node {
            depth: 3,
            ply: 1,
            cut_node: false,
            pv: &[],
        };
        for (alpha, beta, expected_depth) in [
            (VALUE_WIN - 1, VALUE_WIN, 1),
            (-VALUE_WIN, -VALUE_WIN + 1, 2),
            (VALUE_WIN - 2, VALUE_WIN, 1),
        ] {
            let mut context = SearchContext::new(Duration::MAX);
            position.do_move(mv, None);
            let score = node
                .search_child(
                    &mut position,
                    &mut context,
                    Window { alpha, beta },
                    mv,
                    Probe::Scout(1),
                    &mut Line::new(),
                )
                .unwrap();

            let (key, history_key) = position.table_keys();
            let entry = context.table.probe(key).unwrap();
            position.undo_move(mv);
            assert_eq!(
                entry.cutoff(history_key, expected_depth, -beta, -alpha),
                Some(-score)
            );
        }
    }

    #[test]
    fn timeout_during_pvs_research_restores_position() {
        let mut position: Position = START.parse().unwrap();
        let original = position.clone();
        let mv = position.read_move("A2A3".into()).unwrap();
        let mut context = SearchContext::new(Duration::ZERO);
        context.timer.nodes = 254;
        let node = Node {
            depth: 1,
            ply: 0,
            cut_node: false,
            pv: &[],
        };
        let score = node.search_root_move(
            &mut position,
            &mut context,
            Window::FULL,
            mv,
            1,
            &mut Line::new(),
        );
        assert_eq!(score, None);
        assert_eq!(context.timer.nodes, 256);
        assert!(position == original);
    }

    #[test]
    fn quiescence_can_decline_a_losing_capture() {
        let mut position: Position = "8/8/8/8/3k4/2l5/8/1N5K b - 0 0".parse().unwrap();
        let expected = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX, &DEFAULT);
        assert_eq!(
            qsearch(&mut position, -VALUE_INF, VALUE_INF, 0, 0, &mut keeper),
            Some(expected)
        );
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn scouts_keep_captures_with_large_neural_gains() {
        // In this game B8C6 takes heavy infantry. Its value after the reply
        // exceeds the old material-based ceiling of 400 + 240.
        let mut p: Position = "bng1pgnb/ll2hhll/2H5/3h4/8/1L4L1/L2HHH1L/BNGPKGNB w H 0 1"
            .parse()
            .unwrap();
        let original = p.to_string();
        let mut timer = TimeKeeper::new(Duration::MAX, &HYBRID);
        let stand = timer.evaluate(&p);
        let alpha = stand + 640;
        let exact = qsearch(&mut p, -VALUE_INF, VALUE_INF, 0, 0, &mut timer).unwrap();
        assert!(exact > alpha);
        let score = qsearch(&mut p, alpha, alpha + 1, 0, 0, &mut timer).unwrap();
        assert!(score > alpha, "stand {stand}, exact {exact}, scout {score}");
        assert_eq!(p.to_string(), original);
    }

    #[test]
    fn quiescence_counts_stand_pat_cutoffs_and_reuses_scout_bounds() {
        let mut p: Position = "7k/8/8/8/8/2l5/8/1N5K b - 0 0".parse().unwrap();
        let mut timer = TimeKeeper::new(Duration::MAX, &DEFAULT);
        let a = eval(&p) + 1000;
        for _ in 0..2 {
            assert!(qsearch(&mut p, a, a + 1, 0, 0, &mut timer).unwrap() <= a);
        }
        assert_eq!(timer.stats.q_futility_prunes, 1);
        assert_eq!(timer.stats.qtt_cutoffs, 1);
        assert!(qsearch(&mut p, -VALUE_INF, VALUE_INF, 0, 0, &mut timer).unwrap() > eval(&p));
        assert_eq!(timer.stats.qtt_cutoffs, 1);
    }

    #[test]
    fn normal_see_only_prunes_late_scout_captures() {
        let mut p: Position = "7k/8/8/8/2l5/2l5/8/1N5K b - 0 0".parse().unwrap();
        let first = [p.read_move("H1H2".into()).unwrap()];
        for (pv, width, expected) in [
            (first.as_slice(), 1, 1),
            (&[], 1, 0),
            (first.as_slice(), 2, 0),
        ] {
            let mut context = training_context(1000, &DEFAULT);
            let node = Node {
                depth: 1,
                ply: 2,
                pv,
                cut_node: false,
            };
            search_node(
                &mut p,
                15000,
                15000 + width,
                node,
                &mut context,
                &mut Line::new(),
            )
            .unwrap();
            assert_eq!(context.timer.stats.see_prunes, expected);
            assert_eq!(p.table_keys().0, p.zobrist_key());
        }
    }

    #[test]
    fn narrow_quiescence_skips_a_losing_capture() {
        let mut position: Position = "7k/8/8/8/2l5/2l5/8/1N5K b - 0 0".parse().unwrap();
        let expected = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX, &DEFAULT);
        assert_eq!(
            qsearch(&mut position, expected, expected + 1, 0, 0, &mut keeper),
            Some(expected)
        );
        assert_eq!(keeper.nodes, 1);
    }

    #[test]
    fn check_prevents_a_stand_pat_cutoff() {
        let mut position: Position = "3kb3/8/8/8/8/8/8/B2PK3 b - 0 0".parse().unwrap();
        assert_ne!(position.checkers(), 0);
        let beta = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX, &DEFAULT);
        qsearch(&mut position, -VALUE_INF, beta, 0, 0, &mut keeper).unwrap();
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn counters_include_interrupted_work_but_iterations_only_include_completed_depths() {
        let mut p: Position = START.parse().unwrap();
        let small = search_nodes(&mut p, 20, &HYBRID).unwrap();
        assert_eq!(small.rates().aspiration_failure_rate, None);
        assert_eq!(small.rates().lmr_research_rate, None);
        let info = search_nodes(&mut p, 10000, &HYBRID).unwrap();
        assert_eq!(
            info.rates().quiescence_share,
            Some(info.stats.qnodes as f64 / info.nodes as f64)
        );
        let mut total = 0;
        for (index, it) in info.iterations.iter().enumerate() {
            total += it.nodes;
            assert_eq!(it.depth, index + 1);
            assert_eq!(it.cumulative_nodes, total);
        }
        assert_eq!(info.iterations.len(), info.depth);
        assert!(total <= info.nodes);
        let stats = info.stats;
        assert!(stats.qnodes > 0 && stats.qnodes < info.nodes);
        assert!(stats.first_move_cutoffs > 0 && stats.first_move_cutoffs <= stats.beta_cutoffs);
        assert!(stats.lmr_probes > 0 && stats.lmr_researches <= stats.lmr_probes);
        assert!(stats.tt_cutoffs <= stats.tt_hits && stats.tt_hits <= stats.tt_probes);
        assert_eq!(
            stats.aspiration_attempts - stats.fail_low - stats.fail_high,
            info.depth.saturating_sub(3) as u64
        );
    }

    #[test]
    fn checks_time_every_256_nodes() {
        let mut keeper = TimeKeeper::new(Duration::ZERO, &DEFAULT);
        for _ in 0..2 {
            for _ in 1..256 {
                assert_eq!(keeper.visit_node(1), Some(()));
            }
            assert_eq!(keeper.visit_node(1), None);
        }
    }

    #[test]
    fn cross_history_bounds_guard_ancestors_repetitions_and_passes() {
        let mut p: Position = START.parse().unwrap();
        let ancestor = p.table_keys().0;
        play(&mut p, &["A2A3", "A7A6"]);
        let mut entry = Entry::new(p.table_keys().0, 0, 3, 1, 12, 10, 11);
        assert!(entry.scout_cutoff(&p, 3, 10, 11).is_none());
        entry.visited = crate::position::history_bit(ancestor);
        assert!(entry.scout_cutoff(&p, 3, 10, 11).is_none());
        entry.visited = 0;
        assert_eq!(entry.scout_cutoff(&p, 3, 10, 11), Some((12, true)));
        assert!(entry.scout_cutoff(&p, 3, 9, 11).is_none());
        assert!(!p.null_position().history_disjoint(0));
    }

    #[test]
    fn transfer_discards_only_unreachable_table_history() {
        let mut p: Position = "3kp3/8/8/8/8/8/8/3PK3 b - 0 0".parse().unwrap();
        play(&mut p, &["E1F1", "D8C8"]);
        let mut fresh: Position = p.to_string().parse().unwrap();
        assert_ne!(p.table_keys(), fresh.table_keys());
        for action in ["D", "F1F2D"] {
            let mut a = p.clone();
            let mut b = fresh.clone();
            for position in [&mut a, &mut b] {
                let mv = position.read_move(action.into()).unwrap();
                assert!(position.playable_moves().contains(&mv));
                position.do_move(mv, None);
            }
            assert_eq!(a.table_keys(), b.table_keys());
        }
        play(&mut fresh, &["F1F2"]);
        play(&mut p, &["F1F2"]);
        assert_ne!(p.table_keys(), fresh.table_keys());
    }

    #[test]
    fn table_hit_cuts_off_without_truncating_an_in_window_pv() {
        let mut position: Position = START.parse().unwrap();
        let mut context = SearchContext::new(Duration::MAX);
        let node = Node {
            depth: 2,
            ply: 1,
            cut_node: false,
            pv: &[],
        };
        let mut line = Line::new();
        let value = search_node(
            &mut position,
            -VALUE_INF,
            VALUE_INF,
            node,
            &mut context,
            &mut line,
        )
        .unwrap();
        let expected = line.as_slice().to_vec();
        assert_eq!(expected.len(), 2);
        let nodes = context.timer.nodes;
        assert_eq!(
            search_node(
                &mut position,
                value - 1,
                value,
                node,
                &mut context,
                &mut line,
            ),
            Some(value)
        );
        assert_eq!(context.timer.nodes, nodes + 1);
        assert!(line.as_slice().is_empty());
        assert_eq!(
            search_node(
                &mut position,
                -VALUE_INF,
                VALUE_INF,
                node,
                &mut context,
                &mut line,
            ),
            Some(value)
        );
        assert_eq!(line.as_slice(), expected);
    }

    #[test]
    fn timeout_in_qsearch_restores_position() {
        let mut position: Position = START.parse().unwrap();
        let original = position.clone();
        let mut context = SearchContext::new(Duration::ZERO);
        let node = Node {
            depth: 1,
            ply: 1,
            cut_node: false,
            pv: &[],
        };
        context.timer.nodes = 254;
        let result = search_node(
            &mut position,
            -VALUE_INF,
            VALUE_INF,
            node,
            &mut context,
            &mut Line::new(),
        );
        assert_eq!(result, None);
        assert_eq!(context.timer.nodes, 256);
        assert!(context.table.probe(position.zobrist_key()).is_none());
        assert!(position == original);
    }
}
