use crate::movegen::GenType;

use super::{
    movegen::MoveList,
    position::Position,
    types::{get_capture, ExtMove, Move, Side, MAX_PLY, PIECE_TYPE_NB, SIDE_NB},
};

enum Stage {
    CapturesInit,
    Captures,
    NonCapturesInit,
    TacticalInit,
    Ordered,
}

pub struct MovePicker {
    cur: usize,
    moves: MoveList,
    stage: Stage,
    preferred: Option<Move>,
    preferred_pending: bool,
}

const PIECE_VALUES: [i32; PIECE_TYPE_NB] = [0, 100, 200, 800, 600, 400, 400, 400, 400, 800, 1200];

fn score_captures(moves: &mut [ExtMove]) {
    for ext_move in moves {
        let mv = ext_move.mv;
        let cap = get_capture(mv);
        ext_move.score = PIECE_VALUES[cap as usize];
    }
}

// The low 16 bits encode the squares, move type and crown transfer flag.
const HISTORY_SIZE: usize = 1 << 16;

fn history_index(side: Side, mv: Move) -> usize {
    side as usize * HISTORY_SIZE + (mv as usize & (HISTORY_SIZE - 1))
}

pub(crate) struct MoveOrdering {
    history: Vec<i32>,
    killers: [[Option<Move>; 2]; MAX_PLY],
}

impl MoveOrdering {
    pub(crate) fn new() -> Self {
        Self {
            history: vec![0; SIDE_NB * HISTORY_SIZE],
            killers: [[None; 2]; MAX_PLY],
        }
    }

    pub(crate) fn record_quiet_cutoff(&mut self, side: Side, ply: usize, depth: usize, mv: Move) {
        let score = &mut self.history[history_index(side, mv)];
        *score = score.saturating_add((depth * depth) as i32);

        let killers = &mut self.killers[ply];
        if killers[0] != Some(mv) {
            *killers = [Some(mv), killers[0]];
        }
    }

    fn order_quiets(&self, moves: &mut [ExtMove], side: Side, ply: usize) {
        for m in moves.iter_mut() {
            m.score = self.history[history_index(side, m.mv)];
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
                Stage::TacticalInit
            } else {
                Stage::CapturesInit
            },
        }
    }

    pub fn qsearch() -> Self {
        MovePicker {
            cur: 0,
            moves: MoveList::new(),
            stage: Stage::TacticalInit,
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

    fn next_generated(
        &mut self,
        position: &Position,
        ordering: Option<(&MoveOrdering, usize)>,
    ) -> Option<Move> {
        loop {
            match self.stage {
                Stage::CapturesInit => {
                    self.moves.generate(position, GenType::Captures);
                    score_captures(self.moves.slice_mut(0));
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
                Stage::TacticalInit => {
                    let kind = if position.checkers() != 0 {
                        GenType::Evasion
                    } else {
                        GenType::Captures
                    };
                    self.moves.generate(position, kind);
                    let moves = self.moves.slice_mut(0);
                    score_captures(moves);
                    // Keep generation order among equal victims and quiet evasions.
                    moves.sort_by_key(|m| -m.score);
                    self.stage = Stage::Ordered;
                }
                Stage::Ordered => {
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
        let position: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        let mut picker = MovePicker::new(&position);
        let mut expected: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        let preferred = expected.pop().unwrap();
        let mut picker = MovePicker::for_search(&position, Some(preferred), None);
        assert_eq!(picker.next_move(&position), Some(preferred));
        let rest: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        assert_eq!(rest, expected);
    }
}
