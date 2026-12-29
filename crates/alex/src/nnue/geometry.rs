//! Extra features reconstructed from sparse views. Training and search
//! share this implementation, including the handling of blockers and board edges.
use crate::{
    bitboard::KG_BITBOARD,
    types::{Side, Square},
};
use num_traits::FromPrimitive;

pub const ROYAL_ROWS: usize = 576 + 8 + 3;
// 400 attack pairs, 2 colors x 3 loads x 8 directions x 21 targets
// x 3 ranges, 12 return types and 6 supply/drop flags.
pub const THREAT_ROWS: usize = 400 + 2 * 3 * 8 * 21 * 3 + 12 + 6;
// At most 32 mobile pieces with 8 attacks each, four archers with
// 8 rays, 8 returns and one supply each, and two drop flags.
pub const SLOTS: usize = 20 + 328;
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

fn attacks(kind: usize, sq: usize, occ: u64) -> (u64, u64) {
    let side = if kind < 10 { Side::Black } else { Side::White };
    let piece = kind % 10 + 1 + 16 * (kind / 10);
    let basic = KG_BITBOARD.movable_sq[piece][sq];
    let rays = if kind % 10 >= 7 {
        KG_BITBOARD.arrow_attacks(occ, Square::from_usize(sq).unwrap())
    } else {
        0
    };
    let targets = basic
        | match kind % 10 {
            1 => KG_BITBOARD.heavy_attacks(1 << sq, occ, side),
            8 | 9 => rays,
            _ => 0,
        };
    (targets, rays)
}

fn ray_index(
    side: usize,
    load: usize,
    src: usize,
    dst: usize,
    target: usize,
    range: usize,
) -> usize {
    let dx = (dst % 8) as i32 - (src % 8) as i32;
    let dy = (dst / 8) as i32 - (src / 8) as i32;
    let dir = (dy.signum() + 1) * 3 + dx.signum() + 1;
    let dir = (dir - i32::from(dir > 4)) as usize;
    400 + (((side * 3 + load) * 8 + dir) * 21 + target) * 3 + range
}

/// Each royal has eight local cells, a status and an attack count. The final
/// embedding index denotes padding, including the cells of a captured royal.
pub fn encode(indices: &[usize], threats: bool) -> Result<[u16; SLOTS], &'static str> {
    Ok(encode_views([indices], threats)?[0])
}

fn flip(crown: usize) -> usize {
    if crown % 8 >= 4 {
        7
    } else {
        0
    }
}

/// The second view, when supplied, must describe the same position rotated
/// by 180 degrees with colors swapped. Threat order is immaterial for sums.
pub(super) fn encode_views<const N: usize>(
    views: [&[usize]; N],
    threats: bool,
) -> Result<[[u16; SLOTS]; N], &'static str> {
    const {
        assert!(N == 1 || N == 2);
    }
    let indices = views[0];
    let mut crowns = [0; N];
    for (c, view) in crowns.iter_mut().zip(views) {
        *c = view
            .iter()
            .find(|&&i| (1344..1408).contains(&i))
            .ok_or("Missing crown")?
            - 1344;
    }
    // Work in the first normalized view. The other view always reverses
    // ranks, and reverses files only when both crowns use the same flip.
    let masks: [usize; N] = std::array::from_fn(|i| {
        if i == 0 {
            0
        } else {
            63 ^ flip(crowns[0]) ^ flip(crowns[i])
        }
    });
    let mut board = [EMPTY; 64];
    let mut occ = 0u64;
    let mut royals = [[None; 2]; 2];
    for &i in indices {
        if i >= 1280 {
            continue;
        }
        let sq = (i % 64) ^ flip(crowns[0]);
        let kind = i / 64;
        if board[sq] != EMPTY {
            return Err("Duplicate occupied square");
        }
        board[sq] = kind;
        occ |= 1 << sq;
        if matches!(kind % 10, 2 | 3) {
            royals[kind / 10][kind % 10 - 2] = Some(sq);
        }
    }
    let mut out = [[THREAT_ROWS as u16; SLOTS]; N];
    for row in &mut out {
        row[..20].fill(ROYAL_ROWS as u16);
    }
    let mut slot = 20;
    let mut push = |pair: [usize; N]| -> Result<(), &'static str> {
        if slot >= SLOTS {
            return Err("Too many threats");
        }
        for (row, index) in out.iter_mut().zip(pair) {
            row[slot] = index as u16;
        }
        slot += 1;
        Ok(())
    };
    let relative_kind = |kind: usize, view: usize| ((kind / 10) ^ view) * 10 + kind % 10;
    let mut effects = [[0usize; 64]; 2];
    for sq in squares(occ) {
        let kind = board[sq];
        let side = kind / 10;
        let (targets, rays) = attacks(kind, sq, occ);
        for dst in squares(targets) {
            effects[side][dst] += 1;
        }
        if !threats {
            continue;
        }
        for dst in squares(targets & occ) {
            push(std::array::from_fn(|v| {
                relative_kind(kind, v) * 20 + relative_kind(board[dst], v)
            }))?;
        }
        if kind % 10 < 7 {
            continue;
        }
        let load = kind % 10 - 7;
        let arrow = indices.contains(&(1304 + side * 32));
        if arrow && load < 2 {
            push(std::array::from_fn(|v| 3436 + (side ^ v) * 2 + load))?;
        }
        // A clear line is needed for both shooting and returning a loose arrow.
        for dst in squares(rays & occ) {
            let range = match (dst % 8).abs_diff(sq % 8).max((dst / 8).abs_diff(sq / 8)) {
                1 => 0,
                2 | 3 => 1,
                _ => 2,
            };
            let target = board[dst];
            push(std::array::from_fn(|v| {
                ray_index(
                    side ^ v,
                    load,
                    sq ^ masks[v],
                    dst ^ masks[v],
                    relative_kind(target, v),
                    range,
                )
            }))?;
            if load < 2 && target == side * 10 + 6 {
                push(std::array::from_fn(|v| {
                    3424 + ((side ^ v) * 2 + load) * 3 + range
                }))?;
            }
        }
    }
    if threats {
        for side in 0..2 {
            if indices.contains(&(1304 + side * 32)) && indices.contains(&(1308 + side * 32)) {
                push(std::array::from_fn(|v| 3440 + (side ^ v)))?;
            }
        }
    }
    for (side, out) in out.iter_mut().enumerate() {
        let mask = masks[side];
        let crown = crowns[side] ^ flip(crowns[side]);
        for (r, location) in royals[side].into_iter().enumerate() {
            let base = r * 10;
            out[base + 8] = (576 + r * 4 + 3) as u16;
            let Some(sq) = location else {
                continue;
            };
            let sq = sq ^ mask;
            let status = if sq == crown {
                0
            } else if views[side].contains(&1474) {
                2
            } else {
                1
            };
            out[base + 8] = (576 + r * 4 + status) as u16;
            out[base + 9] = (584 + effects[1 - side][sq ^ mask].min(2)) as u16;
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
                let (owner, attack, defense, mobile) = if (0..8).contains(&x) && (0..8).contains(&y)
                {
                    let dst = (y * 8 + x) as usize;
                    let mobile = usize::from(pattern & (1 << dst) != 0);
                    (
                        if board[dst ^ mask] == EMPTY {
                            2
                        } else {
                            (board[dst ^ mask] / 10) ^ side
                        },
                        effects[1 - side][dst ^ mask].min(2),
                        (effects[side][dst ^ mask] - mobile).min(2),
                        mobile,
                    )
                } else {
                    (3, 0, 0, 0)
                };
                out[base + dir] =
                    ((((dir * 4 + owner) * 3 + attack) * 3 + defense) * 2 + mobile) as u16;
            }
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn succession_and_blocked_attacks() {
        // Black king on A1, prince on B1, white heavy infantry on A3.
        let mut v = vec![128, 193, 11 * 64 + 16, 1344, 1472];
        let a = encode(&v, true).unwrap();
        assert_eq!([a[8], a[9], a[18]], [576, 585, 581]);
        assert!(a[20..].contains(&(11 * 20 + 2)));
        v.push(8);
        let b = encode(&v, true).unwrap();
        assert_eq!(b[9], 584);
        v[4] = 1474;
        assert_eq!(encode(&v, false).unwrap()[18], 582);
        v[4] = 1473;
        v[3] = 1345;
        let c = encode(&v, false).unwrap();
        assert_eq!([c[8], c[18]], [577, 580]);
        v.remove(0);
        let d = encode(&v, false).unwrap();
        assert_eq!(d[8], 579);
        assert!(d[..8].iter().all(|&i| i == ROYAL_ROWS as u16));
    }

    #[test]
    fn rays_returns_supply_and_reflection() {
        let mut v = vec![128, 1344, 1472, 8 * 64 + 1, 6 * 64 + 25, 1304, 1308];
        let a = encode(&v, true).unwrap();
        assert!(a[20..].contains(&3428)); // Loaded archer, B1 to B4.
        assert!(a[20..].contains(&3437));
        assert!(a[20..].contains(&3440));
        let flipped: Vec<_> = v
            .iter()
            .map(|&i| if i < 1280 || i == 1344 { i ^ 7 } else { i })
            .collect();
        assert_eq!(a, encode(&flipped, true).unwrap());
        v.push(9);
        assert!(!encode(&v, true).unwrap()[20..].contains(&3428));
        v.pop();
        v[3] = 9 * 64 + 1;
        let b = encode(&v, true).unwrap();
        assert!(!b[20..].iter().any(|i| (3424..3440).contains(i)));
    }

    #[test]
    fn repeated_attack_features_preserve_multiplicity() {
        // Two black infantry attack two white infantry.
        let v = [128, 1344, 1472, 1, 2, 10 * 64 + 9, 10 * 64 + 10];
        let a = encode(&v, true).unwrap();
        assert_eq!(a[20..].iter().filter(|&&i| i == 10).count(), 2);
    }
}
