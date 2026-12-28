//! Position identity for Macedonian shogi. Move history and piece-list order
//! are excluded so repetitions can be detected across different paths.

use std::{array, sync::LazyLock};

use rand::{RngCore, SeedableRng};
use rand_xoshiro::Xoshiro256StarStar;

use crate::{
    position::Position,
    types::{Piece, PieceType, Side, Square, PIECE_NB, SIDE_NB, SQUARE_NB},
};

const HAND_TYPES: [PieceType; 6] = [
    PieceType::Light,
    PieceType::Heavy,
    PieceType::General,
    PieceType::Knight,
    PieceType::Arrow,
    PieceType::Archer0,
];

struct Keys {
    pieces: [[u64; SQUARE_NB]; PIECE_NB],
    // Each count in Hand occupies four bits. Use a distinct key per count.
    hands: [[[u64; 16]; HAND_TYPES.len()]; SIDE_NB],
    transfers: [[u64; 3]; SIDE_NB],
    white_to_move: u64,
}

static KEYS: LazyLock<Keys> = LazyLock::new(|| {
    let mut rng = Xoshiro256StarStar::seed_from_u64(0x414c4558);
    Keys {
        pieces: array::from_fn(|_| array::from_fn(|_| rng.next_u64())),
        hands: array::from_fn(|_| array::from_fn(|_| array::from_fn(|_| rng.next_u64()))),
        transfers: array::from_fn(|_| array::from_fn(|_| rng.next_u64())),
        white_to_move: rng.next_u64(),
    }
});

pub(crate) fn piece(piece: Piece, square: Square) -> u64 {
    KEYS.pieces[piece as usize][square as usize]
}

pub(crate) fn turn_delta() -> u64 {
    KEYS.white_to_move
}

pub(crate) fn drop_delta(position: &Position, pt: PieceType) -> u64 {
    let side = position.side as usize;
    let old = position.hands[side];
    let new = old - crate::types::to_hand(pt);
    let mut delta = 0;
    for (i, kind) in HAND_TYPES.into_iter().enumerate() {
        let keys = &KEYS.hands[side][i];
        let before = crate::types::count_hand(old, kind);
        let after = crate::types::count_hand(new, kind);
        if before != after {
            delta ^= keys[before as usize] ^ keys[after as usize];
        }
    }
    delta
}

pub(crate) fn state(position: &Position) -> u64 {
    // A standalone transfer leaves the turn unchanged. Counts 0 and 2 have
    // the same crown but different transfer rights and evaluation.
    let keys = &*KEYS;
    let mut key = if position.side == Side::White {
        keys.white_to_move
    } else {
        0
    };
    for side in [Side::Black, Side::White] {
        let i = side as usize;
        key ^= keys.transfers[i][position.demise[i]];
        // A captured loaded archer becomes an empty archer and separate arrows.
        for (j, pt) in HAND_TYPES.into_iter().enumerate() {
            key ^= keys.hands[i][j][position.count_hand(side, pt) as usize];
        }
    }
    key
}

#[cfg(test)]
pub(crate) fn recompute(position: &Position) -> u64 {
    let mut key = state(position);
    for (sq, &piece) in position.grid.iter().enumerate() {
        if piece != Piece::None {
            key ^= KEYS.pieces[piece as usize][sq];
        }
    }
    key
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    fn play(position: &mut Position, notation: &str) -> crate::types::Move {
        let mv = position.read_move(notation.into()).unwrap();
        position.do_move(mv, None);
        assert_eq!(position.zobrist_key(), recompute(position), "{notation}");
        mv
    }

    #[test]
    fn identity_includes_turn_both_hands_loads_and_exact_transfer_counts() {
        let mut keys = HashSet::new();
        for archer in ['A', 'B', 'C', 'a', 'b', 'c'] {
            for turn in ["b", "w"] {
                for hand in ["-", "R", "R2", "r", "r2", "Rr", "A", "a", "R2A", "L8"] {
                    for black in 0..=2 {
                        for white in 0..=2 {
                            let mfen = format!(
                                "3kp3/8/8/8/8/8/8/{archer}2PK3 {turn} {hand} {black} {white}"
                            );
                            let p: Position = mfen.parse().unwrap();
                            assert!(keys.insert(p.zobrist_key()), "{mfen}");
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn special_moves_match_fresh_mfen_and_undo() {
        let start = "3k4/8/8/8/8/8/8/B3K3 b R2Al 0 0";
        for (before, notation, after) in [
            (start, "A1A2S", "3k4/8/8/8/8/8/R7/A3K3 w R2Al 0 0"),
            (start, "A1R", "3k4/8/8/8/8/8/8/C3K3 w RAl 0 0"),
            (start, "F3C", "3k4/8/8/8/8/5C2/8/B3K3 w l 0 0"),
            (
                "3k4/8/8/8/8/8/R7/A3K3 b - 0 0",
                "A2A1",
                "3k4/8/8/8/8/8/8/B3K3 w - 0 0",
            ),
            (
                "3k4/8/8/8/8/c7/8/C3K3 b - 0 0",
                "A1A3S",
                "3k4/8/8/8/8/R7/8/B3K3 w R2A 0 0",
            ),
            (
                "3k4/8/8/8/8/p7/8/B3K3 b - 0 0",
                "A1A3S",
                "3k4/8/8/8/8/R7/8/A3K3 w - 0 0",
            ),
            (
                "3kb3/8/8/8/8/8/8/B2PK3 b - 0 0",
                "A1A2SD",
                "3kb3/8/8/8/8/8/R7/A2PK3 w - 1 0",
            ),
            (
                "3kp3/8/8/8/8/8/8/3PK3 w - 0 1",
                "D",
                "3kp3/8/8/8/8/8/8/3PK3 w - 0 2",
            ),
        ] {
            let mut position: Position = before.parse().unwrap();
            let key = position.zobrist_key();
            let mv = play(&mut position, notation);
            assert_eq!(position.to_string(), after);
            assert_eq!(
                position.zobrist_key(),
                after.parse::<Position>().unwrap().zobrist_key()
            );
            position.undo_move(mv);
            assert_eq!(position.zobrist_key(), key);
            assert_eq!(position.to_string(), before);
        }
    }

    #[test]
    fn separate_and_combined_transfers_transpose() {
        let mut separate: Position = "3kb3/8/8/8/8/8/8/B2PK3 b - 0 0".parse().unwrap();
        let mut combined = separate.clone();
        play(&mut separate, "D");
        assert_eq!(separate.side, Side::Black);
        play(&mut separate, "A1A2S");
        play(&mut combined, "A1A2SD");
        assert_eq!(separate.zobrist_key(), combined.zobrist_key());
    }
}
