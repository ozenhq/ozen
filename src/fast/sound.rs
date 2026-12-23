//! What happens to the samples before the network: level, cuts and the log-mel picture.
use super::SR;
use candle_core::{Device, Result, Tensor};
use std::f64::consts::PI;

const FRAME: usize = 320;
const HOP: usize = 160;
const FFT: usize = 512;
const BINS: usize = FFT / 2 + 1;
const MELS: usize = 128;
const PAD_TO: usize = 128; // the encoder was trained on sound padded to a multiple of this

/// The log-mel front end of `EmbeddingGemma` 2 (transformers' `Gemma4AudioFeatureExtractor`).
pub(super) struct Mel {
    dft: Tensor,     // [FRAME, 2 * BINS]: windowed cos, then sin
    filters: Tensor, // [BINS, MELS]
}

/// Triangles in Hz between points evenly spaced on the HTK mel scale, not normalized. [BINS, MELS]
fn filters() -> Vec<f32> {
    let top = 2595.0 * (1.0 + SR as f64 / 2.0 / 700.0).log10();
    let hz: Vec<f64> = (0..MELS + 2)
        .map(|i| 700.0 * (10f64.powf(top * i as f64 / (MELS + 1) as f64 / 2595.0) - 1.0))
        .collect();
    let mut w = vec![0f32; BINS * MELS];
    for b in 0..BINS {
        let f = SR as f64 / 2.0 * b as f64 / (BINS - 1) as f64;
        for m in 0..MELS {
            let up = (f - hz[m]) / (hz[m + 1] - hz[m]);
            let down = (hz[m + 2] - f) / (hz[m + 2] - hz[m + 1]);
            w[b * MELS + m] = up.min(down).max(0.0) as f32;
        }
    }
    w
}

impl Mel {
    pub(super) fn new() -> Result<Self> {
        let mut dft = vec![0f32; FRAME * 2 * BINS];
        for t in 0..FRAME {
            let window = 0.5 - 0.5 * (2.0 * PI * t as f64 / FRAME as f64).cos();
            for k in 0..BINS {
                let a = 2.0 * PI * ((t * k) % FFT) as f64 / FFT as f64;
                dft[t * 2 * BINS + k] = (window * a.cos()) as f32;
                dft[t * 2 * BINS + BINS + k] = (window * a.sin()) as f32;
            }
        }
        Ok(Mel {
            dft: Tensor::from_vec(dft, (FRAME, 2 * BINS), &Device::Cpu)?,
            filters: Tensor::from_vec(filters(), (BINS, MELS), &Device::Cpu)?,
        })
    }

    /// The picture [frames, MELS], and which frames hold only real sound (the others are zero).
    pub(super) fn compute(&self, clip: &[f32]) -> Result<(Tensor, Vec<bool>)> {
        let mut x = vec![0f32; FRAME / 2]; // the first frame is centered on the first sample
        x.extend_from_slice(clip);
        let real = x.len();
        x.resize(FRAME / 2 + clip.len().next_multiple_of(PAD_TO), 0.0);
        let n = (x.len() - FRAME - 1) / HOP + 1;
        let heard: Vec<bool> = (0..n).map(|i| i * HOP + FRAME < real).collect();
        let frames: Vec<f32> = (0..n)
            .flat_map(|i| x[i * HOP..i * HOP + FRAME].iter().copied())
            .collect();
        let s = Tensor::from_vec(frames, (n, FRAME), &Device::Cpu)?.matmul(&self.dft)?;
        let size = (s.narrow(1, 0, BINS)?.sqr()? + s.narrow(1, BINS, BINS)?.sqr()?)?.sqrt()?;
        let mel = (size.matmul(&self.filters)? + 1e-3)?.log()?;
        let on: Vec<f32> = heard.iter().map(|&h| f32::from(h)).collect();
        let mel = mel.broadcast_mul(&Tensor::from_vec(on, (n, 1), &Device::Cpu)?)?;
        Ok((mel, heard))
    }
}

/// Quiet sound raised to the level the model was trained on, 10x at most.
pub(super) fn level(clip: &[f32]) -> Vec<f32> {
    let mut loud: Vec<f32> = clip
        .as_chunks::<512>()
        .0
        .iter()
        .map(|c| (c.iter().map(|s| s * s).sum::<f32>() / 512.0).sqrt())
        .collect();
    if loud.len() < 4 {
        return clip.to_vec();
    }
    loud.sort_by(f32::total_cmp);
    let n = loud.len();
    let median = f32::midpoint(loud[(n - 1) / 2], loud[n / 2]);
    let top: Vec<f32> = loud.into_iter().filter(|&l| l >= median).collect();
    let mean = (top.iter().map(|l| l * l).sum::<f32>() / top.len() as f32).sqrt();
    if mean <= 1e-4 || mean >= 0.06 {
        return clip.to_vec();
    }
    let gain = (0.1 / mean).min(10.0);
    clip.iter().map(|s| (s * gain).clamp(-1.0, 1.0)).collect()
}

/// Sound longer than `max` samples cut at the quietest moment of each window's second half.
pub(super) fn cut_at_pauses(mut clip: &[f32], max: usize) -> Vec<&[f32]> {
    let frame = SR / 10;
    let mut out = vec![];
    while clip.len() > max {
        let quietest = clip[max / 2..max]
            .chunks_exact(frame)
            .map(|c| c.iter().map(|s| s * s).sum::<f32>())
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map_or(0, |(i, _)| i);
        let (head, tail) = clip.split_at(max / 2 + quietest * frame + frame / 2);
        out.push(head);
        clip = tail;
    }
    out.push(clip);
    out
}
