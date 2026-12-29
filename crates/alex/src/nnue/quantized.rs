//! ALXNNUE2. Embeddings use Q12, dense weights Q8 and activations 0..255.
use super::{geometry, Side, INPUTS, MAX_ACTIVE, WORDS};
use std::io::{Cursor, Read};

const CROWN_ROWS: usize = INPUTS + 8 * 1344 + 20 * 225;

fn bucket(crown: usize) -> usize {
    match crown / 8 {
        0 => crown % 8,
        1 => 4 + crown % 8 / 2,
        2 | 3 => 6,
        _ => 7,
    }
}

fn relative(c: usize, i: usize) -> usize {
    INPUTS + 8 * 1344 + i / 64 * 225 + (i % 64 / 8 + 7 - c / 8) * 15 + i % 8 + 7 - c % 8
}

const FT: usize = 512;
const Q: i32 = 4096;
const DENSE: i32 = 256 * 255;
type Result<T> = std::result::Result<T, &'static str>;

fn bytes<const N: usize>(r: &mut Cursor<&[u8]>) -> Result<[u8; N]> {
    let mut data = [0; N];
    r.read_exact(&mut data).map_err(|_| "Truncated NNUE")?;
    Ok(data)
}

struct Dense<const N: usize> {
    weights: Vec<[i8; N]>,
    bias: [i32; N],
}

impl<const N: usize> Dense<N> {
    fn read(r: &mut Cursor<&[u8]>, inputs: usize) -> Result<Self> {
        let mut weights = Vec::with_capacity(inputs);
        for _ in 0..inputs {
            weights.push(bytes(r)?.map(|b| b as i8));
        }
        let mut bias = [0; N];
        for b in &mut bias {
            *b = i32::from_le_bytes(bytes(r)?);
            // Even 1024 full-scale products add less than 2^25.
            if b.unsigned_abs() > 1 << 27 {
                return Err("Invalid dense bias");
            }
        }
        Ok(Self { weights, bias })
    }

    fn apply(&self, x: &[u8]) -> [i32; N] {
        debug_assert_eq!(x.len(), self.weights.len());
        let mut out = self.bias;
        // Each u8 × i8 product fits in i16. Widen before accumulating.
        // The single-output dot product vectorizes better without a zero test.
        for (&a, row) in x.iter().zip(&self.weights) {
            if N == 1 || a != 0 {
                for j in 0..N {
                    out[j] += i32::from(i16::from(a) * i16::from(row[j]));
                }
            }
        }
        out
    }
}

fn activate(v: i32) -> u8 {
    ((v.clamp(0, DENSE) + 128) / 256) as u8
}

fn product(a: u8, b: u8) -> u8 {
    ((u16::from(a) * u16::from(b) + 127) / 255) as u8
}

fn pair(input: &[u8], out: &mut [u8]) {
    let (a, b) = input.split_at(out.len());
    for ((v, &x), &y) in out.iter_mut().zip(a).zip(b) {
        *v = product(x, y);
    }
}

fn nonlinear(z: [i32; 32]) -> [u8; 64] {
    let a = z.map(activate);
    let mut h = [0; 64];
    h[..32].copy_from_slice(&a);
    h[32..].copy_from_slice(&a.map(|v| product(v, v)));
    h
}

pub(super) struct Model {
    stage: u32,
    scale: f32,
    width: usize,
    rows: Vec<i16>,
    royal: Vec<[i16; 32]>,
    threats: Vec<[i16; 64]>,
    bias: [i32; FT],
    first: Dense<32>,
    second: Dense<32>,
    output: Dense<1>,
}

impl Model {
    pub(super) fn load(data: &[u8]) -> Result<Self> {
        let mut r = Cursor::new(data);
        let stage = u32::from_le_bytes(bytes(&mut r)?);
        let scale = f32::from_le_bytes(bytes(&mut r)?);
        if stage > 4 || !(0.0..=1e6).contains(&scale) || scale == 0.0 {
            return Err("Invalid NNUE2 header");
        }
        let count = if stage >= 2 { CROWN_ROWS } else { INPUTS };
        let width = match stage {
            4 => 384,
            3 => 448,
            _ => FT,
        };
        let rows = (0..count * width)
            .map(|_| Ok(i16::from_le_bytes(bytes(&mut r)?)))
            .collect::<Result<Vec<_>>>()?;
        let mut bias = [0; FT];
        for v in &mut bias[..width] {
            *v = i16::from_le_bytes(bytes(&mut r)?) as i32;
        }
        let mut royal = Vec::new();
        if stage >= 3 {
            for _ in 0..geometry::ROYAL_ROWS {
                let mut row = [0; 32];
                for w in &mut row {
                    *w = i16::from_le_bytes(bytes(&mut r)?);
                }
                royal.push(row);
            }
        }
        let mut threats = Vec::new();
        if stage == 4 {
            for _ in 0..geometry::THREAT_ROWS {
                let mut row = [0; 64];
                for w in &mut row {
                    *w = i16::from_le_bytes(bytes(&mut r)?);
                }
                threats.push(row);
            }
        }
        let net = Self {
            threats,
            stage,
            scale,
            width,
            royal,
            rows,
            bias,
            first: Dense::read(&mut r, if stage == 0 { 2 * FT } else { FT })?,
            second: Dense::read(&mut r, if stage == 0 { 32 } else { 64 })?,
            output: Dense::read(&mut r, if stage == 0 { 32 } else { 128 })?,
        };
        if r.position() != data.len() as u64 {
            return Err("Trailing NNUE data");
        }
        Ok(net)
    }

    pub(super) fn accumulator(&self) -> Accumulator<'_> {
        Accumulator {
            net: self,
            tables: std::array::from_fn(|_| None),
        }
    }
}

struct Entry {
    active: [u64; WORDS],
    sum: [i32; FT],
}

pub(super) struct Accumulator<'a> {
    net: &'a Model,
    // Finny tables keyed by color and exact normalized crown, not its coarse bucket.
    tables: [Option<Box<Entry>>; 64],
}

impl Accumulator<'_> {
    pub(super) fn predict(&mut self, side: Side, us: &[usize], them: &[usize]) -> Result<f32> {
        if us.len() != them.len()
            || us.len() > MAX_ACTIVE
            || us.iter().chain(them).any(|&i| i >= INPUTS)
        {
            return Err("Invalid sparse inputs");
        }
        self.forward::<false>(side, us, them)
    }

    /// Only position-derived views are guaranteed to be exact counterparts.
    pub(super) fn forward<const PAIRED: bool>(
        &mut self,
        side: Side,
        us: &[usize],
        them: &[usize],
    ) -> Result<f32> {
        let extras = if self.net.stage < 3 {
            None
        } else if PAIRED {
            Some(geometry::encode_views([us, them], self.net.stage == 4)?)
        } else {
            Some([
                geometry::encode(us, self.net.stage == 4)?,
                geometry::encode(them, self.net.stage == 4)?,
            ])
        };
        let mut input = [0; FT * 2];
        for ((color, indices), view) in [(side, us), (!side, them)]
            .into_iter()
            .zip(input.chunks_exact_mut(FT))
        {
            let conditioned = self.net.stage >= 2;
            let c = if conditioned {
                indices
                    .iter()
                    .find(|&&i| (1344..1408).contains(&i))
                    .ok_or("Missing crown")?
                    - 1344
            } else {
                0
            };
            let flip = if c % 8 >= 4 { 7 } else { 0 };
            let c = c ^ flip;
            let slot = color as usize * 32 + c / 8 * 4 + c % 8;
            let entry = self.tables[slot].get_or_insert_with(|| {
                Box::new(Entry {
                    active: [0; WORDS],
                    sum: self.net.bias,
                })
            });
            let mut next = [0u64; WORDS];
            for &i in indices {
                let i = if i < 1280 || (1344..1472).contains(&i) {
                    i ^ flip
                } else {
                    i
                };
                next[i / 64] |= 1 << (i % 64);
            }
            let sum = &mut entry.sum;
            let active = &mut entry.active;
            for (i, &bits) in next.iter().enumerate() {
                let mut diff = bits ^ active[i];
                while diff != 0 {
                    let j = diff.trailing_zeros() as usize;
                    let sign = if bits & (1 << j) != 0 { 1 } else { -1 };
                    let idx = i * 64 + j;
                    let width = self.net.width;
                    let row = |k: usize| &self.net.rows[k * width..(k + 1) * width];
                    let dst = &mut sum[..width];
                    let base = row(idx);
                    if conditioned && idx < 1280 {
                        // Combine all three board embeddings before writing the accumulator.
                        let bucket_row = row(INPUTS + bucket(c) * 1344 + idx);
                        let offset = row(relative(c, idx));
                        for k in 0..width {
                            let delta = i32::from(base[k])
                                + i32::from(bucket_row[k])
                                + i32::from(offset[k]);
                            dst[k] += sign * delta;
                        }
                    } else {
                        for (v, &w) in dst.iter_mut().zip(base) {
                            *v += sign * i32::from(w);
                        }
                        if conditioned && idx < 1344 {
                            for (v, &w) in dst.iter_mut().zip(row(INPUTS + bucket(c) * 1344 + idx))
                            {
                                *v += sign * i32::from(w);
                            }
                        }
                    }
                    diff &= diff - 1;
                }
            }
            *active = next;
            if let Some(extras) = &extras {
                let extra = &extras[usize::from(side != color)];
                let local = &mut sum[self.net.width..];
                local[..64].fill(0);
                if self.net.stage == 4 {
                    let mut threats = [0i32; 64];
                    for &index in &extra[20..] {
                        let Some(row) = self.net.threats.get(index as usize) else {
                            break;
                        };
                        for (v, &w) in threats.iter_mut().zip(row) {
                            *v += i32::from(w);
                        }
                    }
                    local[64..].copy_from_slice(&threats);
                }
                for (dst, group) in local.chunks_exact_mut(32).zip(extra[..20].chunks_exact(10)) {
                    for &i in group {
                        if let Some(row) = self.net.royal.get(i as usize) {
                            for (v, &w) in dst.iter_mut().zip(row) {
                                *v += i32::from(w);
                            }
                        }
                    }
                }
            }
            for (out, &v) in view.iter_mut().zip(sum.iter()) {
                *out = ((v.clamp(0, Q) * 255 + Q / 2) / Q) as u8;
            }
        }
        if self.net.stage != 0 {
            let mut paired = [0; FT];
            for (src, dst) in input.chunks_exact(FT).zip(paired.chunks_exact_mut(FT / 2)) {
                let width = self.net.width;
                pair(&src[..width], &mut dst[..width / 2]);
                if self.net.stage == 4 {
                    pair(&src[448..], &mut dst[224..]);
                }
                for (a, b) in src[width..(width + 64).min(FT)]
                    .chunks_exact(32)
                    .zip(dst[width / 2..].chunks_exact_mut(16))
                {
                    pair(a, b);
                }
            }
            let z = self.net.first.apply(&paired);
            let a = nonlinear(z);
            let b = nonlinear(self.net.second.apply(&a));
            let mut joined = [0; 128];
            joined[..64].copy_from_slice(&a);
            joined[64..].copy_from_slice(&b);
            let raw = self.net.output.apply(&joined)[0] + z[30] - z[31];
            return Ok(raw as f32 / DENSE as f32 * self.net.scale);
        }
        let a = self.net.first.apply(&input).map(activate);
        let b = self.net.second.apply(&a).map(activate);
        Ok(self.net.output.apply(&b)[0] as f32 / DENSE as f32 * self.net.scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        movegen::{GenType, MoveList},
        nnue::features,
        position::Position,
    };
    use rand::{Rng, SeedableRng};
    use rand_xoshiro::Xoshiro256StarStar;

    #[test]
    fn fixed_point_boundaries_and_invalid_headers() {
        let dense = Dense {
            weights: vec![[i8::MIN, i8::MAX]; 2],
            bias: [0; 2],
        };
        assert_eq!(dense.apply(&[255, 255]), [-65280, 64770]);
        assert_eq!(product(255, 255), 255);
        assert_eq!(product(127, 1), 0);
        assert_eq!(product(128, 1), 1);
        assert_eq!(
            [-1, 127, 128, DENSE, i32::MAX].map(activate),
            [0, 0, 1, 255, 255]
        );
        for stage in 0u32..=5 {
            let mut header = stage.to_le_bytes().to_vec();
            header.extend_from_slice(&2804f32.to_le_bytes());
            assert!(Model::load(&header).is_err());
        }
    }

    #[test]
    fn finny_refresh_undo_turn_change_and_mirror() {
        let mut rng = Xoshiro256StarStar::seed_from_u64(99);
        let mut model = Model {
            stage: 4,
            scale: 2804.,
            width: 384,
            rows: vec![0; 384 * CROWN_ROWS],
            royal: vec![[42; 32]; geometry::ROYAL_ROWS],
            threats: vec![[16; 64]; geometry::THREAT_ROWS],
            bias: [1600; FT],
            first: Dense {
                weights: (0..512)
                    .map(|_| std::array::from_fn(|_| rng.gen_range(-20..20)))
                    .collect(),
                bias: [0; 32],
            },
            second: Dense {
                weights: vec![[1; 32]; 64],
                bias: [0; 32],
            },
            output: Dense {
                weights: vec![[1; 1]; 128],
                bias: [0; 1],
            },
        };
        for row in model.rows.chunks_exact_mut(384) {
            for v in row.iter_mut().step_by(8) {
                *v = rng.gen_range(-200..200);
            }
        }
        let mut p: Position = crate::position::INITIAL.parse().unwrap();
        let mut history = Vec::new();
        let mut acc = model.accumulator();
        let mut check = |p: &Position| {
            let (mut a, mut b) = (vec![], vec![]);
            features(p, |x, y| {
                a.push(x);
                b.push(y);
            });
            // Compare both normalized perspectives, including repeated threats.
            let shared = geometry::encode_views([&a, &b], true).unwrap();
            for (mut actual, indices) in shared.into_iter().zip([&a, &b]) {
                let mut expected = geometry::encode(indices, true).unwrap();
                actual[20..].sort_unstable();
                expected[20..].sort_unstable();
                assert_eq!(actual, expected);
            }
            let score = acc.forward::<true>(p.side, &a, &b).unwrap();
            assert_eq!(score, model.accumulator().predict(p.side, &a, &b).unwrap());
            for i in a.iter_mut().chain(&mut b) {
                if *i < 1280 || (1344..1472).contains(i) {
                    *i ^= 7;
                }
            }
            assert_eq!(score, model.accumulator().predict(p.side, &a, &b).unwrap());
        };
        check(&p);
        for ply in 0..100 {
            let mut list = MoveList::new();
            list.generate(&p, GenType::Legal);
            if list.size == 0 {
                break;
            }
            let mv = list.at(rng.gen_range(0..list.size)).mv;
            history.push(mv);
            p.do_move(mv, None);
            if ply % 3 != 0 {
                check(&p);
            }
        }
        for mv in history.into_iter().rev() {
            p.undo_move(mv);
            check(&p);
        }
    }
}
