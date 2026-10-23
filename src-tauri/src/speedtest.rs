//! "Test speed": how long dictation takes on this PC, timed on a short
//! English sentence that ships inside Murmur (made once with Windows' own
//! speech synthesis, so it needs no microphone and sounds the same on every
//! PC). The engine is warmed up first, so the figure is what a dictation of
//! that length takes once Murmur is running.

use std::io::Cursor;
use std::sync::Arc;
use std::time::Instant;

use anyhow::{bail, Context, Result};
use parking_lot::Mutex;

use crate::settings::{Settings, SpeedTest};
use crate::whisper::Whisper;

/// "Please send the updated schedule to the team before Friday, and let me
/// know if anything changes." 16 kHz mono, about 7 seconds.
const SAMPLE: &[u8] = include_bytes!("../resources/speed-test.wav");

/// The sample as 16 kHz samples.
fn samples() -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::new(Cursor::new(SAMPLE)).context("reading the speed test sample")?;
    let spec = reader.spec();
    if spec.sample_rate != 16_000 || spec.channels != 1 || spec.bits_per_sample != 16 {
        bail!("the speed test sample isn't 16 kHz mono");
    }
    Ok(reader.samples::<i16>().filter_map(|s| s.ok()).map(|s| s as f32 / 32768.0).collect())
}

#[cfg(test)]
fn sample_seconds() -> f32 {
    samples().map(|s| s.len() as f32 / 16_000.0).unwrap_or(0.0)
}

type ParakeetCache = Mutex<Option<(String, Arc<crate::parakeet::Parakeet>)>>;

/// Times one dictation of the sample with the engine dictation uses now.
/// Whisper must already be running.
pub fn run(whisper: &Whisper, parakeet: &ParakeetCache, s: &Settings) -> Result<SpeedTest> {
    let audio = samples()?;
    if s.dictation_uses_parakeet() && crate::parakeet::available(std::path::Path::new(&s.parakeet_dir)) {
        let model = crate::meeting::load_parakeet(parakeet, &s.parakeet_dir)?;
        // The first run sets up buffers; time the second.
        let _ = model.transcribe(&audio);
        let started = Instant::now();
        let text = model.transcribe(&audio);
        let seconds = started.elapsed().as_secs_f32();
        check(&text)?;
        return Ok(SpeedTest { seconds, engine: "parakeet".into(), model: "Parakeet TDT 0.6B".into(), gpu: false, sample_seconds: audio.len() as f32 / 16_000.0 });
    }
    let Some((_, model, gpu)) = whisper.running_with() else { bail!("The speech engine isn't running yet") };
    let wav = crate::audio::encode_wav(&audio)?;
    let _ = whisper.transcribe(wav.clone(), "en", "")?;
    let started = Instant::now();
    let heard = whisper.transcribe(wav, "en", "")?;
    let seconds = started.elapsed().as_secs_f32();
    check(&heard.text)?;
    let model = std::path::Path::new(&model).file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    Ok(SpeedTest { seconds, engine: "whisper".into(), model, gpu, sample_seconds: audio.len() as f32 / 16_000.0 })
}

/// A run that heard nothing isn't a fair timing (a broken engine is fast).
fn check(text: &str) -> Result<()> {
    let lower = text.to_lowercase();
    if !(lower.contains("schedule") || lower.contains("friday")) {
        bail!("The speech engine didn't recognise the test sentence (it heard \"{}\")", text.trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    /// Times the sample on real engines. Set MURMUR_WHISPER_SERVER and
    /// MURMUR_WHISPER_MODEL (and MURMUR_PARAKEET_DIR, the folder holding the
    /// Parakeet model folder, to time that too), then
    /// `cargo test --lib -- --ignored speed_on_this_pc --nocapture`.
    #[test]
    #[ignore]
    fn speed_on_this_pc() {
        use crate::settings::Settings;
        let server = std::env::var("MURMUR_WHISPER_SERVER").expect("MURMUR_WHISPER_SERVER");
        let model = std::env::var("MURMUR_WHISPER_MODEL").expect("MURMUR_WHISPER_MODEL");
        let whisper = crate::whisper::Whisper::new();
        let cache = parking_lot::Mutex::new(None);
        whisper.start(&server, &model, &|_, _| {}).unwrap();
        let s = Settings { language: "en".into(), ..Settings::default() };
        let r = super::run(&whisper, &cache, &s).unwrap();
        println!("whisper ({}, {}): {:.2} s for {:.1} s of speech", r.model, if r.gpu { "GPU" } else { "processor" }, r.seconds, r.sample_seconds);
        whisper.stop();
        if let Ok(dir) = std::env::var("MURMUR_PARAKEET_DIR") {
            let s = Settings { language: "en".into(), dictation_engine: "parakeet".into(), parakeet_dir: dir, ..Settings::default() };
            let r = super::run(&whisper, &cache, &s).unwrap();
            println!("parakeet (processor): {:.2} s for {:.1} s of speech", r.seconds, r.sample_seconds);
        }
    }

    #[test]
    fn sample_is_a_few_seconds_of_16k_audio() {
        let s = super::sample_seconds();
        assert!((4.0..10.0).contains(&s), "{s}");
    }
}
