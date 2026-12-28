use crate::movegen::GenType;

use super::{
    movegen::MoveList,
    position::Position,
    types::{get_capture, ExtMove, Move, MAX_PLY, PIECE_TYPE_NB},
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
    pv: Option<Move>,
    pv_pending: bool,
}

const PIECE_VALUES: [i32; PIECE_TYPE_NB] = [0, 100, 200, 800, 600, 400, 400, 400, 400, 800, 1200];

fn score_captures(moves: &mut [ExtMove]) {
    for ext_move in moves {
        let mv = ext_move.mv;
        let cap = get_capture(mv);
        ext_move.score = PIECE_VALUES[cap as usize];
    }
}

pub(crate) struct MoveOrdering {
    killers: [[Option<Move>; 2]; MAX_PLY],
}

impl MoveOrdering {
    pub(crate) fn new() -> Self {
        Self {
            killers: [[None; 2]; MAX_PLY],
        }
    }

    pub(crate) fn record_quiet_cutoff(&mut self, ply: usize, mv: Move) {
        let killers = &mut self.killers[ply];
        if killers[0] != Some(mv) {
            *killers = [Some(mv), killers[0]];
        }
    }

    fn order_quiets(&self, moves: &mut [ExtMove], ply: usize) {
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
        Self::with_pv(position, None)
    }

    // The previous PV is valid only while the full path from the root matches.
    pub(crate) fn with_pv(position: &Position, pv: Option<Move>) -> Self {
        MovePicker {
            pv,
            pv_pending: pv.is_some(),
            cur: 0,
            moves: MoveList::new(),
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
            pv: None,
            pv_pending: false,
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
        if self.pv_pending {
            self.pv_pending = false;
            return self.pv;
        }
        while let Some(mv) = self.next_generated(position, ordering) {
            if Some(mv) != self.pv {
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
                        ordering.order_quiets(self.moves.slice_mut(0), ply);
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
            order.record_quiet_cutoff(1, mv);
        }
        order.order_quiets(&mut moves, 2);
        assert_eq!(moves.each_ref().map(|m| m.mv), [1, 2, 3]);
        order.order_quiets(&mut moves, 1);
        assert_eq!(moves.each_ref().map(|m| m.mv), [2, 3, 1]);
        order.record_quiet_cutoff(1, 4);
        order.order_quiets(&mut moves, 1);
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
    fn previous_pv_move_is_first_and_not_repeated() {
        let position: Position = "bngkpgnb/llhhhhll/8/8/8/8/LLHHHHLL/BNGPKGNB b - 0 0"
            .parse()
            .unwrap();
        let mut picker = MovePicker::new(&position);
        let mut expected: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        let preferred = expected.pop().unwrap();
        let mut picker = MovePicker::with_pv(&position, Some(preferred));
        assert_eq!(picker.next_move(&position), Some(preferred));
        let rest: Vec<_> = std::iter::from_fn(|| picker.next_move(&position)).collect();
        assert_eq!(rest, expected);
    }
}
