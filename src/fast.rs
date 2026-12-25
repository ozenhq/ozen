//! The fast speech-to-text model: Hebrew and English in one pass over the sound, without punctuation or capitals.
//! A port of <https://huggingface.co/MaorB/embeddinggemma-2-asr-hebrew-english-streaming> (Apache-2.0):
//! `EmbeddingGemma` 2's sound encoder (encoder.rs), a small reader (reader.rs) and a transducer that picks the words
//! (search.rs). The text part (reader and transducer) can come from your own file, tuned on your voice.
use candle_core::{DType, Device, Result, Tensor};
use std::path::Path;

mod encoder;
mod net;
mod reader;
mod search;
mod sound;

use encoder::Encoder;
use net::Net;
use reader::Reader;
use search::Search;
use sound::Mel;

const DIR: &str = "models/fast";
const TEXT_REPO: &str = "MaorB/embeddinggemma-2-asr-hebrew-english-streaming";
const SOUND_REPO: &str = "google/embeddinggemma-2";
const SR: usize = 16000;
const MAX: usize = 23 * SR; // with the silence, the reader hears 25 s at most
/// Silence put around a clip. The transcriber hands over speech cut tight, and without it the model loses the first
/// and last words: 25% of words wrong against 22% on 28 test clips (21% uncut).
const BEFORE: usize = SR / 2;
const AFTER: usize = SR;

pub struct Fast {
    mel: Mel,
    encoder: Encoder,
    mean: Tensor,
    comps: Tensor,
    reader: Reader,
    search: Search,
    dev: Device,
}

impl Fast {
    /// `mine`: a safetensors file with your own text part, else the published one.
    pub fn load(mine: Option<&Path>) -> std::result::Result<Self, String> {
        let dir = crate::weights::model_dir;
        let text = dir(DIR, TEXT_REPO, &["model.safetensors", "tokenizer.model"])?;
        let sound = dir(DIR, SOUND_REPO, &["model.safetensors"])?.join("model.safetensors");
        let pieces = std::fs::read(text.join("tokenizer.model")).map_err(|e| e.to_string())?;
        Self::build(&text.join("model.safetensors"), &sound, mine, &pieces)
            .map_err(|e| e.to_string())
    }

    fn build(text: &Path, sound: &Path, mine: Option<&Path>, pieces: &[u8]) -> Result<Self> {
        let dev = Device::new_metal(0).unwrap_or(Device::Cpu);
        let dtype = if dev.is_metal() {
            DType::F16
        } else {
            DType::F32
        };
        // The published text model retunes the encoder's top layers, so its tensors win over Google's.
        let mut tower = Net::read(sound, "audio_tower.")?;
        tower.extend(Net::read(text, "tower.")?);
        let words = match mine {
            Some(f) => Net::read(f, "")?,
            None => Net::read(text, "asr.")?,
        };
        let pca = Net::read(text, "pca.")?;
        let whole = |k: &str| {
            pca.get(k)
                .ok_or_else(|| candle_core::Error::Msg(format!("missing weight pca.{k}")))?
                .to_dtype(DType::F32)?
                .to_device(&dev)
        };
        Ok(Fast {
            mel: Mel::new()?,
            encoder: Encoder::new(Net::new(tower, &dev, dtype)?)?,
            mean: whole("mean")?,
            comps: whole("comps")?.contiguous()?,
            search: Search::new(&words, pieces)?,
            reader: Reader::new(Net::new(words, &dev, dtype)?),
            dev,
        })
    }

    /// The text of a 16 kHz clip of any length.
    pub fn decode(&self, clip: &[f32]) -> Result<String> {
        let mut out = vec![];
        for piece in sound::cut_at_pauses(clip, MAX) {
            if piece.len() >= SR / 10 {
                let mut sound = vec![0.0; BEFORE];
                sound.extend(sound::level(piece));
                sound.resize(sound.len() + AFTER, 0.0);
                out.push(self.piece(&sound)?);
            }
        }
        out.retain(|t| !t.is_empty());
        Ok(out.join(" "))
    }

    fn piece(&self, sound: &[f32]) -> Result<String> {
        let (mel, heard) = self.mel.compute(sound)?;
        let x = self.encoder.forward(&mel.to_device(&self.dev)?, &heard)?;
        let frames = self.reader.forward(&self.project(&x)?)?;
        Ok(self
            .search
            .text(&frames.to_dtype(DType::F32)?.to_vec2::<f32>()?))
    }

    /// Encoder frames cut down to the 384 features the reader was trained on.
    fn project(&self, x: &Tensor) -> Result<Tensor> {
        x.to_dtype(DType::F32)?
            .broadcast_sub(&self.mean)?
            .matmul(&self.comps)
    }
}

#[cfg(test)]
#[path = "fast_tests.rs"]
mod tests;
