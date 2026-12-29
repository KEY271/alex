//! ALXNNUE2. Embeddings use Q12, dense weights Q8 and activations 0..255.
use super::{Side, INPUTS, WORDS};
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
        for (&a, row) in x.iter().zip(&self.weights) {
            if a != 0 {
                for j in 0..N {
                    out[j] += i32::from(a) * i32::from(row[j]);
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
    ((u32::from(a) * u32::from(b) + 127) / 255) as u8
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
    rows: Vec<[i16; FT]>,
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
        if stage > 2 || !(0.0..=1e6).contains(&scale) || scale == 0.0 {
            return Err("Invalid NNUE2 header");
        }
        let count = if stage >= 2 { CROWN_ROWS } else { INPUTS };
        let mut rows = Vec::with_capacity(count + 1);
        for _ in 0..=count {
            let mut row = [0; FT];
            for w in &mut row {
                *w = i16::from_le_bytes(bytes(&mut r)?);
            }
            rows.push(row);
        }
        let bias = rows.pop().unwrap().map(i32::from);
        let net = Self {
            stage,
            scale,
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
        if us.len() != them.len() || us.len() > 40 || us.iter().chain(them).any(|&i| i >= INPUTS) {
            return Err("Invalid sparse inputs");
        }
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
                    let mut add = |row: usize| {
                        for (v, w) in sum.iter_mut().zip(&self.net.rows[row]) {
                            *v += sign * i32::from(*w);
                        }
                    };
                    add(idx);
                    if conditioned && idx < 1344 {
                        add(INPUTS + bucket(c) * 1344 + idx);
                    }
                    if conditioned && idx < 1280 {
                        add(relative(c, idx));
                    }
                    diff &= diff - 1;
                }
            }
            *active = next;
            for (out, &v) in view.iter_mut().zip(sum.iter()) {
                *out = ((v.clamp(0, Q) * 255 + Q / 2) / Q) as u8;
            }
        }
        if self.net.stage != 0 {
            let mut paired = [0; FT];
            for (src, dst) in input.chunks_exact(FT).zip(paired.chunks_exact_mut(FT / 2)) {
                pair(src, dst);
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
