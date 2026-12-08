//! Speaker labels for the "them" stream of a meeting.
//!
//! - `SpeakerTracker` gives live, provisional labels: each VAD segment's speaker
//!   embedding (3D-Speaker CAM++) is compared with the speakers heard so far.
//! - `diarize` runs sherpa-onnx's offline diarization (pyannote segmentation 3.0
//!   + the same embedding model + clustering) over the whole recording when the
//!   meeting ends, which is more accurate.
//!
//! Everything runs on the CPU. The offline pass cuts a long recording (20 minutes
//! or more) into pieces that run in parallel, then merges matching voices.
//! `SpeakerTracker` is `Send` and `Sync`; use it from
//! one thread at a time.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, bail, Result};
use sherpa_onnx::{
    FastClusteringConfig, OfflineSpeakerDiarization, OfflineSpeakerDiarizationConfig,
    OfflineSpeakerDiarizationSegment, OfflineSpeakerSegmentationModelConfig,
    OfflineSpeakerSegmentationPyannoteModelConfig, SpeakerEmbeddingExtractor,
    SpeakerEmbeddingExtractorConfig,
};

use crate::voices;

const SAMPLE_RATE: i32 = 16_000;
/// Segmentation model, relative to the models directory.
const SEGMENTATION_FILE: &str = "sherpa-onnx-pyannote-segmentation-3-0/model.onnx";
/// Speaker embedding model, relative to the models directory.
const EMBEDDING_FILE: &str = "3dspeaker_speech_campplus_sv_zh_en_16k-common_advanced.onnx";

/// Clips shorter than this (s) are too short to judge a speaker.
const MIN_CLIP_S: f32 = 1.5;
/// Cosine similarity to a known speaker's mean embedding needed to reuse that
/// label; below it a new speaker is created. Measured on CAM++: clips of 3 s+
/// from the same speaker score >= 0.62, different speakers <= 0.57.
const MATCH_THRESHOLD: f32 = 0.6;
/// Clips shorter than this (s) give noisy embeddings: they go to the closest
/// known speaker unless clearly unlike all of them.
const RELIABLE_CLIP_S: f32 = 2.5;
/// A short clip this unlike every known speaker starts a new tentative one.
const SHORT_NEW_THRESHOLD: f32 = 0.4;
/// Similarity a reliable clip needs to confirm a tentative speaker instead of
/// starting a new one.
const TENTATIVE_THRESHOLD: f32 = 0.6;
/// Never invent more live speakers than this; beyond it the closest one wins.
const MAX_LIVE_SPEAKERS: usize = 8;
/// Threads for embedding extraction (live) and the offline pass.
const LIVE_THREADS: i32 = 1;
const OFFLINE_THREADS: i32 = 4;
/// Threads for each piece when the offline pass runs several pieces at once.
const PIECE_THREADS: i32 = 2;
/// The offline pass never cuts a piece shorter than this (10 minutes).
const MIN_PIECE_SAMPLES: usize = 10 * 60 * SAMPLE_RATE as usize;
/// The offline pass takes about this long per second of meeting audio (ms) on
/// one piece: 311 s for a 78-minute call on a test PC.
const SPEAKER_PASS_MS_PER_S: f64 = 66.0;
/// Offline clustering threshold when the speaker count is unknown. Higher means
/// fewer speakers.
const CLUSTER_THRESHOLD: f32 = 0.8;
/// Offline: drop speech turns shorter than this (s), and merge across gaps
/// shorter than this (s).
const MIN_DURATION_ON_S: f32 = 0.3;
const MIN_DURATION_OFF_S: f32 = 0.5;
/// Offline: two speaker groups whose voice profiles are at least this alike
/// are the same person (profiles average several clips, so they score higher
/// than single clips do).
const MERGE_THRESHOLD: f32 = 0.6;
/// Offline: a group with less speech than this (ms) is folded into the
/// closest main voice.
const MIN_SPEAKER_MS: i64 = 20_000;
/// Offline: a voice profile uses this many of a group's longest turns, each
/// cut to this length (ms).
const PROFILE_TURNS: usize = 8;
const PROFILE_CLIP_MS: i64 = 10_000;

/// Paths of the two speaker models.
pub struct SpeakerModels {
    pub segmentation: PathBuf,
    pub embedding: PathBuf,
}

impl SpeakerModels {
    /// The standard layout inside a models directory.
    pub fn in_dir(dir: &Path) -> Self {
        Self {
            segmentation: dir.join(SEGMENTATION_FILE),
            embedding: dir.join(EMBEDDING_FILE),
        }
    }

    pub fn exist(&self) -> bool {
        self.segmentation.is_file() && self.embedding.is_file()
    }
}

fn path_string(path: &Path) -> Result<String> {
    if !path.is_file() {
        bail!("speaker model not found: {}", path.display());
    }
    crate::components::may_load(path)?;
    Ok(path.to_string_lossy().into_owned())
}

fn embedding_config(
    models: &SpeakerModels,
    threads: i32,
) -> Result<SpeakerEmbeddingExtractorConfig> {
    Ok(SpeakerEmbeddingExtractorConfig {
        model: Some(path_string(&models.embedding)?),
        num_threads: threads,
        debug: false,
        provider: Some("cpu".into()),
    })
}

/// A speaker heard so far: the running sum of its normalized embeddings.
/// A profile seeded only by short clips is tentative until a reliable clip
/// confirms it.
struct Known {
    sum: Vec<f32>,
    solid: bool,
    /// Reliable clips in `sum`.
    clips: usize,
    /// The remembered person this voice was recognised as (see voices.rs).
    name: Option<String>,
}

impl Known {
    fn new(sum: Vec<f32>, solid: bool) -> Self {
        Self { sum, solid, clips: usize::from(solid), name: None }
    }

    fn add(&mut self, embedding: &[f32]) {
        for (sum, x) in self.sum.iter_mut().zip(embedding) {
            *sum += x;
        }
    }

    fn similarity(&self, embedding: &[f32]) -> f32 {
        let norm = self.sum.iter().map(|x| x * x).sum::<f32>().sqrt();
        if norm == 0.0 {
            return 0.0;
        }
        self.sum.iter().zip(embedding).map(|(a, b)| a * b).sum::<f32>() / norm
    }
}

/// A live voice that sounds like someone the user named in an earlier meeting.
#[derive(Clone, Debug, PartialEq)]
pub struct Recognised {
    /// The tracker's label, "Speaker N".
    pub voice: String,
    pub name: String,
    pub score: f32,
}

/// Live, provisional labels for remote speakers.
pub struct SpeakerTracker {
    extractor: SpeakerEmbeddingExtractor,
    speakers: Vec<Known>,
    /// Remembered voices to recognise (see voices.rs).
    prints: Vec<voices::Print>,
    /// Recognised since `take_recognised` was last called.
    recognised: Vec<Recognised>,
}

impl SpeakerTracker {
    /// Loads the embedding model (the segmentation model isn't needed live).
    pub fn new(models: &SpeakerModels) -> Result<Self> {
        let config = embedding_config(models, LIVE_THREADS)?;
        let extractor = SpeakerEmbeddingExtractor::create(&config)
            .ok_or_else(|| anyhow!("could not load speaker model {}", models.embedding.display()))?;
        Ok(Self { extractor, speakers: Vec::new(), prints: Vec::new(), recognised: Vec::new() })
    }

    /// People to recognise by voice.
    pub fn remember(&mut self, prints: Vec<voices::Print>) {
        self.prints = prints;
    }

    /// Voices recognised as remembered people since the last call.
    pub fn take_recognised(&mut self) -> Vec<Recognised> {
        std::mem::take(&mut self.recognised)
    }

    /// Returns "Speaker N" (N from 1), or None when the clip is too short (< 1.5 s) to judge.
    pub fn identify(&mut self, samples_16k: &[f32]) -> Option<String> {
        if (samples_16k.len() as f32) < MIN_CLIP_S * SAMPLE_RATE as f32 {
            return None;
        }
        let embedding = normalized(self.embed(samples_16k)?)?;
        let reliable = samples_16k.len() as f32 >= RELIABLE_CLIP_S * SAMPLE_RATE as f32;
        let index =
            if reliable { self.place_reliable(embedding) } else { self.place_short(embedding) };
        Some(format!("Speaker {}", index + 1))
    }

    fn closest(&self, embedding: &[f32], solid: Option<bool>) -> Option<(usize, f32)> {
        self.speakers
            .iter()
            .enumerate()
            .filter(|(_, known)| solid.is_none_or(|s| known.solid == s))
            .map(|(i, known)| (i, known.similarity(embedding)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    fn place_reliable(&mut self, embedding: Vec<f32>) -> usize {
        if let Some((i, score)) = self.closest(&embedding, Some(true)) {
            if score >= MATCH_THRESHOLD {
                self.speakers[i].add(&embedding);
                self.speakers[i].clips += 1;
                self.recognise(i);
                return i;
            }
        }
        // Confirm a tentative profile: the reliable clip replaces its guess.
        if let Some((i, score)) = self.closest(&embedding, Some(false)) {
            if score >= TENTATIVE_THRESHOLD {
                self.speakers[i] = Known::new(embedding, true);
                return i;
            }
        }
        if self.speakers.len() >= MAX_LIVE_SPEAKERS {
            return self.closest(&embedding, None).map_or(0, |(i, _)| i);
        }
        self.speakers.push(Known::new(embedding, true));
        self.speakers.len() - 1
    }

    /// Once a voice has enough clips, checks whether it's someone remembered.
    /// A name already given to another voice stays with that voice, unless the
    /// two sound alike (one person heard as two voices).
    fn recognise(&mut self, i: usize) {
        let known = &self.speakers[i];
        if self.prints.is_empty() || known.name.is_some() || !known.solid || known.clips < voices::LIVE_MIN_CLIPS {
            return;
        }
        let Some((name, score)) = voices::best_match(&known.sum, &self.prints) else { return };
        let clash = self.speakers.iter().enumerate().any(|(j, other)| {
            j != i
                && other.name.as_deref().is_some_and(|n| n.eq_ignore_ascii_case(&name))
                && cosine(&other.sum, &known.sum) < voices::LIVE_SAME_PERSON
        });
        if clash {
            return;
        }
        self.speakers[i].name = Some(name.clone());
        self.recognised.push(Recognised { voice: format!("Speaker {}", i + 1), name, score });
    }

    fn place_short(&mut self, embedding: Vec<f32>) -> usize {
        match self.closest(&embedding, None) {
            Some((i, score))
                if score >= SHORT_NEW_THRESHOLD || self.speakers.len() >= MAX_LIVE_SPEAKERS =>
            {
                if !self.speakers[i].solid {
                    self.speakers[i].add(&embedding);
                }
                i
            }
            _ => {
                self.speakers.push(Known::new(embedding, false));
                self.speakers.len() - 1
            }
        }
    }

    fn embed(&self, samples: &[f32]) -> Option<Vec<f32>> {
        let stream = self.extractor.create_stream()?;
        stream.accept_waveform(SAMPLE_RATE, samples);
        stream.input_finished();
        if !self.extractor.is_ready(&stream) {
            return None;
        }
        self.extractor.compute(&stream)
    }
}

/// Speaker embeddings of single clips, for learning voices (see voices.rs).
pub struct Embedder {
    extractor: SpeakerEmbeddingExtractor,
}

impl Embedder {
    pub fn new(models: &SpeakerModels) -> Result<Self> {
        let extractor = SpeakerEmbeddingExtractor::create(&embedding_config(models, OFFLINE_THREADS)?)
            .ok_or_else(|| anyhow!("could not load speaker model {}", models.embedding.display()))?;
        Ok(Self { extractor })
    }

    /// The normalized embedding of a 16 kHz clip, or None when it's too short to judge.
    pub fn embed(&self, samples_16k: &[f32]) -> Option<Vec<f32>> {
        if (samples_16k.len() as f32) < MIN_CLIP_S * SAMPLE_RATE as f32 {
            return None;
        }
        embed_clip(&self.extractor, samples_16k)
    }
}

fn normalized(mut v: Vec<f32>) -> Option<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= norm);
    Some(v)
}

/// One speaker turn from the offline pass.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Turn {
    pub start_ms: i64,
    pub end_ms: i64,
    /// 1-based, renumbered in order of first appearance.
    pub speaker: usize,
}

/// Offline pass over a whole recording.
///
/// `num_speakers` fixes the speaker count when known; otherwise it is estimated.
/// A long recording is cut into pieces that run at once (see `piece_count`).
/// Expect a few seconds per minute of audio on one piece, so call it off the UI thread.
pub fn diarize(
    models: &SpeakerModels,
    samples_16k: &[f32],
    num_speakers: Option<usize>,
) -> Result<Vec<Turn>> {
    Ok(diarize_with_voices(models, samples_16k, num_speakers)?.0)
}

/// `diarize`, plus a voice profile per speaker (the sum of normalized
/// embeddings of their longest turns), for recognising remembered voices.
/// Profiles only come with an estimated speaker count.
pub fn diarize_with_voices(
    models: &SpeakerModels,
    samples_16k: &[f32],
    num_speakers: Option<usize>,
) -> Result<(Vec<Turn>, HashMap<usize, Vec<f32>>)> {
    if samples_16k.is_empty() {
        return Ok((Vec::new(), HashMap::new()));
    }
    let config = offline_config(models, OFFLINE_THREADS)?;
    // Fixed speaker counts keep one piece and one diarizer, as before.
    let run = |num_clusters: i32| -> Result<Vec<Turn>> {
        let diarizer = create_diarizer(&config)?;
        diarizer.set_config(&OfflineSpeakerDiarizationConfig {
            clustering: clustering(num_clusters),
            ..config.clone()
        });
        let result = diarizer
            .process(samples_16k)
            .ok_or_else(|| anyhow!("speaker diarization failed"))?;
        Ok(renumber(result.sort_by_start_time()))
    };

    match num_speakers {
        None => {
            let pieces = piece_count(samples_16k.len(), available_cpus());
            let turns = if pieces <= 1 {
                run(-1)?
            } else {
                let piece_config = offline_config(models, PIECE_THREADS)?;
                let len = samples_16k.len().div_ceil(pieces);
                let offsets: Vec<i64> = (0..samples_16k.chunks(len).count())
                    .map(|i| (i * len) as i64 * 1000 / SAMPLE_RATE as i64)
                    .collect();
                let parts: Vec<Result<Vec<Turn>>> = std::thread::scope(|scope| {
                    let handles: Vec<_> = samples_16k
                        .chunks(len)
                        .map(|chunk| {
                            let cfg = piece_config.clone();
                            scope.spawn(move || -> Result<Vec<Turn>> {
                                let diarizer = create_diarizer(&cfg)?;
                                let result = diarizer
                                    .process(chunk)
                                    .ok_or_else(|| anyhow!("speaker diarization failed"))?;
                                Ok(renumber(result.sort_by_start_time()))
                            })
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().unwrap_or_else(|_| Err(anyhow!("speaker diarization failed"))))
                        .collect()
                });
                let parts = parts.into_iter().collect::<Result<Vec<_>>>()?;
                join_pieces(parts, &offsets)
            };
            let extractor = SpeakerEmbeddingExtractor::create(&embedding_config(models, OFFLINE_THREADS)?)
                .ok_or_else(|| anyhow!("could not load speaker model {}", models.embedding.display()))?;
            Ok(consolidate(turns, |from, to| embed_clip(&extractor, &samples_16k[from..to.min(samples_16k.len())])))
        }
        Some(n) if n <= 1 => Ok((run(1)?, HashMap::new())),
        Some(n) => {
            // sherpa-onnx 1.13.8 leaves one of N requested clusters empty (asking
            // for 3 gives 2 speakers), so ask for one more. If a fixed version
            // returns too many, ask again for exactly N.
            let turns = run(n as i32 + 1)?;
            if count_speakers(&turns) > n {
                Ok((run(n as i32)?, HashMap::new()))
            } else {
                Ok((turns, HashMap::new()))
            }
        }
    }
}

fn offline_config(models: &SpeakerModels, threads: i32) -> Result<OfflineSpeakerDiarizationConfig> {
    Ok(OfflineSpeakerDiarizationConfig {
        segmentation: OfflineSpeakerSegmentationModelConfig {
            pyannote: OfflineSpeakerSegmentationPyannoteModelConfig {
                model: Some(path_string(&models.segmentation)?),
                ..Default::default()
            },
            num_threads: threads,
            debug: false,
            provider: Some("cpu".into()),
        },
        embedding: embedding_config(models, threads)?,
        clustering: clustering(-1),
        min_duration_on: MIN_DURATION_ON_S,
        min_duration_off: MIN_DURATION_OFF_S,
    })
}

fn create_diarizer(config: &OfflineSpeakerDiarizationConfig) -> Result<OfflineSpeakerDiarization> {
    let diarizer = OfflineSpeakerDiarization::create(config)
        .ok_or_else(|| anyhow!("could not load the speaker diarization models"))?;
    if diarizer.sample_rate() != SAMPLE_RATE {
        bail!("diarization expects {} Hz audio", diarizer.sample_rate());
    }
    Ok(diarizer)
}

fn available_cpus() -> usize {
    std::thread::available_parallelism().map_or(1, |n| n.get())
}

/// How many pieces the offline pass cuts a recording into. Each piece runs on
/// its own threads (`PIECE_THREADS`), so use half the CPUs, and keep every
/// piece at least `MIN_PIECE_SAMPLES` long so voices are heard often enough.
pub fn piece_count(samples: usize, cpus: usize) -> usize {
    (cpus / 2).min(samples / MIN_PIECE_SAMPLES).max(1)
}

/// Estimated time (ms) of the offline speaker pass over `seconds` of audio.
pub fn pass_estimate_ms(seconds: f64) -> u64 {
    let pieces = piece_count((seconds.max(0.0) * SAMPLE_RATE as f64) as usize, available_cpus());
    // Pieces share memory bandwidth, so they don't scale fully: measured 3 pieces
    // 2.2x, 6 pieces 3.2x, 12 pieces 3.6x faster, close to the square root.
    (seconds * SPEAKER_PASS_MS_PER_S / (pieces as f64).sqrt()) as u64
}

/// Joins the turns of consecutive pieces. `offsets_ms` is each piece's start.
/// Times are shifted, and each piece's speakers stay distinct from every other
/// piece's (`consolidate` merges the ones that sound alike). Speakers come back
/// numbered 1, 2, 3… by first appearance.
fn join_pieces(pieces: Vec<Vec<Turn>>, offsets_ms: &[i64]) -> Vec<Turn> {
    let mut all = Vec::new();
    let mut base = 0;
    for (turns, &offset) in pieces.into_iter().zip(offsets_ms) {
        let top = turns.iter().map(|t| t.speaker).max().unwrap_or(0);
        all.extend(turns.into_iter().map(|t| Turn {
            start_ms: t.start_ms + offset,
            end_ms: t.end_ms + offset,
            speaker: t.speaker + base,
        }));
        base += top;
    }
    renumber_turns(all).0
}

fn embed_clip(extractor: &SpeakerEmbeddingExtractor, samples: &[f32]) -> Option<Vec<f32>> {
    let stream = extractor.create_stream()?;
    stream.accept_waveform(SAMPLE_RATE, samples);
    stream.input_finished();
    if !extractor.is_ready(&stream) {
        return None;
    }
    normalized(extractor.compute(&stream)?)
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let n = norm(a) * norm(b);
    if n == 0.0 {
        0.0
    } else {
        dot / n
    }
}

/// The clustering alone splits a long call into dozens of "speakers" (75 on a
/// 78-minute meeting), most with a few seconds each. This merges groups whose
/// voices match, then folds groups with too little speech into the closest
/// voice. `embed(from, to)` returns the normalized embedding of samples
/// `from..to`. Also returns each remaining speaker's voice profile.
fn consolidate(turns: Vec<Turn>, embed: impl Fn(usize, usize) -> Option<Vec<f32>>) -> (Vec<Turn>, HashMap<usize, Vec<f32>>) {
    let to_sample = |ms: i64| (ms.max(0) as usize) * SAMPLE_RATE as usize / 1000;
    let mut speech: HashMap<usize, i64> = HashMap::new();
    for t in &turns {
        *speech.entry(t.speaker).or_default() += t.end_ms - t.start_ms;
    }

    // A voice profile per group: the sum of embeddings of its longest turns.
    let mut profiles: HashMap<usize, Vec<f32>> = HashMap::new();
    for &speaker in speech.keys() {
        let mut own: Vec<&Turn> = turns
            .iter()
            .filter(|t| t.speaker == speaker && t.end_ms - t.start_ms >= (MIN_CLIP_S * 1000.0) as i64)
            .collect();
        own.sort_by_key(|t| std::cmp::Reverse(t.end_ms - t.start_ms));
        let mut sum: Option<Vec<f32>> = None;
        for t in own.into_iter().take(PROFILE_TURNS) {
            let end = t.end_ms.min(t.start_ms + PROFILE_CLIP_MS);
            if let Some(e) = embed(to_sample(t.start_ms), to_sample(end)) {
                match &mut sum {
                    Some(s) => s.iter_mut().zip(&e).for_each(|(a, b)| *a += b),
                    None => sum = Some(e),
                }
            }
        }
        if let Some(s) = sum {
            profiles.insert(speaker, s);
        }
    }

    // Merge the most alike pair until no pair sounds like the same person.
    let mut into: HashMap<usize, usize> = HashMap::new();
    loop {
        let keys: Vec<usize> = profiles.keys().copied().collect();
        let best = keys
            .iter()
            .flat_map(|&a| keys.iter().filter(move |&&b| a < b).map(move |&b| (a, b)))
            .map(|(a, b)| (a, b, cosine(&profiles[&a], &profiles[&b])))
            .max_by(|x, y| x.2.total_cmp(&y.2));
        let Some((a, b, score)) = best else { break };
        if score < MERGE_THRESHOLD {
            break;
        }
        let (keep, gone) = if speech[&a] >= speech[&b] { (a, b) } else { (b, a) };
        let gone_profile = profiles.remove(&gone).unwrap_or_default();
        if let Some(p) = profiles.get_mut(&keep) {
            p.iter_mut().zip(&gone_profile).for_each(|(x, y)| *x += y);
        }
        let moved = speech.remove(&gone).unwrap_or(0);
        *speech.entry(keep).or_default() += moved;
        into.insert(gone, keep);
    }
    let resolve = |mut s: usize, into: &HashMap<usize, usize>| {
        while let Some(&next) = into.get(&s) {
            s = next;
        }
        s
    };

    // Groups with little speech go to the closest main voice, or, without a
    // usable profile, to whoever spoke nearest in time.
    let main: Vec<usize> = speech.iter().filter(|(_, &ms)| ms >= MIN_SPEAKER_MS).map(|(&s, _)| s).collect();
    if !main.is_empty() {
        for (&small, _) in speech.iter().filter(|(_, &ms)| ms < MIN_SPEAKER_MS) {
            let closest = profiles.get(&small).and_then(|p| {
                main.iter()
                    .filter_map(|m| profiles.get(m).map(|q| (*m, cosine(p, q))))
                    .max_by(|x, y| x.1.total_cmp(&y.1))
                    .map(|(m, _)| m)
            });
            let nearest = || {
                let mine: Vec<&Turn> = turns.iter().filter(|t| resolve(t.speaker, &into) == small).collect();
                turns
                    .iter()
                    .filter(|t| main.contains(&resolve(t.speaker, &into)))
                    .min_by_key(|t| mine.iter().map(|m| (t.start_ms - m.start_ms).abs()).min().unwrap_or(i64::MAX))
                    .map(|t| resolve(t.speaker, &into))
            };
            if let Some(target) = closest.or_else(nearest) {
                into.insert(small, target);
            }
        }
    }

    let merged = turns
        .into_iter()
        .map(|t| Turn { speaker: resolve(t.speaker, &into), ..t })
        .collect();
    let (turns, ids) = renumber_turns(merged);
    let profiles = profiles.into_iter().filter_map(|(old, p)| ids.get(&old).map(|&new| (new, p))).collect();
    (turns, profiles)
}

/// Renumbers speakers 1, 2, 3… by first appearance. Also returns old → new.
fn renumber_turns(turns: Vec<Turn>) -> (Vec<Turn>, HashMap<usize, usize>) {
    let mut ids = HashMap::new();
    let turns = turns
        .into_iter()
        .map(|t| {
            let next = ids.len() + 1;
            Turn { speaker: *ids.entry(t.speaker).or_insert(next), ..t }
        })
        .collect();
    (turns, ids)
}

fn clustering(num_clusters: i32) -> FastClusteringConfig {
    FastClusteringConfig { num_clusters, threshold: CLUSTER_THRESHOLD, compute_confidence: false }
}

fn count_speakers(turns: &[Turn]) -> usize {
    turns.iter().map(|t| t.speaker).max().unwrap_or(0)
}

/// Sherpa's speaker ids can skip numbers; renumber by first appearance.
fn renumber(segments: Vec<OfflineSpeakerDiarizationSegment>) -> Vec<Turn> {
    let mut ids = HashMap::new();
    segments
        .into_iter()
        .filter(|s| s.end > s.start)
        .map(|s| {
            let next = ids.len() + 1;
            Turn {
                start_ms: (s.start * 1000.0).round() as i64,
                end_ms: (s.end * 1000.0).round() as i64,
                speaker: *ids.entry(s.speaker).or_insert(next),
            }
        })
        .collect()
}

/// Speaker with the most overlap for [start_ms, end_ms), if any.
pub fn speaker_for(turns: &[Turn], start_ms: i64, end_ms: i64) -> Option<usize> {
    let mut overlap: HashMap<usize, i64> = HashMap::new();
    for turn in turns {
        let shared = end_ms.min(turn.end_ms) - start_ms.max(turn.start_ms);
        if shared > 0 {
            *overlap.entry(turn.speaker).or_default() += shared;
        }
    }
    // Ties go to the lower speaker number so the result is deterministic.
    overlap
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then(b.0.cmp(&a.0)))
        .map(|(speaker, _)| speaker)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turn(start_s: i64, end_s: i64, speaker: usize) -> Turn {
        Turn { start_ms: start_s * 1000, end_ms: end_s * 1000, speaker }
    }

    #[test]
    fn piece_count_follows_length_and_cpus() {
        let min = |m: usize| m * 60 * 16_000;
        assert_eq!(piece_count(min(19), 32), 1);
        assert_eq!(piece_count(min(60), 32), 6);
        assert_eq!(piece_count(min(60), 4), 2);
        assert_eq!(piece_count(min(60), 1), 1);
        assert_eq!(piece_count(0, 16), 1);
    }

    #[test]
    fn join_pieces_shifts_times_and_keeps_speakers_apart() {
        let t = |s, e, speaker| Turn { start_ms: s, end_ms: e, speaker };
        let joined = join_pieces(vec![vec![t(0, 1000, 1), t(1000, 2000, 2)], vec![t(0, 500, 1)]], &[0, 600_000]);
        assert_eq!(joined[2].start_ms, 600_000);
        assert_eq!(joined[2].end_ms, 600_500);
        assert_eq!(joined.iter().map(|t| t.speaker).collect::<Vec<_>>(), vec![1, 2, 3]);
    }

    #[test]
    fn consolidate_merges_same_voice_and_folds_scraps() {
        // Voices: 1 and 3 are the same person (same direction); 2 is someone else;
        // 4 is a 2-second scrap closest to voice 2.
        let voice = |speaker: usize| match speaker {
            1 | 3 => vec![1.0, 0.0, 0.0],
            2 => vec![0.0, 1.0, 0.0],
            _ => vec![0.1, 0.9, 0.3],
        };
        let turns = vec![turn(0, 30, 1), turn(30, 60, 2), turn(60, 90, 3), turn(90, 92, 4), turn(92, 120, 1)];
        let by_start: Vec<(i64, usize)> = turns.iter().map(|t| (t.start_ms, t.speaker)).collect();
        let (out, profiles) = consolidate(turns, |from, _| {
            let ms = (from * 1000 / SAMPLE_RATE as usize) as i64;
            by_start.iter().find(|(s, _)| *s == ms).map(|(_, sp)| voice(*sp))
        });
        let speakers: Vec<usize> = out.iter().map(|t| t.speaker).collect();
        assert_eq!(speakers, vec![1, 2, 1, 2, 1]);
        // A profile for each voice that's left, under its new number.
        let mut kept: Vec<usize> = profiles.keys().copied().collect();
        kept.sort();
        assert_eq!(kept, vec![1, 2]);
        assert!(cosine(&profiles[&1], &[1.0, 0.0, 0.0]) > 0.99);
    }

    /// Runs the speaker pass on a real recording and compares it with labels
    /// the user gave live. MURMUR_WAV=path\them.wav MURMUR_DB=copy.sqlite MURMUR_MEETING=id
    /// MURMUR_SHERPA_MODELS=<folder with the sherpa-onnx models>
    #[test]
    #[ignore]
    fn real_recording() {
        let wav = std::env::var("MURMUR_WAV").unwrap();
        let samples: Vec<f32> = hound::WavReader::open(&wav).unwrap().into_samples::<i16>().filter_map(|s| s.ok()).map(|s| s as f32 / 32768.0).collect();
        let models = SpeakerModels::in_dir(Path::new(&std::env::var("MURMUR_SHERPA_MODELS").unwrap()));
        let t0 = std::time::Instant::now();
        let turns = diarize(&models, &samples, None).unwrap();
        let mut speech: HashMap<usize, i64> = HashMap::new();
        for t in &turns { *speech.entry(t.speaker).or_default() += t.end_ms - t.start_ms; }
        let mut v: Vec<_> = speech.into_iter().collect();
        v.sort();
        println!("{} speakers in {:?}: {:?}", v.len(), t0.elapsed(), v.iter().map(|(s, ms)| format!("{s}:{}s", ms / 1000)).collect::<Vec<_>>());
        let c = rusqlite::Connection::open(std::env::var("MURMUR_DB").unwrap()).unwrap();
        let mut st = c.prepare("SELECT speaker, start_ms, end_ms FROM meeting_lines WHERE meeting_id = ?1 AND source = 'them'").unwrap();
        let rows: Vec<(Option<String>, i64, i64)> = st.query_map([std::env::var("MURMUR_MEETING").unwrap().parse::<i64>().unwrap()], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?))).unwrap().map(|r| r.unwrap()).collect();
        let mut table: std::collections::BTreeMap<String, HashMap<usize, usize>> = Default::default();
        for (who, s, e) in rows {
            let who = who.unwrap_or_default();
            if who.starts_with("Speaker ") { continue; }
            if let Some(n) = speaker_for(&turns, s, e) { *table.entry(who).or_default().entry(n).or_default() += 1; }
        }
        for (who, m) in table { println!("{who}: {m:?}"); }
    }
}
