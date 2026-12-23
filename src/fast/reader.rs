//! The reader: 12 transformer blocks over the encoder's frames, then two frames joined into one (80 ms).
use super::net::Net;
use candle_core::{DType, Result, Tensor};

const HEADS: usize = 8;
const GUESS_AFTER: [usize; 2] = [4, 8]; // blocks after which the reader hears its own first guess of the words

pub(super) struct Reader {
    net: Net,
}

impl Reader {
    pub(super) fn new(net: Net) -> Self {
        Reader { net }
    }

    /// Encoder frames [T, 384] -> the transducer's sound side [T / 2, 512].
    pub(super) fn forward(&self, x: &Tensor) -> Result<Tensor> {
        let n = &self.net;
        let dtype = n.get("reader.norm.weight")?.dtype();
        let x = n.layer_norm(&x.to_dtype(dtype)?, "reader.inp.0", 1e-5)?;
        let mut x = n.linear(&x, "reader.inp.1")?;
        let (t, d) = x.dims2()?;
        let turn = turns(t, d / HEADS, &x)?;
        let mut i = 0;
        while n.has(&format!("reader.blocks.{i}.n1.weight")) {
            x = self.block(&x, &turn, &format!("reader.blocks.{i}"))?;
            i += 1;
            if GUESS_AFTER.contains(&i) {
                let guess = n.linear(&n.layer_norm(&x, "reader.norm", 1e-5)?, "reader.head")?;
                let guess = candle_nn::ops::softmax_last_dim(&guess.to_dtype(DType::F32)?)?;
                x = (x + n.linear(&guess.to_dtype(dtype)?, "reader.cond")?)?;
            }
        }
        let pairs = n
            .layer_norm(&x, "reader.norm", 1e-5)?
            .pad_with_zeros(0, 0, t % 2)?
            .contiguous()?
            .reshape((t.div_ceil(2), 2 * d))?;
        n.linear(&n.linear(&pairs, "down")?, "enc_proj")
    }

    fn block(&self, x: &Tensor, turn: &(Tensor, Tensor), p: &str) -> Result<Tensor> {
        let n = &self.net;
        let (t, d) = x.dims2()?;
        let head = d / HEADS;
        let h = n.layer_norm(x, &format!("{p}.n1"), 1e-5)?;
        let qkv = n
            .linear(&h, &format!("{p}.qkv"))?
            .reshape((t, 3, HEADS, head))?
            .permute((1, 2, 0, 3))?
            .contiguous()?; // [3, HEADS, T, head]
        let part = |i: usize| qkv.narrow(0, i, 1)?.contiguous();
        let (q, k, v) = (rotate(&part(0)?, turn)?, rotate(&part(1)?, turn)?, part(2)?);
        let scale = 1.0 / (head as f64).sqrt();
        let y = if x.device().is_metal() {
            candle_nn::ops::sdpa(&q, &k, &v, None, false, scale as f32, 1.0)?
        } else {
            let scores = (q.matmul(&k.transpose(2, 3)?.contiguous()?)? * scale)?;
            candle_nn::ops::softmax_last_dim(&scores)?.matmul(&v)?
        };
        let y = y.transpose(1, 2)?.reshape((t, d))?;
        let x = (x + n.linear(&y, &format!("{p}.o"))?)?;
        let h = n.layer_norm(&x, &format!("{p}.n3"), 1e-5)?;
        let h = n.causal_conv(&h, &format!("{p}.conv.0"))?.gelu_erf()?;
        let x = (x + self.pointwise(&h, &format!("{p}.conv.2"))?)?;
        let h = n.layer_norm(&x, &format!("{p}.n2"), 1e-5)?;
        let h = n.linear(&h, &format!("{p}.ff.0"))?.gelu_erf()?;
        x + n.linear(&h, &format!("{p}.ff.3"))?
    }

    /// A convolution one frame wide: a linear layer whose weight is [out, in, 1].
    fn pointwise(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        let w = self.net.get(&format!("{p}.weight"))?.squeeze(2)?;
        x.matmul(&w.t()?.contiguous()?)?
            .broadcast_add(self.net.get(&format!("{p}.bias"))?)
    }
}

/// Rotary positions: cos and sin [1, 1, T, head / 2].
fn turns(t: usize, head: usize, like: &Tensor) -> Result<(Tensor, Tensor)> {
    let half = head / 2;
    let of = |f: fn(f32) -> f32| {
        let mut v = vec![];
        for i in 0..t {
            for c in 0..half {
                v.push(f(i as f32 / 10000f32.powf(2.0 * c as f32 / head as f32)));
            }
        }
        Tensor::from_vec(v, (1, 1, t, half), like.device())?.to_dtype(like.dtype())
    };
    Ok((of(f32::cos)?, of(f32::sin)?))
}

/// Turns each (even, odd) pair of features by its frame's angle.
fn rotate(x: &Tensor, (cos, sin): &(Tensor, Tensor)) -> Result<Tensor> {
    let (a, heads, t, head) = x.dims4()?;
    let pairs = x.reshape((a, heads, t, head / 2, 2))?;
    let side = |i: usize| pairs.narrow(4, i, 1)?.squeeze(4)?.contiguous();
    let (even, odd) = (side(0)?, side(1)?);
    let first = (even.broadcast_mul(cos)? - odd.broadcast_mul(sin)?)?;
    let second = (even.broadcast_mul(sin)? + odd.broadcast_mul(cos)?)?;
    Tensor::stack(&[&first, &second], 4)?
        .reshape((a, heads, t, head))?
        .contiguous()
}
