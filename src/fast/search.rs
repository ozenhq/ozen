//! The transducer's greedy search, on the CPU: for each frame, the best next piece of a word or nothing.
use super::net::Tensors;
use candle_core::{DType, Error, Result, Tensor};
use std::cell::RefCell;
use std::collections::HashMap;

const PER_FRAME: usize = 3; // pieces one 80 ms frame may add
const GROUP: usize = 4; // features each filter of the word side sees

pub(super) struct Search {
    out: Matrix,
    embed: Vec<Vec<f32>>,
    conv: Vec<f32>, // [width, GROUP, 2]
    conv_bias: Vec<f32>,
    proj: Matrix,
    pieces: Vec<String>,
    after: RefCell<HashMap<[usize; 2], Vec<f32>>>, // phrases repeat
}

struct Matrix {
    rows: Vec<Vec<f32>>,
    bias: Vec<f32>,
}

impl Matrix {
    fn new(w: &Tensors, p: &str) -> Result<Self> {
        Ok(Matrix {
            rows: get(w, &format!("{p}.weight"))?.to_vec2()?,
            bias: get(w, &format!("{p}.bias"))?.to_vec1()?,
        })
    }

    fn times(&self, x: &[f32]) -> Vec<f32> {
        self.rows
            .iter()
            .zip(&self.bias)
            .map(|(r, b)| dot(r, x) + b)
            .collect()
    }
}

/// Eight running sums, which the compiler turns into vector instructions.
fn dot(a: &[f32], b: &[f32]) -> f32 {
    let ((a, a_rest), (b, b_rest)) = (a.as_chunks::<8>(), b.as_chunks::<8>());
    let mut sums = [0f32; 8];
    for (x, y) in a.iter().zip(b) {
        for i in 0..8 {
            sums[i] += x[i] * y[i];
        }
    }
    let rest: f32 = a_rest.iter().zip(b_rest).map(|(x, y)| x * y).sum();
    sums.iter().sum::<f32>() + rest
}

fn get(w: &Tensors, k: &str) -> Result<Tensor> {
    w.get(k)
        .ok_or_else(|| Error::Msg(format!("missing weight {k}")))?
        .to_dtype(DType::F32)
}

impl Search {
    pub(super) fn new(w: &Tensors, tokenizer: &[u8]) -> Result<Self> {
        let pieces = pieces(tokenizer).ok_or_else(|| Error::Msg("bad tokenizer.model".into()))?;
        let embed: Vec<Vec<f32>> = get(w, "pred.emb.weight")?.to_vec2()?;
        if pieces.len() != embed.len() {
            let (have, want) = (pieces.len(), embed.len());
            return Err(Error::Msg(format!(
                "the tokenizer has {have} pieces, the model {want}"
            )));
        }
        Ok(Search {
            out: Matrix::new(w, "out")?,
            embed,
            conv: get(w, "pred.conv.weight")?.flatten_all()?.to_vec1()?,
            conv_bias: get(w, "pred.conv.bias")?.to_vec1()?,
            proj: Matrix::new(w, "pred_proj")?,
            pieces,
            after: RefCell::default(),
        })
    }

    /// What to expect after the last two pieces.
    fn expect(&self, last: [usize; 2]) -> Vec<f32> {
        if let Some(e) = self.after.borrow().get(&last) {
            return e.clone();
        }
        let mut h = self.conv_bias.clone();
        for (o, sum) in h.iter_mut().enumerate() {
            for c in 0..GROUP {
                for (k, &piece) in last.iter().enumerate() {
                    *sum += self.conv[(o * GROUP + c) * 2 + k]
                        * self.embed[piece][o / GROUP * GROUP + c];
                }
            }
            *sum = sum.max(0.0);
        }
        let e = self.proj.times(&h);
        self.after.borrow_mut().insert(last, e.clone());
        e
    }

    pub(super) fn text(&self, frames: &[Vec<f32>]) -> String {
        let (mut last, mut out) = ([0, 0], String::new());
        for frame in frames {
            for _ in 0..PER_FRAME {
                let joined: Vec<f32> = frame
                    .iter()
                    .zip(self.expect(last))
                    .map(|(a, b)| (a + b).tanh())
                    .collect();
                let scores = self.out.times(&joined);
                let best = (0..scores.len())
                    .max_by(|&a, &b| scores[a].total_cmp(&scores[b]))
                    .unwrap_or(0);
                if best == 0 {
                    break;
                }
                out += &self.pieces[best];
                last = [last[1], best];
            }
        }
        out.replace('\u{2581}', " ").trim().to_string()
    }
}

/// The pieces of a `SentencePiece` model file, in order: protobuf field 1 (a piece), whose field 1 is its text.
pub(super) fn pieces(file: &[u8]) -> Option<Vec<String>> {
    fields(file)?
        .into_iter()
        .filter(|(number, _)| *number == 1)
        .map(|(_, piece)| {
            let (_, text) = fields(piece)?.into_iter().find(|(n, _)| *n == 1)?;
            String::from_utf8(text.to_vec()).ok()
        })
        .collect()
}

/// The length-delimited fields of a protobuf message, as (number, bytes). Numbers are skipped.
fn fields(mut m: &[u8]) -> Option<Vec<(u64, &[u8])>> {
    let mut out = vec![];
    while !m.is_empty() {
        let key = varint(&mut m)?;
        let size = match key & 7 {
            0 => {
                varint(&mut m)?;
                continue;
            }
            1 => 8,
            2 => usize::try_from(varint(&mut m)?).ok()?,
            5 => 4,
            _ => return None,
        };
        let value = m.get(..size)?;
        if key & 7 == 2 {
            out.push((key >> 3, value));
        }
        m = &m[size..];
    }
    Some(out)
}

fn varint(m: &mut &[u8]) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let (&b, rest) = m.split_first()?;
        *m = rest;
        v |= u64::from(b & 0x7f) << shift;
        if b < 0x80 {
            return Some(v);
        }
    }
    None
}
