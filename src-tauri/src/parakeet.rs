//! NVIDIA Parakeet (TDT 0.6B v2, English) through sherpa-onnx, as an
//! alternative to whisper for English meetings. On the CPU it transcribes about
//! 20× faster than real time, writes what was said word for word and never
//! invents names or phrases on silence (measured on English meetings). It has no
//! vocabulary prompt and only knows English.

use std::path::Path;

use anyhow::{anyhow, Result};
use sherpa_onnx::{OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

/// Model folder, relative to the speaker/VAD models directory.
pub const MODEL_DIR: &str = "sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8";
const FILES: [&str; 4] = ["encoder.int8.onnx", "decoder.int8.onnx", "joiner.int8.onnx", "tokens.txt"];
const THREADS: i32 = 4;
const SAMPLE_RATE: i32 = 16_000;

pub struct Parakeet {
    recognizer: OfflineRecognizer,
}

/// Whether the model files are in `models_dir`.
pub fn available(models_dir: &Path) -> bool {
    FILES.iter().all(|f| models_dir.join(MODEL_DIR).join(f).is_file())
}

impl Parakeet {
    pub fn load(models_dir: &Path) -> Result<Self> {
        let dir = models_dir.join(MODEL_DIR);
        let file = |name: &str| -> Result<Option<String>> {
            let path = dir.join(name);
            if !path.is_file() {
                return Err(anyhow!("Parakeet model file missing: {}", path.display()));
            }
            crate::components::may_load(&path)?;
            Ok(Some(path.to_string_lossy().into_owned()))
        };
        let config = OfflineRecognizerConfig {
            model_config: OfflineModelConfig {
                transducer: OfflineTransducerModelConfig {
                    encoder: file(FILES[0])?,
                    decoder: file(FILES[1])?,
                    joiner: file(FILES[2])?,
                },
                tokens: file(FILES[3])?,
                num_threads: THREADS,
                model_type: Some("nemo_transducer".into()),
                provider: Some("cpu".into()),
                ..Default::default()
            },
            ..Default::default()
        };
        let recognizer = OfflineRecognizer::create(&config).ok_or_else(|| anyhow!("could not load the Parakeet model"))?;
        Ok(Self { recognizer })
    }

    /// Transcribes 16 kHz mono audio and tidies it (see `tidy`).
    pub fn transcribe(&self, samples_16k: &[f32]) -> String {
        let stream = self.recognizer.create_stream();
        stream.accept_waveform(SAMPLE_RATE, samples_16k);
        self.recognizer.decode(&stream);
        stream.get_result().map(|r| tidy(&r.text)).unwrap_or_default()
    }
}

/// Hesitations Parakeet writes out that a transcript is better without.
const FILLERS: &[&str] = &["um", "uh", "uhm", "umm", "er", "erm", "hmm", "mm", "mhm"];
/// Words people really do say twice in a row ("I know that that's right").
const REAL_DOUBLES: &[&str] = &["that", "had", "is", "very", "really", "so", "no", "yeah", "bye", "go", "ha"];

fn bare(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric() && c != '\'').to_lowercase()
}

/// Removes fillers ("um", "uh") and stutters ("the the", "their entire their
/// entire"), drops the model's `<unk>` marker, and capitalises the start.
/// Returns an empty string when only fillers were said.
pub fn tidy(raw: &str) -> String {
    let words: Vec<&str> = raw.split_whitespace().map(|w| w.trim_start_matches("<unk>")).collect();
    let mut kept: Vec<String> = Vec::with_capacity(words.len());
    for word in words {
        let word = word.replace("<unk>", "");
        let b = bare(&word);
        if b.is_empty() && word.chars().all(|c| !c.is_alphanumeric()) {
            // Lone punctuation: attach it to the previous word.
            if let Some(last) = kept.last_mut() {
                last.push_str(&word);
            }
            continue;
        }
        if FILLERS.contains(&b.as_str()) {
            // Keep sentence punctuation the filler carried ("so, um." → "so.").
            if let (Some(last), Some(end)) = (kept.last_mut(), word.chars().last().filter(|c| matches!(c, '.' | '?' | '!'))) {
                if !last.ends_with(['.', '?', '!']) {
                    last.push(end);
                }
            }
            continue;
        }
        kept.push(word);
        // A word or a short phrase said twice in a row, as in "I I" or "the for the for".
        for n in 1..=3 {
            let len = kept.len();
            if len < 2 * n {
                continue;
            }
            let (a, b) = (&kept[len - 2 * n..len - n], &kept[len - n..]);
            let same = a.iter().zip(b).all(|(x, y)| bare(x) == bare(y));
            if same && !(n == 1 && REAL_DOUBLES.contains(&bare(&b[0]).as_str())) {
                let tail: Vec<String> = kept.drain(len - n..).collect();
                // Keep the punctuation of the copy that was said last.
                if let (Some(last), Some(said)) = (kept.last_mut(), tail.last()) {
                    let end: String = said.chars().rev().take_while(|c| !c.is_alphanumeric()).collect();
                    *last = format!("{}{}", last.trim_end_matches(|c: char| !c.is_alphanumeric()), end.chars().rev().collect::<String>());
                }
                break;
            }
        }
    }
    let mut text = kept.join(" ");
    if let Some(first) = text.chars().next() {
        if first.is_lowercase() {
            text = first.to_uppercase().collect::<String>() + &text[first.len_utf8()..];
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use super::tidy;

    #[test]
    fn removes_fillers_and_stutters() {
        // The kind of output Parakeet gives on meeting audio.
        assert_eq!(tidy("Uh we had a budget but um"), "We had a budget but");
        assert_eq!(tidy("Uh I'm gonna guess."), "I'm gonna guess.");
        assert_eq!(tidy("I I see I I just like I"), "I see I just like I");
        assert_eq!(tidy("just to kind of grab their entire their entire body."), "just to kind of grab their entire body.".replacen('j', "J", 1));
        assert_eq!(tidy("from Spade<unk> Co."), "From Spade Co.");
        assert_eq!(tidy("on because um"), "On because");
        assert_eq!(tidy("Mm."), "");
        assert_eq!(tidy("um, uh."), "");
    }

    #[test]
    fn keeps_real_doubles() {
        assert_eq!(tidy("I know that that is right."), "I know that that is right.");
        assert_eq!(tidy("Yeah yeah, okay."), "Yeah yeah, okay.");
        assert_eq!(tidy("It was very very good."), "It was very very good.");
    }
}
