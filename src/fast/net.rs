//! Named weights and the layers built from them. `x` is [time, features].
use candle_core::{DType, Device, Error, Result, Tensor};
use std::collections::HashMap;
use std::path::Path;

pub(super) type Tensors = HashMap<String, Tensor>;

const RANGE: [&str; 4] = [".input_min", ".input_max", ".output_min", ".output_max"];

pub(super) struct Net {
    w: Tensors,
    ranges: HashMap<String, [f32; 4]>, // a clipped linear's RANGE values
}

impl Net {
    /// The tensors of a safetensors file whose names start with `prefix`, without it. On the CPU.
    pub(super) fn read(file: &Path, prefix: &str) -> Result<Tensors> {
        // SAFETY: model files are written once and renamed into place, never changed while mapped.
        let f = unsafe { candle_core::safetensors::MmapedSafetensors::new(file)? };
        f.tensors()
            .into_iter()
            .filter_map(|(k, _)| k.strip_prefix(prefix).map(|s| (s.to_string(), k.clone())))
            .map(|(short, k)| Ok((short, f.load(&k, &Device::Cpu)?)))
            .collect()
    }

    pub(super) fn new(tensors: Tensors, dev: &Device, dtype: DType) -> Result<Self> {
        let (mut w, mut ranges) = (HashMap::new(), HashMap::new());
        for (k, t) in tensors {
            let end = RANGE.iter().position(|e| k.ends_with(e));
            if let Some(i) = end {
                let layer = k[..k.len() - RANGE[i].len()].to_string();
                ranges.entry(layer).or_insert([0.0; 4])[i] =
                    t.to_dtype(DType::F32)?.to_scalar::<f32>()?;
                continue;
            }
            let t = t.to_dtype(dtype)?.to_device(dev)?;
            // Linear weights kept transposed, so x @ W^T is a plain matmul.
            if t.rank() == 2 && k.ends_with(".weight") {
                w.insert(format!("{k}.t"), t.t()?.contiguous()?);
            } else {
                w.insert(k, t);
            }
        }
        Ok(Net { w, ranges })
    }

    pub(super) fn get(&self, k: &str) -> Result<&Tensor> {
        self.w
            .get(k)
            .ok_or_else(|| Error::Msg(format!("missing weight {k}")))
    }

    /// Whether the network has this weight: counts its layers.
    pub(super) fn has(&self, k: &str) -> bool {
        self.w.contains_key(k)
    }

    pub(super) fn linear(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        self.biased(x.matmul(self.get(&format!("{p}.weight.t"))?)?, p)
    }

    fn biased(&self, y: Tensor, p: &str) -> Result<Tensor> {
        match self.w.get(&format!("{p}.bias")) {
            Some(b) => y.broadcast_add(b),
            None => Ok(y),
        }
    }

    /// A linear layer that keeps its input and output inside the range it was trained with.
    pub(super) fn clipped(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        let r = self
            .ranges
            .get(p)
            .ok_or_else(|| Error::Msg(format!("missing range of {p}")))?;
        self.linear(&x.clamp(r[0], r[1])?, &format!("{p}.linear"))?
            .clamp(r[2], r[3])
    }

    pub(super) fn layer_norm(&self, x: &Tensor, p: &str, eps: f32) -> Result<Tensor> {
        let w = self.get(&format!("{p}.weight"))?;
        match self.w.get(&format!("{p}.bias")) {
            Some(b) => candle_nn::ops::layer_norm(x, w, b, eps),
            None => candle_nn::ops::layer_norm(x, w, &w.zeros_like()?, eps),
        }
    }

    pub(super) fn rms_norm(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        candle_nn::ops::rms_norm(x, self.get(&format!("{p}.weight"))?, 1e-6)
    }

    /// One filter per feature, over this frame and the ones before it.
    pub(super) fn causal_conv(&self, x: &Tensor, p: &str) -> Result<Tensor> {
        let w = self.get(&format!("{p}.weight"))?; // [features, 1, taps]
        let taps = w.dim(2)?;
        let (t, d) = x.dims2()?;
        let past = Tensor::zeros((taps - 1, d), x.dtype(), x.device())?;
        let x = Tensor::cat(&[&past, x], 0)?;
        let tap = |j: usize| {
            x.narrow(0, j, t)?
                .broadcast_mul(&w.narrow(2, j, 1)?.flatten_all()?)
        };
        let mut y = tap(0)?;
        for j in 1..taps {
            y = (y + tap(j)?)?;
        }
        self.biased(y, p)
    }
}
