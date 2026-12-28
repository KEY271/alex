use std::time::{Duration, Instant};

use super::{
    eval::{eval, initialize},
    movegen::{GenType, MoveList},
    movepick::{MoveOrdering, MovePicker},
    position::Position,
    tt::{Entry, Table},
    types::{get_capture, Move, PieceType, Value, MAX_PLY, VALUE_INF, VALUE_WIN},
};

struct TimeKeeper {
    start: Instant,
    duration: Duration,
    nodes: u64,
}

impl TimeKeeper {
    fn new(duration: Duration) -> Self {
        Self {
            start: Instant::now(),
            duration,
            nodes: 0,
        }
    }

    fn expired(&self) -> bool {
        self.start.elapsed() >= self.duration
    }

    fn visit_node(&mut self) -> Option<()> {
        self.nodes += 1;
        if self.nodes % 256 == 0 && self.expired() {
            return None;
        }
        Some(())
    }
}

struct SearchContext {
    timer: TimeKeeper,
    ordering: MoveOrdering,
    table: Table,
    root_depth: usize,
}

impl SearchContext {
    fn new(duration: Duration) -> Self {
        Self {
            ordering: MoveOrdering::new(),
            table: Table::new(),
            timer: TimeKeeper::new(duration),
            root_depth: 0,
        }
    }
}

pub struct SearchInfo {
    pub mv: Move,
    pub depth: usize,
    pub value: Value,
    pub root_moves: Vec<(Move, Value, Vec<Move>)>,
}

pub fn search(position: &mut Position, time: f64) -> Option<SearchInfo> {
    let mut moves = MoveList::new();
    moves.generate(position, GenType::Legal);
    if moves.size == 0 {
        return None;
    }
    // One-time evaluation table construction is not part of the thinking time.
    initialize();
    let mut context = SearchContext::new(Duration::try_from_secs_f64(time).ok()?);
    let mut pv = Vec::new();
    let mut result = None;
    for depth in 1..=MAX_MOVE {
        context.root_depth = depth;
        let Some(lines) = search_root(&moves, position, &mut context, &pv) else {
            break;
        };
        if context.timer.expired() {
            break;
        }

        // Keep the first move on ties. A later score may be an upper bound.
        let (index, best) = lines
            .iter()
            .enumerate()
            .rev()
            .max_by_key(|(_, entry)| entry.1)?;
        moves.slice_mut(0)[..=index].rotate_right(1);
        pv.clear();
        pv.push(best.0);
        pv.extend_from_slice(best.2.as_slice());
        result = Some((depth, best.0, best.1, lines));
    }
    let (depth, mv, value, lines) = result?;
    Some(SearchInfo {
        mv,
        depth,
        value,
        root_moves: lines
            .into_iter()
            .map(|(mv, score, line)| (mv, score, line.as_slice().to_vec()))
            .collect(),
    })
}

const MAX_MOVE: usize = 64;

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

fn search_root(
    moves: &MoveList,
    position: &mut Position,
    context: &mut SearchContext,
    pv: &[Move],
) -> Option<Vec<(Move, Value, Line)>> {
    let mut vec = Vec::with_capacity(moves.size);
    let mut alpha = -VALUE_INF;
    for i in 0..moves.size {
        if context.timer.expired() {
            return None;
        }
        let mut line = Line::new();
        let mv = moves.at(i).mv;
        position.do_move(mv, None);
        let child = search_node(
            position,
            -VALUE_INF,
            -alpha,
            context.root_depth - 1,
            context,
            &mut line,
            pv.strip_prefix(&[mv]).unwrap_or_default(),
        );
        position.undo_move(mv);
        let ev = -child?;
        vec.push((mv, ev, line));
        if ev > alpha {
            alpha = ev;
        }
    }

    Some(vec)
}

fn search_node(
    position: &mut Position,
    alpha: Value,
    beta: Value,
    depth: usize,
    context: &mut SearchContext,
    pline: &mut Line,
    pv: &[Move],
) -> Option<Value> {
    pline.size = 0;
    // Count the horizon node only once, in qsearch.
    if depth == 0 {
        return qsearch(position, alpha, beta, 0, &mut context.timer);
    }
    context.timer.visit_node()?;
    let key = position.zobrist_key();
    let hit = context.table.probe(key);
    if let Some(value) = hit.and_then(|entry| entry.cutoff(depth, alpha, beta)) {
        return Some(value);
    }
    let ply = context.root_depth - depth;
    let original_alpha = alpha;

    let mut line = Line::new();

    let mut bestvalue = -VALUE_INF;
    let mut alpha = alpha;

    let mut picker =
        MovePicker::for_search(position, pv.first().copied(), hit.map(|entry| entry.mv));
    let mut best_move = None;
    while let Some(mv) = picker.next_ordered(position, Some((&context.ordering, ply))) {
        if !position.is_legal(mv) {
            continue;
        }

        position.do_move(mv, None);
        let child = search_node(
            position,
            -beta,
            -alpha,
            depth - 1,
            context,
            &mut line,
            pv.strip_prefix(&[mv]).unwrap_or_default(),
        );
        position.undo_move(mv);
        let ev = -child?;

        if ev > bestvalue {
            bestvalue = ev;
            best_move = Some(mv);
        }
        if ev > alpha {
            alpha = ev;
            if alpha < beta {
                pline.moves[0] = mv;
                pline.moves[1..=line.size].copy_from_slice(line.as_slice());
                pline.size = line.size + 1;
            }
        }
        if alpha >= beta {
            if position.checkers() == 0 && get_capture(mv) == PieceType::None {
                context
                    .ordering
                    .record_quiet_cutoff(position.side, ply, depth, mv);
            }
            break;
        }
    }

    if let Some(mv) = best_move {
        context
            .table
            .store(Entry::new(key, depth, mv, bestvalue, original_alpha, beta));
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
    keeper: &mut TimeKeeper,
) -> Option<Value> {
    keeper.visit_node()?;
    if ply >= MAX_PLY {
        return Some(0);
    }

    // In check we must search evasions, even if the static score exceeds beta.
    let mut best = if position.checkers() != 0 {
        -VALUE_INF
    } else {
        eval(position)
    };
    if best >= beta {
        return Some(best);
    }
    let mut alpha = alpha.max(best);
    let mut picker = MovePicker::qsearch();
    while let Some(mv) = picker.next_move(position) {
        if !position.is_legal(mv) {
            continue;
        }
        position.do_move(mv, None);
        let child = qsearch(position, -beta, -alpha, ply + 1, keeper);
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

    #[test]
    fn quiescence_can_decline_a_losing_capture() {
        let mut position: Position = "8/8/8/8/3k4/2l5/8/1N5K b - 0 0".parse().unwrap();
        let expected = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX);
        assert_eq!(
            qsearch(&mut position, -VALUE_INF, VALUE_INF, 0, &mut keeper),
            Some(expected)
        );
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn check_prevents_a_stand_pat_cutoff() {
        let mut position: Position = "3kb3/8/8/8/8/8/8/B2PK3 b - 0 0".parse().unwrap();
        assert_ne!(position.checkers(), 0);
        let beta = eval(&position);
        let mut keeper = TimeKeeper::new(Duration::MAX);
        qsearch(&mut position, -VALUE_INF, beta, 0, &mut keeper).unwrap();
        assert!(keeper.nodes > 1);
    }

    #[test]
    fn checks_time_every_256_nodes() {
        let mut keeper = TimeKeeper::new(Duration::ZERO);
        for _ in 0..2 {
            for _ in 1..256 {
                assert_eq!(keeper.visit_node(), Some(()));
            }
            assert_eq!(keeper.visit_node(), None);
        }
    }

    #[test]
    fn table_hit_cuts_off_without_truncating_an_in_window_pv() {
        let mut position: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        let mut context = SearchContext::new(Duration::MAX);
        context.root_depth = 3;
        let mut line = Line::new();
        let value = search_node(
            &mut position,
            -VALUE_INF,
            VALUE_INF,
            2,
            &mut context,
            &mut line,
            &[],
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
                2,
                &mut context,
                &mut line,
                &[]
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
                2,
                &mut context,
                &mut line,
                &[]
            ),
            Some(value)
        );
        assert_eq!(line.as_slice(), expected);
    }

    #[test]
    fn timeout_in_qsearch_restores_position() {
        let mut position: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        let original = position.clone();
        let mut context = SearchContext::new(Duration::ZERO);
        context.root_depth = 2;
        context.timer.nodes = 254;
        let result = search_node(
            &mut position,
            -VALUE_INF,
            VALUE_INF,
            1,
            &mut context,
            &mut Line::new(),
            &[],
        );
        assert_eq!(result, None);
        assert_eq!(context.timer.nodes, 256);
        assert!(context.table.probe(position.zobrist_key()).is_none());
        assert!(position == original);
    }
}
