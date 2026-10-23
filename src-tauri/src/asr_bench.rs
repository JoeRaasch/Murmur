//! Dev-only comparison of speech engines on a real meeting recording.
//!
//! Cuts the computer-audio side of a saved meeting at its transcript lines,
//! runs NVIDIA Parakeet (sherpa-onnx) on each piece, and writes Whisper's
//! stored text next to Parakeet's, with timings. Run:
//!
//! ```text
//! MURMUR_WAV=…\them.wav MURMUR_DB=copy.sqlite MURMUR_MEETING=<id>
//! MURMUR_PARAKEET=…\sherpa-onnx-nemo-parakeet-tdt-0.6b-v2-int8
//! MURMUR_OUT=compare.txt cargo test --lib parakeet_vs_whisper -- --ignored --nocapture
//! ```
//! Needs Murmur's own onnxruntime.dll next to the test exe (see docs/ARCHITECTURE.md).

use std::io::Write;
use std::path::Path;
use std::time::Instant;

use sherpa_onnx::{OfflineModelConfig, OfflineRecognizer, OfflineRecognizerConfig, OfflineTransducerModelConfig};

fn env(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

#[test]
#[ignore]
fn parakeet_vs_whisper() {
    let dir = env("MURMUR_PARAKEET");
    let file = |name: &str| Some(Path::new(&dir).join(name).to_string_lossy().into_owned());
    let config = OfflineRecognizerConfig {
        model_config: OfflineModelConfig {
            transducer: OfflineTransducerModelConfig {
                encoder: file("encoder.int8.onnx"),
                decoder: file("decoder.int8.onnx"),
                joiner: file("joiner.int8.onnx"),
            },
            tokens: file("tokens.txt"),
            num_threads: 4,
            model_type: Some("nemo_transducer".into()),
            provider: Some("cpu".into()),
            ..Default::default()
        },
        ..Default::default()
    };
    let started = Instant::now();
    let recognizer = OfflineRecognizer::create(&config).expect("parakeet model");
    let load = started.elapsed();

    let samples: Vec<f32> = hound::WavReader::open(env("MURMUR_WAV"))
        .unwrap()
        .into_samples::<i16>()
        .filter_map(|s| s.ok())
        .map(|s| s as f32 / 32768.0)
        .collect();
    let db = rusqlite::Connection::open(env("MURMUR_DB")).unwrap();
    let meeting: i64 = env("MURMUR_MEETING").parse().unwrap();
    let mut stmt = db
        .prepare("SELECT start_ms, end_ms, text FROM meeting_lines WHERE meeting_id = ?1 AND source = 'them' ORDER BY start_ms")
        .unwrap();
    let lines: Vec<(i64, i64, String)> =
        stmt.query_map([meeting], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect();

    let mut out = std::fs::File::create(env("MURMUR_OUT")).unwrap();
    let (mut audio_s, mut busy_s, mut same, mut words_w, mut words_p) = (0.0f64, 0.0f64, 0usize, 0usize, 0usize);
    for (start, end, whisper) in &lines {
        let (a, b) = ((*start as usize) * 16, ((*end as usize) * 16).min(samples.len()));
        if b <= a {
            continue;
        }
        let stream = recognizer.create_stream();
        stream.accept_waveform(16_000, &samples[a..b]);
        let t = Instant::now();
        recognizer.decode(&stream);
        busy_s += t.elapsed().as_secs_f64();
        audio_s += (b - a) as f64 / 16_000.0;
        let parakeet = stream.get_result().map(|r| r.text.trim().to_string()).unwrap_or_default();
        let norm = |s: &str| s.to_lowercase().chars().filter(|c| c.is_alphanumeric() || c.is_whitespace()).collect::<String>();
        let (nw, np) = (norm(whisper), norm(&parakeet));
        if nw.split_whitespace().eq(np.split_whitespace()) {
            same += 1;
        }
        words_w += nw.split_whitespace().count();
        words_p += np.split_whitespace().count();
        writeln!(out, "[{:>5.1}s] W: {whisper}\n         P: {parakeet}\n", *start as f64 / 1000.0).unwrap();
    }
    let summary = format!(
        "{} lines, {:.0} s of audio. Parakeet load {:.1} s, decode {:.1} s (RTF {:.3}). Identical lines: {}. Words: Whisper {}, Parakeet {}.",
        lines.len(),
        audio_s,
        load.as_secs_f64(),
        busy_s,
        busy_s / audio_s.max(1.0),
        same,
        words_w,
        words_p
    );
    writeln!(out, "{summary}").unwrap();
    println!("{summary}");
}
