//! Sparse inputs shared by the training data writer and the NNUE evaluator.

use crate::{
    position::Position,
    types::{Piece, PieceType, Side, Value, VALUE_WIN},
};

/// 32 pieces, eight loose arrows, two crowns and two transfer counters.
pub const MAX_ACTIVE: usize = 44;
pub const INPUTS: usize = 1478;

/// Visit one index per perspective, with the side to move first. Both views
/// see their own pieces moving up the board.
pub fn features(p: &Position, mut add: impl FnMut(usize, usize)) {
    let us = p.side;
    let rotate = if us == Side::Black { 0 } else { 63 };
    for (sq, &piece) in p.grid.iter().enumerate() {
        if piece != Piece::None {
            let relative = (piece.side() != us) as usize;
            let kind = (piece.pt() as usize - 1) * 64;
            add(
                relative * 640 + kind + (sq ^ rotate),
                (1 - relative) * 640 + kind + (sq ^ rotate ^ 63),
            );
        }
    }
    for (i, side) in [us, !us].into_iter().enumerate() {
        for (pt, offset, capacity) in [
            (PieceType::Light, 0, 8),
            (PieceType::Heavy, 8, 8),
            (PieceType::General, 16, 4),
            (PieceType::Knight, 20, 4),
            (PieceType::Arrow, 24, 4),
            (PieceType::Archer0, 28, 4),
        ] {
            for n in 0..p.count_hand(side, pt).min(capacity) as usize {
                let base = 1280 + offset + n;
                add(base + i * 32, base + (1 - i) * 32);
            }
        }
        let crown = p.crown_sq(side) as usize ^ rotate;
        add(1344 + i * 64 + crown, 1344 + (1 - i) * 64 + (crown ^ 63));
        let transfer = 1472 + p.demise[side as usize];
        add(transfer + i * 3, transfer + (1 - i) * 3);
    }
}

const WIDTH: usize = 128;
const HIDDEN: usize = 32;
const WORDS: usize = INPUTS.div_ceil(64);

struct Layer<const IN: usize, const OUT: usize> {
    weights: [[f32; OUT]; IN],
    bias: [f32; OUT],
}

impl<const IN: usize, const OUT: usize> Layer<IN, OUT> {
    fn read(mut next: impl FnMut() -> f32) -> Self {
        Self {
            weights: std::array::from_fn(|_| std::array::from_fn(|_| next())),
            bias: std::array::from_fn(|_| next()),
        }
    }

    fn apply(&self, input: &[f32; IN]) -> [f32; OUT] {
        let mut out = self.bias;
        for (&v, row) in input.iter().zip(&self.weights) {
            if v > 0. {
                let v = v.min(1.);
                for j in 0..OUT {
                    out[j] += v * row[j];
                }
            }
        }
        out
    }
}

/// Floating-point network. The first layer is shared by both views.
struct Legacy {
    scale: f32,
    embedding: Vec<[f32; WIDTH]>,
    bias: [f32; WIDTH],
    first: Layer<256, HIDDEN>,
    second: Layer<HIDDEN, HIDDEN>,
    output: Layer<HIDDEN, 1>,
}

impl Legacy {
    /// Load an ALXNNUE1 file produced by training/nnue/train.py.
    fn load(bytes: &[u8]) -> Result<Self, &'static str> {
        const FLOATS: usize = 1
            + (INPUTS + 1) * WIDTH
            + (2 * WIDTH + 1) * HIDDEN
            + (HIDDEN + 1) * HIDDEN
            + HIDDEN
            + 1;
        if !bytes.starts_with(b"ALXNNUE1") || bytes.len() != 8 + 4 * FLOATS {
            return Err("Invalid NNUE format or length");
        }
        let mut floats = bytes[8..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap()));
        if !floats.clone().all(f32::is_finite) {
            return Err("Non-finite NNUE weight");
        }
        let mut next = || floats.next().unwrap();
        let scale = next();
        if scale <= 0. {
            return Err("Invalid NNUE scale");
        }
        Ok(Self {
            scale,
            embedding: (0..INPUTS)
                .map(|_| std::array::from_fn(|_| next()))
                .collect(),
            bias: std::array::from_fn(|_| next()),
            first: Layer::read(&mut next),
            second: Layer::read(&mut next),
            output: Layer::read(next),
        })
    }

    fn forward(&self, input: &[f32; 256]) -> f32 {
        let h = self.first.apply(input);
        let h = self.second.apply(&h);
        self.output.apply(&h)[0] * self.scale
    }

    fn accumulator(&self) -> LegacyAccumulator<'_> {
        LegacyAccumulator {
            net: self,
            active: [[0; WORDS]; 2],
            sums: [self.bias.map(f64::from); 2],
        }
    }
}

/// Search-local first-layer sums, indexed by absolute color. Diffing the active
/// sets also handles undo and skipped evaluations in check. Accumulate in f64
/// to avoid drift during long sequences of floating-point additions/removals.
struct LegacyAccumulator<'a> {
    net: &'a Legacy,
    active: [[u64; WORDS]; 2],
    sums: [[f64; WIDTH]; 2],
}

impl LegacyAccumulator<'_> {
    fn update(&mut self, side: Side, visit: impl FnOnce(&mut dyn FnMut(usize, usize))) -> f32 {
        let mut next = [[0u64; WORDS]; 2];
        visit(&mut |a, b| {
            next[side as usize][a / 64] |= 1 << (a % 64);
            next[!side as usize][b / 64] |= 1 << (b % 64);
        });
        let mut input = [0.; 256];
        for (view, color) in input.chunks_exact_mut(WIDTH).zip([side, !side]) {
            let i = color as usize;
            let sum = &mut self.sums[i];
            for (word, &bits) in next[i].iter().enumerate() {
                let mut diff = self.active[i][word] ^ bits;
                while diff != 0 {
                    let bit = diff.trailing_zeros() as usize;
                    let row = &self.net.embedding[word * 64 + bit];
                    let sign = if bits & (1 << bit) != 0 { 1. } else { -1. };
                    for j in 0..WIDTH {
                        sum[j] += sign * f64::from(row[j]);
                    }
                    diff &= diff - 1;
                }
            }
            for j in 0..WIDTH {
                view[j] = sum[j] as f32;
            }
        }
        self.active = next;
        self.net.forward(&input)
    }

    /// Compare unrounded incremental inference with the trainer on sparse inputs.
    fn predict(&mut self, us: &[usize], them: &[usize]) -> Result<f32, &'static str> {
        if us.len() != them.len() || us.iter().chain(them).any(|&i| i >= INPUTS) {
            return Err("Invalid sparse inputs");
        }
        Ok(self.update(Side::Black, |add| {
            for (&a, &b) in us.iter().zip(them) {
                add(a, b);
            }
        }))
    }
}

pub mod geometry;
mod quantized;

enum Model {
    Legacy(Box<Legacy>),
    Integer(Box<quantized::Model>),
}

pub struct Network(Model);

impl Network {
    pub fn load(bytes: &[u8]) -> Result<Self, &'static str> {
        Ok(Self(if bytes.starts_with(b"ALXNNUE2") {
            Model::Integer(Box::new(quantized::Model::load(&bytes[8..])?))
        } else {
            Model::Legacy(Box::new(Legacy::load(bytes)?))
        }))
    }

    pub fn accumulator(&self) -> Accumulator<'_> {
        Accumulator(match &self.0 {
            Model::Legacy(net) => State::Legacy(net.accumulator()),
            Model::Integer(net) => State::Integer(net.accumulator()),
        })
    }

    pub fn evaluate(&self, p: &Position) -> Value {
        self.accumulator().evaluate(p)
    }
}

// Search already boxes the accumulator. Keep the legacy fast path inline.
#[allow(clippy::large_enum_variant)]
enum State<'a> {
    Legacy(LegacyAccumulator<'a>),
    Integer(quantized::Accumulator<'a>),
}

pub struct Accumulator<'a>(State<'a>);

impl Accumulator<'_> {
    pub fn predict(&mut self, us: &[usize], them: &[usize]) -> Result<f32, &'static str> {
        match &mut self.0 {
            State::Legacy(acc) => acc.predict(us, them),
            State::Integer(acc) => acc.predict(Side::Black, us, them),
        }
    }

    pub fn evaluate(&mut self, p: &Position) -> Value {
        let raw = match &mut self.0 {
            State::Legacy(acc) => acc.update(p.side, |add| features(p, add)),
            State::Integer(acc) => {
                let mut us = [0; MAX_ACTIVE];
                let mut them = [0; MAX_ACTIVE];
                let mut n = 0;
                features(p, |a, b| {
                    us[n] = a;
                    them[n] = b;
                    n += 1;
                });
                acc.forward::<true>(p.side, &us[..n], &them[..n])
                    .expect("valid position features")
            }
        };
        (raw.round() as Value).clamp(1 - VALUE_WIN, VALUE_WIN - 1)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    fn inputs(p: &Position) -> [BTreeSet<usize>; 2] {
        let mut views = [BTreeSet::new(), BTreeSet::new()];
        features(p, |a, b| {
            assert!(a < INPUTS && b < INPUTS);
            assert!(views[0].insert(a));
            assert!(views[1].insert(b));
        });
        views
    }

    #[test]
    fn perspectives_rotate_and_swap_on_turn_change() {
        let board = "3kp3/8/8/8/8/8/2C5/3PK3";
        let b: Position = format!("{board} b L2r 1 2").parse().unwrap();
        let w: Position = format!("{board} w L2r 1 2").parse().unwrap();
        let [us, them] = inputs(&b);
        assert!(us.contains(&(9 * 64 + 10)) && them.contains(&(19 * 64 + 53)));
        assert!(us.contains(&1280) && us.contains(&1281) && us.contains(&1336));
        assert!(us.contains(&(1344 + 3)) && us.contains(&(1408 + 59)));
        assert!(us.contains(&1473) && us.contains(&1477));
        assert_eq!(inputs(&w), [them, us]);
    }

    #[test]
    fn start_position_is_symmetric_and_has_no_active_hand_features() {
        let p: Position = crate::position::INITIAL.parse().unwrap();
        let [us, them] = inputs(&p);
        assert_eq!(us, them);
        assert_eq!(us.len(), 36);
        assert!(us.range(1280..1344).next().is_none());
    }

    #[test]
    fn all_eight_arrows_can_be_loose() {
        let p: Position = "angkpgna/llhhhhll/rrrrrrrr/8/8/8/LLHHHHLL/ANGPKGNA b - 0 0"
            .parse()
            .unwrap();
        for view in inputs(&p) {
            assert_eq!(view.len(), MAX_ACTIVE);
        }
    }

    #[test]
    fn incremental_matches_refresh_after_move_undo_and_skipped_nodes() {
        use crate::movegen::{GenType, MoveList};
        use rand::{Rng, SeedableRng};
        use rand_xoshiro::Xoshiro256StarStar;
        let mut rng = Xoshiro256StarStar::seed_from_u64(42);
        let network = Network(Model::Legacy(Box::new(Legacy {
            scale: 2804.,
            embedding: (0..INPUTS)
                .map(|_| std::array::from_fn(|_| rng.gen_range(-0.03..0.03)))
                .collect(),
            bias: [0.; WIDTH],
            first: Layer::read(|| rng.gen_range(-0.2..0.2)),
            second: Layer::read(|| rng.gen_range(-0.2..0.2)),
            output: Layer::read(|| rng.gen_range(-0.2..0.2)),
        })));
        let mut acc = network.accumulator();
        let mut p: Position = crate::position::INITIAL.parse().unwrap();
        let mut played = Vec::new();
        for ply in 0..150 {
            let mut list = MoveList::new();
            list.generate(&p, GenType::Legal);
            if list.size == 0 {
                break;
            }
            let mv = list.at(rng.gen_range(0..list.size)).mv;
            played.push(mv);
            p.do_move(mv, None);
            if ply % 3 != 0 {
                assert_eq!(acc.evaluate(&p), network.evaluate(&p));
            }
        }
        for mv in played.into_iter().rev() {
            p.undo_move(mv);
            assert_eq!(acc.evaluate(&p), network.evaluate(&p));
        }
    }

    #[test]
    fn network_loader_checks_weights_and_layout() {
        assert!(Network::load(b"ALXNNUE1").is_err());
        let mut bytes = b"ALXNNUE1".to_vec();
        bytes.extend_from_slice(&100f32.to_le_bytes());
        bytes.resize(12 + 4 * ((INPUTS + 1) * 128 + 257 * 32 + 33 * 32 + 33), 0);
        // Connect input 5 of the first view to one neuron in each layer.
        for offset in [
            5 * 128,
            (INPUTS + 1) * 128,
            (INPUTS + 1) * 128 + 257 * 32,
            (INPUTS + 1) * 128 + 257 * 32 + 33 * 32,
        ] {
            bytes[12 + offset * 4..16 + offset * 4].copy_from_slice(&2f32.to_le_bytes());
        }
        let network = Network::load(&bytes).unwrap();
        let mut model = network.accumulator();
        assert_eq!(model.predict(&[5], &[6]).unwrap(), 200.);
        assert_eq!(model.predict(&[6], &[5]).unwrap(), 0.);
        assert!(model.predict(&[INPUTS], &[0]).is_err());
        bytes[12..16].copy_from_slice(&f32::NAN.to_le_bytes());
        assert!(Network::load(&bytes).is_err());
    }
}
