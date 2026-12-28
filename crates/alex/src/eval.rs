use std::sync::LazyLock;

use num_traits::FromPrimitive;

use crate::{
    bitboard::KG_BITBOARD,
    foreach_bb,
    types::{Piece, Side, PIECE_NB, VALUE_WIN},
};

use super::{
    position::Position,
    types::{PieceType, Value, PIECE_TYPE_NB, SQUARE_NB},
};

/// Piece values (L H K P G N R A B C), own/enemy crown influence,
/// double influence, defended and attacked pieces (one/two effects),
/// board discount and crown transfer penalty. Multipliers use units of 1/1024.
pub type Weights = [i16; 19];
pub const DEFAULT_WEIGHTS: Weights = [
    100, 200, 800, 600, 400, 400, 400, 400, 800, 1200, 70, 100, 1800, 30, 30, 30, 30, 200, 200,
];

pub struct Classical {
    weights: Weights,
    table: Vec<Value>,
}

pub enum Evaluator {
    Classical(Classical),
    Neural(Box<crate::nnue::Network>),
    Hybrid(Box<crate::nnue::Network>),
}

/// Teacher used to generate and label the Stage 5 dataset.
pub static STAGE3: LazyLock<Evaluator> = LazyLock::new(|| {
    let network = crate::nnue::Network::load(include_bytes!("../../../training/nnue/stage3.nnue"))
        .expect("Invalid embedded Stage 3 NNUE");
    Evaluator::Neural(Box::new(network))
});

fn stage5_network() -> Box<crate::nnue::Network> {
    let network = crate::nnue::Network::load(include_bytes!("../../../training/nnue/stage5.nnue"))
        .expect("Invalid embedded Stage 5 NNUE");
    Box::new(network)
}

/// Unmodified Stage 5 for comparisons.
pub static STAGE5: LazyLock<Evaluator> = LazyLock::new(|| Evaluator::Neural(stage5_network()));

/// Shared by timed search and the GUI's static evaluation graph.
pub static HYBRID: LazyLock<Evaluator> = LazyLock::new(|| Evaluator::Hybrid(stage5_network()));

/// Classical baseline for training and paired comparisons.
pub static DEFAULT: LazyLock<Evaluator> = LazyLock::new(|| Evaluator::new(DEFAULT_WEIGHTS));

impl Evaluator {
    pub fn new(weights: Weights) -> Self {
        Self::Classical(Classical {
            table: init_kkpee(&weights),
            weights,
        })
    }

    pub fn evaluate(&self, position: &Position) -> Value {
        match self {
            Self::Classical(model) => model.evaluate(position),
            Self::Neural(model) | Self::Hybrid(model) => {
                self.adjust(position, model.evaluate(position))
            }
        }
    }

    /// Apply the same linear ramp to fresh and incremental network scores.
    pub(crate) fn adjust(&self, p: &Position, score: Value) -> Value {
        const START: i32 = 4000;
        const FULL: i32 = 6000;
        let magnitude = i32::from(score).abs();
        if !matches!(self, Self::Hybrid(_)) || magnitude <= START {
            return score;
        }
        let leader = if score > 0 { p.side } else { !p.side };
        let weight = magnitude.min(FULL) - START;
        let bonus = conversion_score(p, leader) * weight / (FULL - START);
        (i32::from(score) + i32::from(score.signum()) * bonus)
            .clamp(1 - i32::from(VALUE_WIN), i32::from(VALUE_WIN) - 1) as Value
    }
}

/// Prefer progress against the trailing crown while preserving material.
/// All terms are relative to the leader, independent of whose turn it is.
fn conversion_score(p: &Position, leader: Side) -> i32 {
    let defender = !leader;
    let crown = p.crown_sq(defender) as usize;
    let targets = KG_BITBOARD.movable_sq[p.grid[crown] as usize][crown];
    let influence = effects(p);
    let mut score = material(p, &DEFAULT_WEIGHTS) / 16;
    if leader == Side::White {
        score = -score;
    }
    // Estimate escape squares with the current occupancy. The crown itself
    // contributes one defensive effect on every target.
    foreach_bb!(targets, sq, {
        let i = sq as usize;
        let attacks = influence[leader as usize][i];
        if attacks == 0 && p.pieces_side(defender) & (1 << i) == 0 {
            score -= 60;
        }
        score += 20 * attacks.min(2) as i32;
        score -= 12 * (influence[defender as usize][i] - 1).min(2) as i32;
    });
    // Encourage bringing reinforcements into range before they cover an exit.
    let mobile = p.pieces_side(leader)
        & !p.pieces_pt(PieceType::Arrow)
        & !(1 << p.crown_sq(leader) as usize);
    foreach_bb!(mobile, sq, {
        score += 4 * (5 - dist(sq as usize, crown) as i32).max(0);
    });
    score
}

fn index_kkpee(bking: usize, wking: usize, sq: usize, pc: Piece, m1: usize, m2: usize) -> usize {
    bking * SQUARE_NB * SQUARE_NB * PIECE_NB * 3 * 3
        + wking * SQUARE_NB * PIECE_NB * 3 * 3
        + sq * PIECE_NB * 3 * 3
        + pc as usize * 3 * 3
        + m1 * 3
        + m2
}

fn dist(sq1: usize, sq2: usize) -> usize {
    (sq1 / 8).abs_diff(sq2 / 8).max((sq1 % 8).abs_diff(sq2 % 8))
}

fn init_kkpee(w: &Weights) -> Vec<Value> {
    let mut our_eff = [0; 9];
    let mut opp_eff = [0; 9];
    for d in 0..9 {
        our_eff[d] = i32::from(w[10]) * 1024 / (d as i32 + 1);
        opp_eff[d] = i32::from(w[11]) * 1024 / (d as i32 + 1);
    }
    let multi_eff = [0, 1024, i32::from(w[12])];
    let mut our_eff_table = [[[0.0; 3]; SQUARE_NB]; SQUARE_NB];
    let mut opp_eff_table = [[[0.0; 3]; SQUARE_NB]; SQUARE_NB];
    for king in 0..SQUARE_NB {
        for sq in 0..SQUARE_NB {
            for m in 0..3 {
                let d = dist(king, sq);
                our_eff_table[king][sq][m] =
                    f64::from(our_eff[d]) * f64::from(multi_eff[m]) / (1024.0 * 1024.0);
                opp_eff_table[king][sq][m] =
                    f64::from(opp_eff[d]) * f64::from(multi_eff[m]) / (1024.0 * 1024.0);
            }
        }
    }
    let our_eff_to_piece = [0, i32::from(w[13]), i32::from(w[14])];
    let opp_eff_to_piece = [0, i32::from(w[15]), i32::from(w[16])];

    let mut kkpee = vec![0; SQUARE_NB * SQUARE_NB * SQUARE_NB * PIECE_NB * 3 * 3];

    for pc in 0..PIECE_NB {
        if Piece::PAD1 as usize <= pc && pc <= Piece::PAD6 as usize {
            continue;
        }
        let pc = Piece::from_usize(pc).unwrap();
        for bking in 0..SQUARE_NB {
            for wking in 0..SQUARE_NB {
                for sq in 0..SQUARE_NB {
                    for m1 in 0..3 {
                        for m2 in 0..3 {
                            let mut score = 0.0;
                            score += our_eff_table[bking][sq][m1];
                            score += opp_eff_table[wking][sq][m1];
                            score -= our_eff_table[wking][sq][m2];
                            score -= opp_eff_table[bking][sq][m2];
                            if pc != Piece::None {
                                let s = w[pc.pt() as usize - 1] as i32 * i32::from(w[17]) / 1024;
                                if pc.side() == Side::Black {
                                    score += our_eff_to_piece[m1] as f64;
                                    score -= opp_eff_to_piece[m2] as f64;
                                    score -= s as f64;
                                } else {
                                    score -= our_eff_to_piece[m2] as f64;
                                    score += opp_eff_to_piece[m1] as f64;
                                    score += s as f64;
                                }
                            }
                            kkpee[index_kkpee(bking, wking, sq, pc, m1, m2)] = score as Value;
                        }
                    }
                }
            }
        }
    }

    kkpee
}

/// Returns a static evaluation of the position from the point of view of the side to move.
pub fn eval(position: &Position) -> Value {
    DEFAULT.evaluate(position)
}

fn material(position: &Position, w: &Weights) -> i32 {
    let mut value: i32 = 0;
    let black_pieces = position.piece_count[Side::Black as usize];
    let white_pieces = position.piece_count[Side::White as usize];
    for i in 1..PIECE_TYPE_NB {
        let pt = PieceType::from_usize(i).unwrap();
        value += i32::from(w[i - 1]) * (black_pieces[i] as i32 - white_pieces[i] as i32);
        if pt != PieceType::King
            && pt != PieceType::Prince
            && pt != PieceType::Archer1
            && pt != PieceType::Archer2
        {
            value += i32::from(w[i - 1]) * position.count_hand(Side::Black, pt) as i32;
            value -= i32::from(w[i - 1]) * position.count_hand(Side::White, pt) as i32;
        }
    }

    value
}

impl Classical {
    fn evaluate(&self, position: &Position) -> Value {
        let w = &self.weights;
        let mut value = material(position, w);
        let [black_effects, white_effects] = effects(position);
        let bking = position.crown_sq(Side::Black) as usize;
        let wking = position.crown_sq(Side::White) as usize;
        for sq in 0..SQUARE_NB {
            value += self.table[index_kkpee(
                bking,
                wking,
                sq,
                position.grid[sq],
                black_effects[sq].min(2),
                white_effects[sq].min(2),
            )] as i32;
        }

        value -= i32::from(w[18]) * position.demise[Side::Black as usize] as i32;
        value += i32::from(w[18]) * position.demise[Side::White as usize] as i32;

        let value = value.clamp(
            1 - i32::from(crate::types::VALUE_WIN),
            i32::from(crate::types::VALUE_WIN) - 1,
        ) as Value;
        if position.side == Side::Black {
            value
        } else {
            -value
        }
    }
}

fn effects(position: &Position) -> [[usize; SQUARE_NB]; 2] {
    let mut black_effects = position.effects[Side::Black as usize];
    let mut white_effects = position.effects[Side::White as usize];
    let black_archer: u64 = position.pieces_pt_side(PieceType::Archer1, Side::Black)
        | position.pieces_pt_side(PieceType::Archer2, Side::Black);
    let white_archer: u64 = position.pieces_pt_side(PieceType::Archer1, Side::White)
        | position.pieces_pt_side(PieceType::Archer2, Side::White);
    foreach_bb!(black_archer, sq, {
        foreach_bb!(position.arrow_attacks(sq), sq2, {
            black_effects[sq2 as usize] += 1;
        });
    });
    foreach_bb!(white_archer, sq, {
        foreach_bb!(position.arrow_attacks(sq), sq2, {
            white_effects[sq2 as usize] += 1;
        });
    });
    foreach_bb!(position.heavy_attacks(Side::Black), sq, {
        black_effects[sq as usize] += 1;
    });
    foreach_bb!(position.heavy_attacks(Side::White), sq, {
        white_effects[sq as usize] += 1;
    });

    [black_effects, white_effects]
}

/// Black-relative sufficient statistics for fitting the smooth (unrounded)
/// version of KKPEE. The board discount and double influence are multiplicative.
pub fn training_features(p: &Position) -> [f64; 29] {
    let mut x = [0.; 29];
    let effects = effects(p);
    for (side, sign) in [(Side::Black, 1.), (Side::White, -1.)] {
        let i = side as usize;
        for pt in 1..PIECE_TYPE_NB {
            x[pt - 1] += sign * p.piece_count[i][pt] as f64;
            let kind = PieceType::from_usize(pt).unwrap();
            if !matches!(
                kind,
                PieceType::King | PieceType::Prince | PieceType::Archer1 | PieceType::Archer2
            ) {
                x[10 + pt - 1] += sign * p.count_hand(side, kind) as f64;
            }
        }
        for (sq, &count) in effects[i].iter().enumerate() {
            if count == 0 {
                continue;
            }
            let offset = count.min(2) - 1;
            x[20 + offset] += sign / (1 + dist(sq, p.crown_sq(side) as usize)) as f64;
            x[22 + offset] += sign / (1 + dist(sq, p.crown_sq(!side) as usize)) as f64;
            let piece = p.grid[sq];
            if piece != Piece::None {
                let base = if piece.side() == side { 24 } else { 26 };
                x[base + offset] += sign;
            }
        }
        x[28] -= sign * p.demise[i] as f64;
    }
    x
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_ramps_up_for_either_turn_and_reserves_terminal_scores() {
        for (turn, sign) in [("w", 1), ("b", -1)] {
            let p: Position = format!("k7/8/8/8/8/5gg1/5g2/7K {turn} n2 0 0")
                .parse()
                .unwrap();
            let bonus = conversion_score(&p, Side::White) as Value;
            assert!(bonus > 0);
            for score in [0, 4000, 5000, 6000, 8000] {
                let expected = match score {
                    0 | 4000 => score,
                    5000 => score + bonus / 2,
                    _ => score + bonus,
                };
                assert_eq!(HYBRID.adjust(&p, sign * score), sign * expected);
                assert_eq!(STAGE5.adjust(&p, sign * score), sign * score);
            }
            let limit = sign * (VALUE_WIN - 1);
            assert_eq!(HYBRID.adjust(&p, limit), limit);
        }
    }

    #[test]
    fn pressure_follows_the_crown_after_a_transfer() {
        let near_king = "k7/8/8/8/8/1g6/8/K6P";
        let near_prince = "k7/8/8/8/8/6g1/8/K6P";
        let score = |board: &str, transfers| {
            let p = format!("{board} w - {transfers} 0").parse().unwrap();
            conversion_score(&p, Side::White)
        };
        assert!(score(near_king, 0) > score(near_prince, 0));
        assert!(score(near_king, 1) < score(near_prince, 1));
    }

    #[test]
    fn smooth_features_track_integer_evaluation_for_both_turns() {
        let w = DEFAULT_WEIGHTS.map(f64::from);
        for turn in ["b", "w"] {
            let p: Position = format!("3kp3/2h5/6l1/3N4/3H4/1B6/3P4/4K3 {turn} Lr 1 0")
                .parse()
                .unwrap();
            let x = training_features(&p);
            assert_eq!(x[10], 1.);
            assert_eq!(x[16], -1.);
            assert_eq!(x[28], -1.);
            let mut value = 0.;
            for i in 0..10 {
                value += w[i] * (x[i] * (1. - w[17] / 1024.) + x[10 + i]);
            }
            value +=
                w[10] * (x[20] + x[21] * w[12] / 1024.) + w[11] * (x[22] + x[23] * w[12] / 1024.);
            for i in 0..4 {
                value += w[13 + i] * x[24 + i];
            }
            value += w[18] * x[28];
            let sign = if p.side == Side::Black { 1. } else { -1. };
            assert!((value - sign * f64::from(eval(&p))).abs() < 15.);
        }
    }
}
