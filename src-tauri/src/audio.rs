//! Microphone capture. The cpal stream lives on its own thread because it isn't
//! `Send`; the rest of the app talks to it through a command channel.

use std::io::Cursor;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, bail, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use parking_lot::Mutex;

pub const TARGET_RATE: u32 = 16_000;

pub struct Captured {
    pub samples: Vec<f32>,
    pub rate: u32,
}

impl Captured {
    pub fn seconds(&self) -> f32 {
        self.samples.len() as f32 / self.rate as f32
    }
}

enum Cmd {
    Start(Sender<Result<(), String>>),
    Stop(Sender<Captured>),
    Cancel,
}

pub struct Recorder {
    tx: Sender<Cmd>,
    level: Arc<AtomicU32>,
}

impl Recorder {
    pub fn new() -> Self {
        let (tx, rx) = channel::<Cmd>();
        let level = Arc::new(AtomicU32::new(0));
        let thread_level = level.clone();
        std::thread::Builder::new()
            .name("audio".into())
            .spawn(move || {
                let host = cpal::default_host();
                let buffer = Arc::new(Mutex::new(Vec::<f32>::with_capacity(48_000 * 30)));
                let mut stream: Option<cpal::Stream> = None;
                let mut rate = 48_000;
                for cmd in rx {
                    match cmd {
                        Cmd::Start(reply) => {
                            buffer.lock().clear();
                            match open(&host, buffer.clone(), thread_level.clone()) {
                                Ok((s, r)) => {
                                    rate = r;
                                    stream = Some(s);
                                    let _ = reply.send(Ok(()));
                                }
                                Err(e) => {
                                    let _ = reply.send(Err(e.to_string()));
                                }
                            }
                        }
                        Cmd::Stop(reply) => {
                            drop(stream.take());
                            thread_level.store(0, Ordering::Relaxed);
                            let samples = std::mem::take(&mut *buffer.lock());
                            let _ = reply.send(Captured { samples, rate });
                        }
                        Cmd::Cancel => {
                            drop(stream.take());
                            thread_level.store(0, Ordering::Relaxed);
                            buffer.lock().clear();
                        }
                    }
                }
            })
            .expect("spawn audio thread");
        Self { tx, level }
    }

    pub fn start(&self) -> Result<()> {
        let (reply, rx) = channel();
        self.tx.send(Cmd::Start(reply))?;
        rx.recv_timeout(Duration::from_secs(3))
            .map_err(|_| anyhow!("Microphone did not respond"))?
            .map_err(|e| anyhow!(e))
    }

    pub fn stop(&self) -> Result<Captured> {
        let (reply, rx) = channel();
        self.tx.send(Cmd::Stop(reply))?;
        Ok(rx.recv_timeout(Duration::from_secs(3))?)
    }

    pub fn cancel(&self) {
        let _ = self.tx.send(Cmd::Cancel);
    }

    /// Current input level (RMS of the latest buffer), 0.0–1.0.
    pub fn level(&self) -> f32 {
        f32::from_bits(self.level.load(Ordering::Relaxed))
    }
}

/// Downmixes interleaved frames to mono, appends them, and updates the level meter.
fn push<T: Copy>(data: &[T], channels: usize, convert: impl Fn(T) -> f32, buffer: &Mutex<Vec<f32>>, level: &AtomicU32) {
    let mut buf = buffer.lock();
    let start = buf.len();
    buf.extend(
        data.chunks(channels)
            .map(|frame| frame.iter().map(|&s| convert(s)).sum::<f32>() / channels as f32),
    );
    let chunk = &buf[start..];
    if !chunk.is_empty() {
        let rms = (chunk.iter().map(|s| s * s).sum::<f32>() / chunk.len() as f32).sqrt();
        level.store(rms.to_bits(), Ordering::Relaxed);
    }
}

fn open(
    host: &cpal::Host,
    buffer: Arc<Mutex<Vec<f32>>>,
    level: Arc<AtomicU32>,
) -> Result<(cpal::Stream, u32)> {
    let device = host
        .default_input_device()
        .ok_or_else(|| anyhow!("No microphone found"))?;
    let config = device.default_input_config()?;
    let rate = config.sample_rate();
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let stream_config: cpal::StreamConfig = config.into();
    let on_error = |e| eprintln!("audio stream error: {e}");

    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            stream_config,
            move |data: &[f32], _: &_| push(data, channels, |s| s, &buffer, &level),
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            stream_config,
            move |data: &[i16], _: &_| push(data, channels, |s| s as f32 / 32768.0, &buffer, &level),
            on_error,
            None,
        )?,
        cpal::SampleFormat::U16 => device.build_input_stream(
            stream_config,
            move |data: &[u16], _: &_| push(data, channels, |s| (s as f32 - 32768.0) / 32768.0, &buffer, &level),
            on_error,
            None,
        )?,
        other => bail!("Unsupported microphone sample format {other:?}"),
    };
    stream.play()?;
    Ok((stream, rate))
}

/// Builds a capture stream that hands mono f32 blocks to `sink`. Works for
/// input devices and, through WASAPI loopback, for output devices too.
pub fn build_capture(
    device: &cpal::Device,
    config: cpal::SupportedStreamConfig,
    mut sink: impl FnMut(&[f32]) + Send + 'static,
    on_error: impl FnMut(cpal::Error) + Send + 'static,
) -> Result<cpal::Stream> {
    let channels = config.channels() as usize;
    let format = config.sample_format();
    let stream_config: cpal::StreamConfig = config.into();
    let mut scratch: Vec<f32> = Vec::new();
    let mut downmix = move |frames: &mut dyn Iterator<Item = f32>| {
        scratch.clear();
        let mut acc = 0.0;
        for (i, s) in frames.enumerate() {
            acc += s;
            if (i + 1) % channels == 0 {
                scratch.push(acc / channels as f32);
                acc = 0.0;
            }
        }
        sink(&scratch);
    };
    let stream = match format {
        cpal::SampleFormat::F32 => device.build_input_stream(
            stream_config,
            move |d: &[f32], _: &_| downmix(&mut d.iter().copied()),
            on_error,
            None,
        )?,
        cpal::SampleFormat::I16 => device.build_input_stream(
            stream_config,
            move |d: &[i16], _: &_| downmix(&mut d.iter().map(|&s| s as f32 / 32768.0)),
            on_error,
            None,
        )?,
        cpal::SampleFormat::U16 => device.build_input_stream(
            stream_config,
            move |d: &[u16], _: &_| downmix(&mut d.iter().map(|&s| (s as f32 - 32768.0) / 32768.0)),
            on_error,
            None,
        )?,
        other => bail!("Unsupported sample format {other:?}"),
    };
    stream.play()?;
    Ok(stream)
}

pub fn rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
}

/// True when the clip has at least ~160 ms above a quiet-room threshold.
/// Whisper tends to invent text ("Thank you.") for silence, so silent clips are
/// dropped before they reach it.
pub fn has_speech(clip: &Captured) -> bool {
    let frame = (clip.rate as usize / 50).max(1);
    let loud = clip
        .samples
        .chunks(frame)
        .filter(|f| (f.iter().map(|s| s * s).sum::<f32>() / f.len() as f32).sqrt() > 0.006)
        .count();
    loud >= 8
}

const TAPS: usize = 63;

/// Windowed-sinc (Blackman) low-pass at ~7.2 kHz for the given input rate, or
/// just under the input's own Nyquist when it's lower (8 kHz Bluetooth
/// headsets); a cutoff above Nyquist would turn the filter into a treble boost.
fn lowpass_kernel(rate: u32) -> Vec<f32> {
    let cutoff = 7_200.0f64.min(rate as f64 * 0.45) / rate as f64;
    let mid = (TAPS / 2) as f64;
    let kernel: Vec<f64> = (0..TAPS)
        .map(|n| {
            let x = n as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * cutoff
            } else {
                (2.0 * std::f64::consts::PI * cutoff * x).sin() / (std::f64::consts::PI * x)
            };
            let w = 0.42 - 0.5 * (2.0 * std::f64::consts::PI * n as f64 / (TAPS - 1) as f64).cos()
                + 0.08 * (4.0 * std::f64::consts::PI * n as f64 / (TAPS - 1) as f64).cos();
            sinc * w
        })
        .collect();
    let sum: f64 = kernel.iter().sum();
    kernel.iter().map(|k| (k / sum) as f32).collect()
}

/// Streaming resampler to 16 kHz: low-pass FIR, then linear interpolation.
/// Keeps filter history between blocks so block edges don't click.
pub struct Resampler {
    ratio: f64,
    kernel: Vec<f32>,
    buf: Vec<f32>,
    pos: f64,
}

impl Resampler {
    pub fn new(rate: u32) -> Self {
        let half = TAPS / 2;
        Self {
            ratio: rate as f64 / TARGET_RATE as f64,
            kernel: lowpass_kernel(rate),
            buf: vec![0.0; half],
            pos: half as f64,
        }
    }

    fn fir(&self, center: usize) -> f32 {
        let start = center - TAPS / 2;
        self.buf[start..start + TAPS].iter().zip(&self.kernel).map(|(s, k)| s * k).sum()
    }

    pub fn process(&mut self, input: &[f32]) -> Vec<f32> {
        if self.ratio == 1.0 {
            return input.to_vec();
        }
        self.buf.extend_from_slice(input);
        let half = TAPS / 2;
        let mut out = Vec::with_capacity((input.len() as f64 / self.ratio) as usize + 1);
        loop {
            let idx = self.pos.floor() as usize;
            if idx + 1 + half >= self.buf.len() {
                break;
            }
            let frac = (self.pos - idx as f64) as f32;
            out.push(self.fir(idx) * (1.0 - frac) + self.fir(idx + 1) * frac);
            self.pos += self.ratio;
        }
        let consumed = (self.pos.floor() as usize).saturating_sub(half);
        self.buf.drain(..consumed);
        self.pos -= consumed as f64;
        out
    }

    /// Pushes zeros through so the tail of the input comes out.
    pub fn finish(&mut self) -> Vec<f32> {
        self.process(&[0.0; TAPS])
    }
}

pub fn resample_to_16k(input: &[f32], rate: u32) -> Vec<f32> {
    if rate == TARGET_RATE || input.is_empty() {
        return input.to_vec();
    }
    let mut r = Resampler::new(rate);
    let mut out = r.process(input);
    out.extend(r.finish());
    out.truncate((input.len() as f64 / r.ratio) as usize);
    out
}

pub fn encode_wav(samples: &[f32]) -> Result<Vec<u8>> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: TARGET_RATE,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut cursor = Cursor::new(Vec::with_capacity(samples.len() * 2 + 44));
    {
        let mut writer = hound::WavWriter::new(&mut cursor, spec)?;
        for &s in samples {
            writer.write_sample((s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16)?;
        }
        writer.finalize()?;
    }
    Ok(cursor.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicU64;
    use std::time::Instant;

    /// How long the microphone takes to start, measured the way dictation opens it.
    /// Run by hand: `cargo test --lib mic_start_timing -- --ignored --nocapture`.
    /// The audio is thrown away.
    #[test]
    #[ignore]
    fn mic_start_timing() {
        let host = cpal::default_host();
        let device = host.default_input_device().expect("no microphone");
        println!("Microphone: {:?}", device.description().map(|d| d.name().to_string()));
        println!("Format: {:?}", device.default_input_config().unwrap());
        for round in 1..=6 {
            let pressed = Instant::now();
            // Microseconds after `pressed` of the first callback, the first non-zero
            // sample and the first sample above a quiet-room level (0 = not yet).
            let first = Arc::new([AtomicU64::new(0), AtomicU64::new(0), AtomicU64::new(0)]);
            let seen = first.clone();
            let config = device.default_input_config().unwrap();
            let stream = build_capture(
                &device,
                config,
                move |block| {
                    let at = pressed.elapsed().as_micros() as u64;
                    let mark = |i: usize| {
                        let _ = seen[i].compare_exchange(0, at, Ordering::Relaxed, Ordering::Relaxed);
                    };
                    mark(0);
                    if block.iter().any(|&s| s != 0.0) {
                        mark(1);
                    }
                    if rms(block) > 0.006 {
                        mark(2);
                    }
                },
                |e| eprintln!("stream error: {e}"),
            )
            .unwrap();
            let opened = pressed.elapsed();
            std::thread::sleep(Duration::from_millis(1500));
            drop(stream);
            let ms = |i: usize| match first[i].load(Ordering::Relaxed) {
                0 => "never".to_string(),
                us => format!("{:.0} ms", us as f64 / 1000.0),
            };
            println!(
                "Round {round}: stream open {:.0} ms, first audio {}, first non-silent sample {}, first sound above room level {}",
                opened.as_secs_f64() * 1000.0,
                ms(0),
                ms(1),
                ms(2)
            );
            std::thread::sleep(Duration::from_millis(if round == 3 { 5000 } else { 400 }));
        }
    }
}
