use crate::movegen::GenType;

use super::{
    movegen::MoveList,
    position::Position,
    types::{
        get_capture, get_from, get_move_type, get_to, ExtMove, Move, MoveType, PieceType, Side,
        MAX_PLY, PIECE_TYPE_NB, SIDE_NB, SQUARE_NB,
    },
};

enum Stage {
    CapturesInit,
    Captures,
    NonCapturesInit,
    EvasionsInit,
    QuiescenceInit,
    OrdinaryEvasions,
    Ordered,
}

pub struct MovePicker {
    cur: usize,
    moves: MoveList,
    stage: Stage,
    preferred: Option<Move>,
    preferred_pending: bool,
}

use crate::see::VALUES as PIECE_VALUES;

fn score_captures(moves: &mut [ExtMove], position: &Position, order: Option<&MoveOrdering>) {
    for ext_move in moves {
        let mv = ext_move.mv;
        let cap = get_capture(mv);
        ext_move.score = PIECE_VALUES[cap as usize] * 16;
        if cap != PieceType::None {
            if let Some(order) = order {
                ext_move.score += order.captures[capture_index(position, mv)];
            }
        }
    }
}

// The low 16 bits encode the squares, move type and crown transfer flag.
const HISTORY_SIZE: usize = 1 << 16;

fn history_index(side: Side, mv: Move) -> usize {
    side as usize * HISTORY_SIZE + (mv as usize & (HISTORY_SIZE - 1))
}

const HISTORY_MAX: i32 = 2048;
const ACTIONS: usize = (MoveType::Supply as usize + 1) * SQUARE_NB;

fn action(mv: Move) -> usize {
    get_move_type(mv) as usize * SQUARE_NB + get_to(mv) as usize
}

// A shot leaves the arrow on the target and the archer at its source.
fn capturing_piece(position: &Position, mv: Move) -> PieceType {
    if get_move_type(mv) == MoveType::Shoot {
        PieceType::Arrow
    } else {
        position.grid[get_from(mv) as usize].pt()
    }
}

fn capture_index(position: &Position, mv: Move) -> usize {
    let attacker = capturing_piece(position, mv);
    ((position.side as usize * PIECE_TYPE_NB + attacker as usize) * SQUARE_NB + get_to(mv) as usize)
        * PIECE_TYPE_NB
        + get_capture(mv) as usize
}

// Gravity keeps frequently updated histories responsive to new evidence.
fn update(score: &mut i32, bonus: i32) {
    let bonus = bonus.clamp(-HISTORY_MAX, HISTORY_MAX);
    *score += bonus - *score * bonus.abs() / HISTORY_MAX;
}

pub(crate) struct MoveOrdering {
    previous: [Option<Move>; MAX_PLY],
    continuations: Vec<i32>,
    captures: Vec<i32>,
    history: Vec<i32>,
    killers: [[Option<Move>; 2]; MAX_PLY],
}

impl MoveOrdering {
    pub(crate) fn new() -> Self {
        Self {
            previous: [None; MAX_PLY],
            continuations: vec![0; SIDE_NB * ACTIONS * ACTIONS],
            captures: vec![0; SIDE_NB * PIECE_TYPE_NB * SQUARE_NB * PIECE_TYPE_NB],
            history: vec![0; SIDE_NB * HISTORY_SIZE],
            killers: [[None; 2]; MAX_PLY],
        }
    }

    pub(crate) fn set_previous(&mut self, ply: usize, mv: Option<Move>) {
        self.previous[ply] = mv;
    }

    fn continuation(&self, side: Side, ply: usize, mv: Move) -> Option<usize> {
        let prev = self.previous[ply]?;
        Some((side as usize * ACTIONS + action(prev)) * ACTIONS + action(mv))
    }

    pub(crate) fn quiet_score(&self, side: Side, ply: usize, mv: Move) -> i32 {
        self.history[history_index(side, mv)]
            + self
                .continuation(side, ply, mv)
                .map_or(0, |i| self.continuations[i])
    }

    fn update_quiet(&mut self, side: Side, ply: usize, mv: Move, bonus: i32) {
        update(&mut self.history[history_index(side, mv)], bonus);
        if let Some(i) = self.continuation(side, ply, mv) {
            update(&mut self.continuations[i], bonus);
        }
    }

    pub(crate) fn record_probe(
        &mut self,
        position: &Position,
        ply: usize,
        depth: usize,
        mv: Move,
        cutoff: bool,
    ) {
        let bonus = (depth * depth) as i32;
        if get_capture(mv) != PieceType::None {
            update(
                &mut self.captures[capture_index(position, mv)],
                if cutoff { bonus } else { -bonus },
            );
        } else if cutoff {
            self.record_quiet_cutoff(position.side, ply, depth, mv);
        } else {
            self.update_quiet(position.side, ply, mv, -bonus);
        }
    }

    fn record_quiet_cutoff(&mut self, side: Side, ply: usize, depth: usize, mv: Move) {
        self.update_quiet(side, ply, mv, (depth * depth) as i32);

        let killers = &mut self.killers[ply];
        if killers[0] != Some(mv) {
            *killers = [Some(mv), killers[0]];
        }
    }

    fn order_quiets(&self, moves: &mut [ExtMove], side: Side, ply: usize) {
        for m in moves.iter_mut() {
            m.score = self.quiet_score(side, ply, m.mv);
        }
        moves.sort_by_key(|m| -m.score);

        // Promote only killers generated in this position, most recent first.
        for &killer in self.killers[ply].iter().rev().flatten() {
            if let Some(index) = moves.iter().position(|m| m.mv == killer) {
                moves[..=index].rotate_right(1);
            }
        }
    }
}

fn pick_best(moves: &mut [ExtMove]) -> Move {
    let (max_index, _) = moves
        .iter()
        .enumerate()
        .max_by(|x, y| x.1.cmp(y.1))
        .unwrap();
    moves.swap(0, max_index);
    moves[0].mv
}

fn select_best(moves: &mut [ExtMove], cur: &mut usize) -> Option<Move> {
    let len = moves.len();
    if *cur < len {
        let mv = pick_best(&mut moves[*cur..len]);
        *cur += 1;
        Some(mv)
    } else {
        None
    }
}

// Estimate the cost of a recapture from the current attack map. Pins and
// newly opened lines can change the exchange, so this only orders moves.
fn order_quiescence_captures(moves: &mut [ExtMove], position: &Position) {
    if moves.len() < 2 {
        return;
    }
    for m in moves.iter_mut() {
        m.score = PIECE_VALUES[get_capture(m.mv) as usize];
        if position.is_attacked(get_to(m.mv), position.side) {
            m.score -= PIECE_VALUES[capturing_piece(position, m.mv) as usize];
        }
    }
    moves.sort_by_key(|m| -m.score);
}

impl MovePicker {
    pub fn new(position: &Position) -> Self {
        Self::for_search(position, None, None)
    }

    pub(crate) fn for_search(position: &Position, pv: Option<Move>, tt_move: Option<Move>) -> Self {
        // The PV has an identical root path. A table move must also match a
        // generated candidate, including the capture and crown transfer bits.
        let mut moves = MoveList::new();
        let preferred = pv.or_else(|| {
            let mv = tt_move?;
            let kind = if position.checkers() != 0 {
                GenType::Evasion
            } else if get_capture(mv) != crate::types::PieceType::None {
                GenType::Captures
            } else {
                GenType::NonCaptures
            };
            moves.generate(position, kind);
            let found = moves.slice(0).iter().any(|candidate| candidate.mv == mv);
            moves.size = 0;
            found.then_some(mv)
        });
        MovePicker {
            preferred,
            preferred_pending: preferred.is_some(),
            cur: 0,
            moves,
            stage: if position.checkers() != 0 {
                Stage::EvasionsInit
            } else {
                Stage::CapturesInit
            },
        }
    }

    pub fn qsearch() -> Self {
        MovePicker {
            cur: 0,
            moves: MoveList::new(),
            stage: Stage::QuiescenceInit,
            preferred: None,
            preferred_pending: false,
        }
    }

    pub fn next_move(&mut self, position: &Position) -> Option<Move> {
        self.next_ordered(position, None)
    }

    pub(crate) fn next_ordered(
        &mut self,
        position: &Position,
        ordering: Option<(&MoveOrdering, usize)>,
    ) -> Option<Move> {
        if self.preferred_pending {
            self.preferred_pending = false;
            return self.preferred;
        }
        while let Some(mv) = self.next_generated(position, ordering) {
            if Some(mv) != self.preferred {
                return Some(mv);
            }
        }
        None
    }

    fn order_evasions(&mut self, position: &Position, order: Option<&MoveOrdering>) {
        let moves = self.moves.slice_mut(0);
        score_captures(moves, position, order);
        moves.sort_by_key(|m| -m.score);
    }

    fn next_generated(
        &mut self,
        position: &Position,
        ordering: Option<(&MoveOrdering, usize)>,
    ) -> Option<Move> {
        loop {
            match self.stage {
                Stage::CapturesInit => {
                    self.moves.generate(position, GenType::Captures);
                    score_captures(
                        self.moves.slice_mut(0),
                        position,
                        ordering.map(|(order, _)| order),
                    );
                    self.stage = Stage::Captures;
                }
                Stage::Captures => {
                    if let Some(mv) = select_best(self.moves.slice_mut(0), &mut self.cur) {
                        return Some(mv);
                    }
                    self.cur = 0;
                    self.stage = Stage::NonCapturesInit;
                }
                Stage::NonCapturesInit => {
                    self.moves.size = 0;
                    self.moves.generate(position, GenType::NonCaptures);
                    if let Some((ordering, ply)) = ordering {
                        ordering.order_quiets(self.moves.slice_mut(0), position.side, ply);
                    }
                    self.stage = Stage::Ordered;
                }
                Stage::EvasionsInit => {
                    self.moves.generate(position, GenType::Evasion);
                    self.order_evasions(position, ordering.map(|(order, _)| order));
                    self.stage = Stage::Ordered;
                }
                Stage::QuiescenceInit if position.checkers() == 0 => {
                    self.moves.generate(position, GenType::Captures);
                    order_quiescence_captures(self.moves.slice_mut(0), position);
                    self.stage = Stage::Ordered;
                }
                Stage::QuiescenceInit => {
                    // A transfer can combine with almost every move on the board.
                    // Try ordinary evasions before generating that larger list.
                    self.moves.generate_ordinary_evasions(position);
                    self.order_evasions(position, None);
                    self.stage = Stage::OrdinaryEvasions;
                }
                Stage::OrdinaryEvasions if self.cur == self.moves.size => {
                    self.moves.size = 0;
                    self.cur = 0;
                    self.moves.generate_transfer_evasions(position);
                    self.order_evasions(position, None);
                    self.stage = Stage::Ordered;
                }
                Stage::OrdinaryEvasions | Stage::Ordered => {
                    if self.cur < self.moves.size {
                        let mv = self.moves.at(self.cur).mv;
                        self.cur += 1;
                        return Some(mv);
                    }
                    break;
                }
            }
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reply_history_depends_on_previous_action_and_side() {
        let p: Position = "7k/8/8/8/8/2l5/8/1N5K b - 0 0".parse().unwrap();
        let mut order = MoveOrdering::new();
        let mv = p.read_move("B1A3".into()).unwrap();
        order.set_previous(1, Some(p.read_move("C4C3".into()).unwrap()));
        order.record_probe(&p, 1, 4, mv, true);
        assert_eq!(order.quiet_score(p.side, 1, mv), 32);
        assert_eq!(order.quiet_score(!p.side, 1, mv), 0);
        assert_eq!(order.quiet_score(p.side, 2, mv), 16);
        order.record_probe(&p, 1, 4, mv, false);
        assert_eq!(order.quiet_score(p.side, 1, mv), 0);
    }

    #[test]
    fn history_breaks_capture_ties() {
        let p: Position = "7k/8/8/8/8/l1l5/8/1N5K b - 0 0".parse().unwrap();
        let mut order = MoveOrdering::new();
        for name in ["B1A3", "B1C3"] {
            let mv = p.read_move(name.into()).unwrap();
            order.record_probe(&p, 1, 4, mv, true);
            let mut picker = MovePicker::new(&p);
            assert_eq!(picker.next_ordered(&p, Some((&order, 1))), Some(mv));
            order.record_probe(&p, 1, 4, mv, false);
        }
    }

    #[test]
    fn killers_are_distinct_local_to_the_ply_and_must_be_generated() {
        let mut order = MoveOrdering::new();
        let mut moves = [1, 2, 3].map(|mv| ExtMove { mv, score: 0 });
        for mv in [1, 3, 2, 2] {
            order.record_quiet_cutoff(Side::Black, 1, 1, mv);
        }
        assert_eq!(order.killers[2], [None, None]);
        assert_eq!(order.killers[1], [Some(2), Some(3)]);
        order.order_quiets(&mut moves, Side::Black, 1);
        assert_eq!(moves.each_ref().map(|m| m.mv), [2, 3, 1]);
        order.record_quiet_cutoff(Side::Black, 1, 1, 4);
        order.order_quiets(&mut moves, Side::Black, 1);
        assert_eq!(moves.each_ref().map(|m| m.mv), [2, 3, 1]);
    }

    #[test]
    fn history_rewards_depth_and_is_shared_only_with_the_same_side() {
        let mut order = MoveOrdering::new();
        let mut moves = [1, 2, 3].map(|mv| ExtMove { mv, score: 0 });
        order.record_quiet_cutoff(Side::Black, 1, 3, 3);
        order.record_quiet_cutoff(Side::Black, 1, 2, 2);
        order.record_quiet_cutoff(Side::Black, 1, 2, 2);
        order.order_quiets(&mut moves, Side::White, 2);
        assert_eq!(moves.each_ref().map(|m| m.mv), [1, 2, 3]);
        order.order_quiets(&mut moves, Side::Black, 3);
        assert_eq!(moves.each_ref().map(|m| m.mv), [3, 2, 1]);
        assert_eq!(moves.each_ref().map(|m| m.score), [9, 8, 0]);
        order.order_quiets(&mut moves, Side::Black, 1);
        assert_eq!(moves.each_ref().map(|m| m.mv), [2, 3, 1]);
    }

    fn assert_capture_order(position: &Position, mut picker: MovePicker) {
        let values: Vec<_> = std::iter::from_fn(|| picker.next_move(position))
            .map(|mv| PIECE_VALUES[get_capture(mv) as usize])
            .collect();
        assert!(values[0] > *values.last().unwrap());
        assert!(values.windows(2).all(|pair| pair[0] >= pair[1]));
    }

    #[test]
    fn quiescence_prioritizes_more_valuable_victims() {
        let position = "7k/8/8/8/8/l1n5/8/1N5K b - 0 0".parse().unwrap();
        assert_capture_order(&position, MovePicker::qsearch());
    }

    #[test]
    fn quiescence_prefers_free_light_infantry_to_a_defended_knight() {
        let p: Position = "7k/8/8/8/2l5/l1n5/8/1N5K b - 0 0".parse().unwrap();
        let mut picker = MovePicker::qsearch();
        for name in ["B1A3", "B1C3"] {
            assert_eq!(
                picker.next_move(&p),
                Some(p.read_move(name.into()).unwrap())
            );
        }
        assert_eq!(picker.next_move(&p), None);
    }

    #[test]
    fn a_defended_shot_risks_only_the_arrow() {
        let p: Position = "7k/8/8/8/2l5/2n5/l7/C6K b - 0 0".parse().unwrap();
        let mut list = MoveList::new();
        list.generate(&p, GenType::Captures);
        order_quiescence_captures(list.slice_mut(0), &p);
        let shot = p.read_move("A1C3S".into()).unwrap();
        let m = list.slice(0).iter().find(|m| m.mv == shot).unwrap();
        assert_eq!(
            m.score,
            PIECE_VALUES[PieceType::Knight as usize] - PIECE_VALUES[PieceType::Arrow as usize]
        );
    }

    #[test]
    fn quiescence_defers_transfers_without_losing_evasions() {
        use crate::types::is_demise;
        for (mfen, only_transfers) in [
            ("7k/8/8/8/8/8/4l3/2NPK3 b LNR 0 0", false),
            ("k6p/3N4/1K6/8/B7/8/8/8 w - 0 0", true),
        ] {
            let p: Position = mfen.parse().unwrap();
            assert_ne!(p.checkers(), 0);
            let mut picker = MovePicker::qsearch();
            let mut actual: Vec<_> = std::iter::from_fn(|| picker.next_move(&p))
                .filter(|&mv| p.is_legal(mv))
                .collect();
            let split = actual.iter().position(|&mv| is_demise(mv)).unwrap();
            assert_eq!(split == 0, only_transfers);
            assert!(actual[split..].iter().all(|&mv| is_demise(mv)));
            let mut legal = MoveList::new();
            legal.generate(&p, GenType::Legal);
            let mut expected: Vec<_> = legal.slice(0).iter().map(|m| m.mv).collect();
            actual.sort_unstable();
            expected.sort_unstable();
            assert_eq!(actual, expected);
        }
    }

    #[test]
    fn captures_precede_quiet_evasions_in_both_searches() {
        let position: Position = "7k/8/8/8/8/8/4l3/2N1K3 b - 0 0".parse().unwrap();
        assert_ne!(position.checkers(), 0);
        assert_capture_order(&position, MovePicker::new(&position));
        assert_capture_order(&position, MovePicker::qsearch());
    }

    #[test]
    fn table_moves_must_match_generation_and_follow_pv_priority() {
        let position: Position = "3k4/8/8/8/8/8/8/B3K3 b R2A 0 0".parse().unwrap();
        let collect = |pv, tt| {
            let mut picker = MovePicker::for_search(&position, pv, tt);
            std::iter::from_fn(|| picker.next_move(&position)).collect::<Vec<_>>()
        };
        let original = collect(None, None);
        let drop = position.read_move("F3C".into()).unwrap();
        let shot = position.read_move("A1A2S".into()).unwrap();
        let invalid_drop = position.read_move("F7C".into()).unwrap();
        assert_eq!(collect(None, Some(invalid_drop)), original);
        assert_eq!(collect(Some(shot), Some(drop))[0], shot);
        let mut ordered = collect(None, Some(drop));
        assert_eq!(ordered[0], drop);
        ordered[0..=original.iter().position(|&mv| mv == drop).unwrap()].rotate_left(1);
        assert_eq!(ordered, original);
    }

    #[test]
    fn previous_pv_move_is_first_and_not_repeated() {
        let position: Position = crate::position::INITIAL.parse().unwrap();
        let mut picker = MovePicker::new(&position);
        let mut expected: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        let preferred = expected.pop().unwrap();
        let mut picker = MovePicker::for_search(&position, Some(preferred), None);
        assert_eq!(picker.next_move(&position), Some(preferred));
        let rest: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        assert_eq!(rest, expected);
    }
}
