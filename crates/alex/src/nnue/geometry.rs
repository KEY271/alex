//! Extra features reconstructed from one legacy sparse view. Training and search
//! share this implementation, including the handling of blockers and board edges.
use crate::{
    bitboard::KG_BITBOARD,
    types::{Side, Square},
};
use num_traits::FromPrimitive;

pub const ROYAL_ROWS: usize = 576 + 8 + 3;
pub const SLOTS: usize = 20;
const EMPTY: usize = 20;

fn squares(mut bits: u64) -> impl Iterator<Item = usize> {
    std::iter::from_fn(move || {
        if bits == 0 {
            return None;
        }
        let square = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        Some(square)
    })
}

fn attacks(kind: usize, sq: usize, occ: u64) -> u64 {
    let side = if kind < 10 { Side::Black } else { Side::White };
    let piece = kind % 10 + 1 + 16 * (kind / 10);
    let basic = KG_BITBOARD.movable_sq[piece][sq];
    basic
        | match kind % 10 {
            1 => KG_BITBOARD.heavy_attacks(1 << sq, occ, side),
            8 | 9 => KG_BITBOARD.arrow_attacks(occ, Square::from_usize(sq).unwrap()),
            _ => 0,
        }
}

/// Each royal has eight local cells, a status and an attack count. The final
/// embedding index denotes padding, including the cells of a captured royal.
pub fn encode(indices: &[usize]) -> Result<[u16; SLOTS], &'static str> {
    let crown = indices
        .iter()
        .find(|&&i| (1344..1408).contains(&i))
        .ok_or("Missing crown")?
        - 1344;
    let flip = if crown % 8 >= 4 { 7 } else { 0 };
    let crown = crown ^ flip;
    let mut board = [EMPTY; 64];
    let mut occ = 0u64;
    let mut royals = [None; 2];
    for &i in indices {
        if i >= 1280 {
            continue;
        }
        let sq = i % 64 ^ flip;
        let kind = i / 64;
        if board[sq] != EMPTY {
            return Err("Duplicate occupied square");
        }
        board[sq] = kind;
        occ |= 1 << sq;
        if kind == 2 || kind == 3 {
            royals[kind - 2] = Some(sq);
        }
    }
    let mut effects = [[0usize; 64]; 2];
    for sq in squares(occ) {
        let kind = board[sq];
        for dst in squares(attacks(kind, sq, occ)) {
            effects[kind / 10][dst] += 1;
        }
    }
    let mut out = [ROYAL_ROWS as u16; SLOTS];
    for (r, location) in royals.into_iter().enumerate() {
        let base = r * 10;
        out[base + 8] = (576 + r * 4 + 3) as u16;
        let Some(sq) = location else {
            continue;
        };
        let status = if sq == crown {
            0
        } else if indices.contains(&1474) {
            2
        } else {
            1
        };
        out[base + 8] = (576 + r * 4 + status) as u16;
        out[base + 9] = (584 + effects[1][sq].min(2)) as u16;
        let pattern = KG_BITBOARD.movable_sq[3 + r][sq];
        for (dir, (dx, dy)) in [
            (-1, -1),
            (0, -1),
            (1, -1),
            (-1, 0),
            (1, 0),
            (-1, 1),
            (0, 1),
            (1, 1),
        ]
        .into_iter()
        .enumerate()
        {
            let x = (sq % 8) as i32 + dx;
            let y = (sq / 8) as i32 + dy;
            let (owner, attack, defense, mobile) = if (0..8).contains(&x) && (0..8).contains(&y) {
                let dst = (y * 8 + x) as usize;
                let mobile = usize::from(pattern & (1 << dst) != 0);
                (
                    board[dst] / 10,
                    effects[1][dst].min(2),
                    (effects[0][dst] - mobile).min(2),
                    mobile,
                )
            } else {
                (3, 0, 0, 0)
            };
            out[base + dir] =
                ((((dir * 4 + owner) * 3 + attack) * 3 + defense) * 2 + mobile) as u16;
        }
    }
    Ok(out)
}
