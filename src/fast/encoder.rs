//! `EmbeddingGemma` 2's sound encoder: two convolutions down to one frame per 40 ms, then conformer layers whose
//! attention sees the frame itself and the 11 before it (transformers' `Gemma4AudioModel`).
use super::net::Net;
use candle_core::{DType, Device, Result, Tensor};

const HEADS: usize = 8;
const HEAD: usize = 128;
const WIDTH: usize = HEADS * HEAD;
const BLOCK: usize = 12; // frames are attended in blocks of 12, each seeing itself and the block before
const CONTEXT: usize = 2 * BLOCK;
const DISTANCES: usize = BLOCK + 1;
const CAP: f64 = 50.0;

pub(super) struct Encoder {
    net: Net,
    layers: Vec<Layer>,
}

/// What attention needs that does not depend on the sound.
struct Layer {
    query_scale: Tensor, // [HEAD]
    distance: Tensor,    // [HEADS, HEAD, DISTANCES]: a key for each distance back, farthest first
}

/// Which frames each block attends, and which of them are real.
struct Blocks {
    n: usize,
    context: Tensor,  // [n * CONTEXT] frame numbers, the number of frames for none
    distance: Tensor, // [BLOCK * CONTEXT] places in a block's distance scores, the last one for none
    hide: Tensor,     // [1, n, BLOCK, CONTEXT]: 0, or -1e9 where a frame must not look
}

/// For frame `i` of a block and context place `j`: where in the distance table its key is.
pub(super) fn distance_index(i: usize, j: usize) -> Option<usize> {
    (j >= i && j - i < DISTANCES).then(|| j - i)
}

/// The frame at context place `j` of block `b`.
pub(super) fn context_frame(b: usize, j: usize, frames: usize) -> Option<usize> {
    (b * BLOCK + j).checked_sub(BLOCK).filter(|&p| p < frames)
}

impl Blocks {
    fn new(frames: usize, heard: &[bool], dev: &Device) -> Result<Self> {
        let n = frames.div_ceil(BLOCK);
        let (mut context, mut hide, mut distance) = (vec![], vec![], vec![]);
        for b in 0..n {
            for j in 0..CONTEXT {
                context.push(context_frame(b, j, frames).unwrap_or(frames) as u32);
            }
            for i in 0..BLOCK {
                for j in 0..CONTEXT {
                    let near = distance_index(i, j).is_some_and(|c| c > 0); // the farthest is out of reach
                    let real = context_frame(b, j, frames).is_some_and(|p| heard[p]);
                    hide.push(if near && real { 0f32 } else { -1e9 });
                }
            }
        }
        for i in 0..BLOCK {
            for j in 0..CONTEXT {
                let at = distance_index(i, j).map_or(BLOCK * DISTANCES, |c| i * DISTANCES + c);
                distance.push(at as u32);
            }
        }
        Ok(Blocks {
            n,
            context: Tensor::new(context, dev)?,
            distance: Tensor::new(distance, dev)?,
            hide: Tensor::from_vec(hide, (1, n, BLOCK, CONTEXT), dev)?,
        })
    }
}

/// Sinusoids for the distances 12, 11 .. 0: [DISTANCES, WIDTH], sines then cosines.
fn waves() -> Vec<f32> {
    let half = WIDTH / 2;
    let step = 10000f64.ln() / (half - 1) as f64;
    let mut out = vec![];
    for d in (0..DISTANCES).rev() {
        let angle = |c: usize| d as f64 * (-step * c as f64).exp();
        out.extend((0..half).map(|c| angle(c).sin() as f32));
        out.extend((0..half).map(|c| angle(c).cos() as f32));
    }
    out
}

impl Encoder {
    pub(super) fn new(net: Net) -> Result<Self> {
        let like = net.get("output_proj.bias")?;
        let waves =
            Tensor::from_vec(waves(), (DISTANCES, WIDTH), like.device())?.to_dtype(like.dtype())?;
        let mut layers = vec![];
        while net.has(&format!("layers.{}.norm_out.weight", layers.len())) {
            let p = format!("layers.{}.self_attn", layers.len());
            let learned = net
                .get(&format!("{p}.per_dim_scale"))?
                .to_dtype(DType::F32)?;
            let softplus = (learned.exp()? + 1.0)?.log()?;
            layers.push(Layer {
                query_scale: (softplus * ((HEAD as f64).powf(-0.5) / 2f64.ln()))?,
                distance: net
                    .linear(&waves, &format!("{p}.relative_k_proj"))?
                    .to_dtype(DType::F32)?
                    .reshape((DISTANCES, HEADS, HEAD))?
                    .permute((1, 2, 0))?
                    .contiguous()?,
            });
        }
        Ok(Encoder { net, layers })
    }

    /// Mel picture [frames, mels] -> [frames / 4, 1536].
    pub(super) fn forward(&self, mel: &Tensor, heard: &[bool]) -> Result<Tensor> {
        let (mut x, heard) = self.shrink(mel, heard)?;
        let blocks = Blocks::new(x.dim(0)?, &heard, x.device())?;
        for (i, layer) in self.layers.iter().enumerate() {
            x = self.layer(&x, layer, &blocks, &format!("layers.{i}"))?;
        }
        self.net.linear(&x, "output_proj")
    }

    /// Two 3x3 convolutions, each halving time and pitch.
    pub(super) fn shrink(&self, mel: &Tensor, heard: &[bool]) -> Result<(Tensor, Vec<bool>)> {
        let mut heard = heard.to_vec();
        let mut x = mel.unsqueeze(0)?.unsqueeze(3)?; // [1, time, pitch, channels]
        for i in 0..2 {
            let p = format!("subsample_conv_projection.layer{i}");
            let w = self.net.get(&format!("{p}.conv.weight"))?;
            let on: Vec<f32> = heard.iter().map(|&h| f32::from(h)).collect();
            let on = Tensor::from_vec(on, (1, heard.len(), 1, 1), x.device())?;
            let y = x
                .to_dtype(w.dtype())?
                .broadcast_mul(&on.to_dtype(w.dtype())?)?
                .permute((0, 3, 1, 2))?
                .contiguous()?
                .conv2d(w, 1, 2, 1, 1)?
                .permute((0, 2, 3, 1))?
                .contiguous()?;
            x = self
                .net
                .layer_norm(&y, &format!("{p}.norm"), 1e-6)?
                .relu()?;
            heard = heard.into_iter().step_by(2).collect();
        }
        let x = x.reshape((heard.len(), ()))?;
        let x = self
            .net
            .linear(&x, "subsample_conv_projection.input_proj_linear")?;
        Ok((x, heard))
    }

    fn layer(&self, x: &Tensor, l: &Layer, b: &Blocks, p: &str) -> Result<Tensor> {
        let n = &self.net;
        let x = self.feed_forward(x, &format!("{p}.feed_forward1"))?;
        let h = n.rms_norm(&x, &format!("{p}.norm_pre_attn"))?;
        let h = self.attend(&h, l, b, &format!("{p}.self_attn"))?;
        let x = (x + n.rms_norm(&h, &format!("{p}.norm_post_attn"))?)?;
        let h = n.rms_norm(&x, &format!("{p}.lconv1d.pre_layer_norm"))?;
        let h = n.clipped(&h, &format!("{p}.lconv1d.linear_start"))?;
        let gate = candle_nn::ops::sigmoid(&h.narrow(1, WIDTH, WIDTH)?.contiguous()?)?;
        let h = (h.narrow(1, 0, WIDTH)? * gate)?;
        let h = n.causal_conv(&h, &format!("{p}.lconv1d.depthwise_conv1d"))?;
        let h = n.rms_norm(&h, &format!("{p}.lconv1d.conv_norm"))?.silu()?;
        let x = (x + n.clipped(&h, &format!("{p}.lconv1d.linear_end"))?)?;
        let x = self.feed_forward(&x, &format!("{p}.feed_forward2"))?;
        n.rms_norm(&x, &format!("{p}.norm_out"))
    }

    fn feed_forward(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        let n = &self.net;
        let h = n.rms_norm(x, &format!("{p}.pre_layer_norm"))?;
        let h = n.clipped(&h, &format!("{p}.ffw_layer_1"))?.silu()?;
        let h = n.clipped(&h, &format!("{p}.ffw_layer_2"))?;
        x + (n.rms_norm(&h, &format!("{p}.post_layer_norm"))? * 0.5)?
    }

    fn attend(&self, x: &Tensor, l: &Layer, b: &Blocks, p: &str) -> Result<Tensor> {
        let t = x.dim(0)?;
        // [HEADS, time, HEAD] in f32: the scores need the precision
        let split = |name: &str| {
            self.net
                .clipped(x, &format!("{p}.{name}"))?
                .to_dtype(DType::F32)?
                .reshape((t, HEADS, HEAD))?
                .transpose(0, 1)?
                .contiguous()
        };
        let nothing = Tensor::zeros((HEADS, 1, HEAD), DType::F32, x.device())?;
        let around = |k: &Tensor| {
            Tensor::cat(&[k, &nothing], 1)?
                .index_select(&b.context, 1)?
                .reshape((HEADS, b.n, CONTEXT, HEAD))
        };
        let q = split("q_proj")?
            .broadcast_mul(&l.query_scale)?
            .pad_with_zeros(1, 0, b.n * BLOCK - t)?
            .contiguous()?;
        let key_scale = (1.0 + 1f64.exp()).ln() / 2f64.ln();
        let k = around(&(split("k_proj")? * key_scale)?)?;
        let v = around(&split("v_proj")?)?;

        let by_distance = q
            .matmul(&l.distance)?
            .reshape((HEADS, b.n, BLOCK * DISTANCES))?
            .pad_with_zeros(2, 0, 1)?
            .contiguous()?
            .index_select(&b.distance, 2)?
            .reshape((HEADS, b.n, BLOCK, CONTEXT))?;
        let by_content = q
            .reshape((HEADS, b.n, BLOCK, HEAD))?
            .matmul(&k.transpose(2, 3)?.contiguous()?)?;
        let scores = (((by_content + by_distance)? / CAP)?.tanh()? * CAP)?;
        let share = candle_nn::ops::softmax_last_dim(&scores.broadcast_add(&b.hide)?)?;
        let y = share
            .matmul(&v)?
            .reshape((HEADS, b.n * BLOCK, HEAD))?
            .narrow(1, 0, t)?
            .transpose(0, 1)?
            .reshape((t, WIDTH))?;
        self.net
            .clipped(&y.to_dtype(x.dtype())?, &format!("{p}.post"))
    }
}
