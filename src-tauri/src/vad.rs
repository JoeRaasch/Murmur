//! Voice activity detection for meeting mode. Wraps sherpa-onnx's Silero VAD and
//! cuts a 16 kHz mono stream into speech segments at pauses.
//!
//! On top of sherpa's own segmentation this adds padding from a ring buffer (so
//! the first and last words aren't clipped) and splits long monologues at the
//! quietest moment near the limit instead of mid-word.
//!
//! `Vad` is `Send` and `Sync`; use it from one thread at a time.

use std::collections::VecDeque;
use std::path::Path;

use anyhow::{anyhow, Result};
use sherpa_onnx::{SileroVadModelConfig, VadModelConfig, VoiceActivityDetector};

/// File name of the Silero VAD model inside the models directory.
pub const MODEL_FILE: &str = "silero_vad.onnx";

/// Input sample rate (mono).
pub const SAMPLE_RATE: usize = 16_000;
/// Silero window: samples fed to the model at a time.
const WINDOW: usize = 512;
/// Speech probability above which a window counts as speech.
const THRESHOLD: f32 = 0.5;
/// Silence (s) that ends a segment. Shorter pauses split sentences mid-thought,
/// which hurts recognition and translation; live drafts cover the wait.
const MIN_SILENCE_S: f32 = 0.55;
/// Shortest speech (s) that opens a segment.
const MIN_SPEECH_S: f32 = 0.25;
/// Sherpa's own limit (s): beyond it, sherpa cuts at the next tiny pause. Our
/// force-split below normally fires first.
const SHERPA_MAX_SPEECH_S: f32 = 20.0;
/// Audio (ms) added before and after each segment.
const PAD_MS: usize = 200;
/// An open segment longer than this (s) is force-split, so a long monologue
/// still produces finished lines regularly.
const FORCE_SPLIT_S: usize = 10;
/// The split point is the quietest frame within this many seconds of the end.
const SPLIT_SEARCH_S: usize = 2;
/// Frame length (ms) used to find the quietest moment.
const SPLIT_FRAME_MS: usize = 30;
/// Audio history kept for padding and splitting (s). Must exceed
/// `FORCE_SPLIT_S` plus the padding.
const RING_S: usize = 30;

const PAD: usize = SAMPLE_RATE * PAD_MS / 1000;
const MIN_SPEECH: usize = (SAMPLE_RATE as f32 * MIN_SPEECH_S) as usize;
const FORCE_SPLIT: usize = SAMPLE_RATE * FORCE_SPLIT_S;
const SPLIT_SEARCH: usize = SAMPLE_RATE * SPLIT_SEARCH_S;
const SPLIT_FRAME: usize = SAMPLE_RATE * SPLIT_FRAME_MS / 1000;
const RING: usize = SAMPLE_RATE * RING_S;

/// One finished stretch of speech, padded.
pub struct VadSegment {
    /// Absolute index of `samples[0]` in the 16 kHz stream since creation.
    pub start_sample: usize,
    pub samples: Vec<f32>,
}

pub struct Vad {
    detector: VoiceActivityDetector,
    /// Samples waiting to fill a whole window.
    pending: Vec<f32>,
    /// Recent audio; `ring[0]` is absolute sample `ring_start`.
    ring: VecDeque<f32>,
    ring_start: usize,
    /// Absolute sample count pushed into the ring.
    total: usize,
    /// Absolute index of sherpa's sample 0 (moves when sherpa is reset).
    sherpa_base: usize,
    /// Estimated start of the speech sherpa is currently inside.
    open_start: Option<usize>,
    /// Speech before this index has already been emitted (unpadded end).
    emitted_until: usize,
    /// Padded end of the last emitted segment, so padding never duplicates audio.
    padded_until: usize,
    ready: VecDeque<VadSegment>,
}

impl Vad {
    /// Loads the Silero model. Input must be 16 kHz mono.
    pub fn new(model: &Path) -> Result<Self> {
        if !model.is_file() {
            return Err(anyhow!("VAD model not found: {}", model.display()));
        }
        crate::components::may_load(model)?;
        let config = VadModelConfig {
            silero_vad: SileroVadModelConfig {
                model: Some(model.to_string_lossy().into_owned()),
                threshold: THRESHOLD,
                min_silence_duration: MIN_SILENCE_S,
                min_speech_duration: MIN_SPEECH_S,
                window_size: WINDOW as i32,
                max_speech_duration: SHERPA_MAX_SPEECH_S,
            },
            sample_rate: SAMPLE_RATE as i32,
            num_threads: 1,
            provider: Some("cpu".into()),
            debug: false,
            ..Default::default()
        };
        // Sherpa's internal buffer must hold the longest segment it may emit.
        let detector = VoiceActivityDetector::create(&config, SHERPA_MAX_SPEECH_S + 40.0)
            .ok_or_else(|| anyhow!("could not load VAD model {}", model.display()))?;
        Ok(Self {
            detector,
            pending: Vec::with_capacity(WINDOW),
            ring: VecDeque::with_capacity(RING + WINDOW),
            ring_start: 0,
            total: 0,
            sherpa_base: 0,
            open_start: None,
            emitted_until: 0,
            padded_until: 0,
            ready: VecDeque::new(),
        })
    }

    /// Feeds audio of any length.
    pub fn accept(&mut self, mut samples: &[f32]) {
        if !self.pending.is_empty() {
            let take = (WINDOW - self.pending.len()).min(samples.len());
            self.pending.extend_from_slice(&samples[..take]);
            samples = &samples[take..];
            if self.pending.len() < WINDOW {
                return;
            }
            let window = std::mem::take(&mut self.pending);
            self.window(&window);
            self.pending = window;
            self.pending.clear();
        }
        let mut chunks = samples.chunks_exact(WINDOW);
        for window in &mut chunks {
            self.window(window);
        }
        self.pending.extend_from_slice(chunks.remainder());
    }

    /// Next finished segment, oldest first.
    pub fn pop(&mut self) -> Option<VadSegment> {
        self.ready.pop_front()
    }

    /// True while the stream is inside speech.
    #[allow(dead_code)] // part of the module's API; not needed by meeting.rs yet
    pub fn is_speech(&self) -> bool {
        self.detector.detected()
    }

    /// The speech still being spoken (padded at the start), for live drafts.
    /// `None` outside speech.
    pub fn open_segment(&self) -> Option<VadSegment> {
        let open = self.open_start?.max(self.emitted_until);
        let from = open.saturating_sub(PAD).max(self.padded_until).max(self.ring_start).min(self.total);
        let range = from - self.ring_start..self.total - self.ring_start;
        Some(VadSegment { start_sample: from, samples: self.ring.range(range).copied().collect() })
    }

    /// End of stream: the open segment (if any) becomes poppable. The detector
    /// is reset, so feeding more audio afterwards starts fresh.
    pub fn flush(&mut self) {
        let tail = std::mem::take(&mut self.pending);
        self.push_ring(&tail);
        self.drain_detector();
        if let Some(open) = self.open_start.take() {
            let start = open.max(self.emitted_until);
            if self.total > start {
                self.emit(start, self.total, false);
            }
        }
        self.detector.flush();
        self.drain_detector();
        self.detector.reset();
        self.sherpa_base = self.total;
        self.open_start = None;
    }

    fn window(&mut self, window: &[f32]) {
        self.push_ring(window);
        self.detector.accept_waveform(window);
        self.drain_detector();

        if self.detector.detected() {
            if self.open_start.is_none() {
                // Same look-back sherpa uses for a segment's start.
                let start = self.total.saturating_sub(2 * WINDOW + MIN_SPEECH);
                self.open_start = Some(start.max(self.ring_start));
            }
        } else {
            self.open_start = None;
        }

        if let Some(open) = self.open_start {
            let start = open.max(self.emitted_until);
            if self.total - start > FORCE_SPLIT {
                let split = self.quietest_point(self.total - SPLIT_SEARCH, self.total);
                self.emit(start, split, true);
            }
        }
    }

    /// Moves sherpa's finished segments into `ready`, trimming any part already
    /// emitted by a force-split.
    fn drain_detector(&mut self) {
        while let Some(segment) = self.detector.front() {
            let start = self.sherpa_base + segment.start().max(0) as usize;
            let end = start + segment.n().max(0) as usize;
            self.detector.pop();
            let trimmed = start < self.emitted_until;
            let start = start.max(self.emitted_until);
            // A leftover after a force-split may be just a breath; skip it.
            if end > start && (!trimmed || end - start >= MIN_SPEECH) {
                self.emit(start, end, false);
            }
            self.open_start = None;
        }
    }

    /// Queues `[start, end)` with padding. A force-split has no right padding,
    /// since the next segment starts right there.
    fn emit(&mut self, start: usize, end: usize, split: bool) {
        let from = start
            .saturating_sub(PAD)
            .max(self.padded_until)
            .max(self.ring_start)
            .min(end);
        let to = if split { end } else { (end + PAD).min(self.total) };
        let range = from - self.ring_start..to - self.ring_start;
        let samples = self.ring.range(range).copied().collect();
        self.ready.push_back(VadSegment { start_sample: from, samples });
        self.emitted_until = end;
        self.padded_until = to;
    }

    /// Midpoint of the lowest-energy frame in `[from, to)`.
    fn quietest_point(&self, from: usize, to: usize) -> usize {
        let from = from.max(self.ring_start);
        let mut best = (f32::MAX, to);
        let mut at = from;
        while at + SPLIT_FRAME <= to {
            let offset = at - self.ring_start;
            let energy: f32 = self.ring.range(offset..offset + SPLIT_FRAME).map(|s| s * s).sum();
            if energy < best.0 {
                best = (energy, at + SPLIT_FRAME / 2);
            }
            at += SPLIT_FRAME;
        }
        best.1
    }

    fn push_ring(&mut self, samples: &[f32]) {
        self.ring.extend(samples);
        self.total += samples.len();
        if self.ring.len() > RING {
            let excess = self.ring.len() - RING;
            self.ring.drain(..excess);
            self.ring_start += excess;
        }
    }
}
