//! Static exchange evaluation for captures on a single square.
use crate::{
    bitboard::KG_BITBOARD,
    position::Position,
    types::{get_capture, get_to, Bitboard, Move, PieceType, Side, Square, PIECE_TYPE_NB},
};

pub(crate) const VALUES: [i32; PIECE_TYPE_NB] =
    [0, 100, 200, 800, 600, 400, 400, 400, 400, 800, 1200];

/// The target stays occupied throughout. Only the original pieces outside
/// the target can attack it. A shot consumes ammunition without vacating its source.
struct Exchange<'a> {
    position: &'a Position,
    target: Square,
    occupied: Bitboard,
    boards: [Bitboard; PIECE_TYPE_NB],
}

impl Exchange<'_> {
    fn attackers(&self, side: Side, target: Square) -> (Bitboard, Bitboard) {
        let us = self.position.pieces_side(side) & self.occupied & !(1 << self.target as usize);
        let mut steps = 0;
        for pt in [
            PieceType::Light,
            PieceType::Heavy,
            PieceType::Knight,
            PieceType::General,
            PieceType::Archer0,
            PieceType::Archer1,
            PieceType::Archer2,
            PieceType::Prince,
            PieceType::King,
        ] {
            steps |= self.boards[pt as usize]
                & KG_BITBOARD.check_bb[pt.into_piece(side) as usize][target as usize];
        }
        let heavy = self.boards[PieceType::Heavy as usize] & us;
        if KG_BITBOARD.heavy_attacks(heavy, self.occupied, side) & (1 << target as usize) != 0 {
            steps |= if side == Side::Black {
                (1u64 << target as usize) >> 16
            } else {
                (1u64 << target as usize) << 16
            };
        }
        let archers =
            self.boards[PieceType::Archer1 as usize] | self.boards[PieceType::Archer2 as usize];
        (
            us & steps,
            us & archers & KG_BITBOARD.arrow_attacks(self.occupied, target),
        )
    }

    // Follow the least costly recapture. Either side can stop exchanging.
    fn gain(&mut self, side: Side, victim: i32) -> i32 {
        let (mut steps, shots) = self.attackers(side, self.target);
        let crown = self.position.crown_sq(side);
        while steps | shots != 0 {
            let mut cost = i32::MAX;
            let mut source = 0;
            for kind in [
                PieceType::Light,
                PieceType::Heavy,
                PieceType::Knight,
                PieceType::General,
                PieceType::Archer0,
                PieceType::Prince,
                PieceType::King,
                PieceType::Archer1,
                PieceType::Archer2,
            ] {
                let candidates = self.boards[kind as usize] & steps & !(1 << crown as usize);
                if candidates != 0 {
                    cost = VALUES[kind as usize];
                    source = candidates & candidates.wrapping_neg();
                    break;
                }
            }
            if shots != 0 && cost >= VALUES[PieceType::Arrow as usize] {
                let bit = shots & shots.wrapping_neg();
                let loaded = self.boards[PieceType::Archer2 as usize] & bit != 0;
                let kind = if loaded {
                    PieceType::Archer2
                } else {
                    PieceType::Archer1
                };
                self.boards[kind as usize] ^= bit;
                self.boards[kind as usize - 1] |= bit;
                cost = VALUES[PieceType::Arrow as usize];
            } else if source != 0 {
                self.occupied ^= source;
                if self.attackers(!side, crown) != (0, 0) {
                    self.occupied |= source;
                    steps ^= source;
                    continue;
                }
            } else {
                // A crown can end the exchange only on an undefended square.
                return if self.attackers(!side, self.target) == (0, 0) {
                    victim
                } else {
                    0
                };
            }
            return (victim - self.gain(!side, cost)).max(0);
        }
        0
    }
}

/// Called after the initial capture. Keep checks, evasions and transfers
/// outside this heuristic, and allow a one-infantry margin for positional gains.
pub(crate) fn losing_capture(position: &Position, mv: Move) -> bool {
    let target = get_to(mv);
    let captured = VALUES[get_capture(mv) as usize];
    let exposed = VALUES[position.grid[target as usize].pt() as usize];
    if exposed <= captured + 100 || target == position.crown_sq(!position.side) {
        return false;
    }
    let mut exchange = Exchange {
        position,
        target,
        occupied: position.pieces(),
        boards: position.boards,
    };
    exchange.gain(position.side, exposed) > captured + 100
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exchange_accounts_for_defenders_and_arrow_shots() {
        for (board, action, loses) in [
            ("7k/8/8/8/2l5/2l5/8/1N5K", "B1C3", true),
            ("7k/8/8/8/8/2l5/8/1N5K", "B1C3", false),
            ("7k/8/8/8/8/2l4b/8/1N5K", "B1C3", true),
            ("7k/8/8/1n6/8/2l5/8/1N1N3K", "B1C3", false),
            ("7k/8/8/8/2l5/2l5/8/2B4K", "C1C3S", true),
        ] {
            let mut position: Position = format!("{board} b - 0 0").parse().unwrap();
            let mv = position.read_move(action.into()).unwrap();
            position.do_move(mv, None);
            assert_eq!(losing_capture(&position, mv), loses, "{board}");
        }
    }
}
