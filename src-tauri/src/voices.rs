//! Remembered voices: once the user names a remote speaker, Murmur keeps a
//! voice print for that person and names them by itself in later meetings
//! (live, in the speaker pass after a meeting, and in imported files).
//!
//! A voice print is the average CAM++ speaker embedding (192 numbers, see
//! diarize.rs) of the lines the user credited to that person. It's built per
//! meeting from that meeting's lines, stored in the local database, and a
//! person's print is the weighted mix of their meetings. Rebuilding one
//! meeting's part from its current labels is how corrections work: rename a
//! speaker Murmur got wrong and that meeting stops teaching the wrong name.
//! Prints never leave the PC.
//!
//! What teaches a print: "them" lines carrying a name the user gave (a
//! rename, "All N lines", or a line moved by hand). Names Murmur recognised
//! itself teach nothing until the user confirms them, so a mistake can't
//! reinforce itself. "You" (the mic) is never learned.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Result};
use parking_lot::Mutex;
use serde::Serialize;
use tauri::{Emitter, State};

use crate::diarize;
use crate::meeting::{self, Deps};
use crate::store::MeetingLine;
use crate::Core;

/// Cosine similarity a voice needs to a person's print to be named after them.
/// Measured on two real meetings with the same people: the same person
/// in the other meeting scored 0.59–0.69 (a voice group, or the mean of 3+
/// lines); people who weren't that person at most 0.49. Within one meeting the
/// same person scores 0.9+, so a print learned in a meeting is very sure there.
pub const MATCH_THRESHOLD: f32 = 0.55;
/// ...and it must beat the next closest person by this much (two similar
/// voices' prints are 0.5 alike; their own groups beat each other by 0.45+).
pub const MATCH_MARGIN: f32 = 0.15;
/// Live: a voice is compared with the prints once it has this many clips of
/// 2.5 s or more (a single clip is too noisy to name anyone).
pub const LIVE_MIN_CLIPS: usize = 3;
/// Live: two voices recognised as the same person are kept as that person
/// only when they also sound alike (the tracker sometimes hears one person as
/// two voices); otherwise the first one keeps the name.
pub const LIVE_SAME_PERSON: f32 = 0.5;

/// Per person per meeting, the longest lines used to learn from, each cut to
/// this length (ms). Lines shorter than `LEARN_MIN_MS` give noisy embeddings.
const LEARN_CLIPS: usize = 16;
const LEARN_CLIP_MS: i64 = 10_000;
const LEARN_MIN_MS: i64 = 2_000;
/// A person needs at least this many usable lines in a meeting to learn from it.
const LEARN_MIN_LINES: usize = 3;
/// A clip this unlike the rest of a person's clips is probably someone else
/// (a line credited by mistake) and is left out. A person's own clips scored
/// 0.70 or more against their mean in a test meeting; other people's single lines
/// at most 0.45 against a print.
const OUTLIER_BELOW: f32 = 0.4;
/// One meeting counts at most this many clips' worth in a person's print, so a
/// long meeting doesn't drown out the others.
const MEETING_WEIGHT_CAP: usize = LEARN_CLIPS;

/// A person's voice print, normalized.
#[derive(Clone, Debug)]
pub struct Print {
    pub name: String,
    pub embedding: Vec<f32>,
}

/// What one meeting taught about one person.
#[derive(Clone, Debug)]
pub struct Learned {
    pub name: String,
    pub embedding: Vec<f32>,
    pub clips: usize,
    pub speech_ms: i64,
}

/// A remembered person, for Settings.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RememberedVoice {
    pub name: String,
    /// Meetings the print was learned from.
    pub meetings: i64,
    /// Seconds of speech it was learned from.
    pub seconds: i64,
    pub updated_at: String,
}

pub fn cosine(a: &[f32], b: &[f32]) -> f32 {
    if a.len() != b.len() {
        return 0.0;
    }
    let dot: f32 = a.iter().zip(b).map(|(x, y)| x * y).sum();
    let norm = |v: &[f32]| v.iter().map(|x| x * x).sum::<f32>().sqrt();
    let n = norm(a) * norm(b);
    if n == 0.0 || !n.is_finite() {
        0.0
    } else {
        dot / n
    }
}

fn normalize(mut v: Vec<f32>) -> Option<Vec<f32>> {
    let norm = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if !norm.is_finite() || norm == 0.0 {
        return None;
    }
    v.iter_mut().for_each(|x| *x /= norm);
    Some(v)
}

/// Weighted sum of vectors of the same length, normalized.
fn weighted_mean<'a>(parts: impl IntoIterator<Item = (&'a [f32], f32)>) -> Option<Vec<f32>> {
    let mut sum: Option<Vec<f32>> = None;
    for (v, w) in parts {
        match &mut sum {
            None => sum = Some(v.iter().map(|x| x * w).collect()),
            Some(s) if s.len() == v.len() => s.iter_mut().zip(v).for_each(|(a, b)| *a += b * w),
            Some(_) => {}
        }
    }
    normalize(sum?)
}

/// The average of one person's clips, leaving out clips unlike the rest (a
/// line credited to them by mistake). Returns the print and how many clips it
/// kept.
pub fn clip_mean(clips: &[Vec<f32>]) -> Option<(Vec<f32>, usize)> {
    let first = weighted_mean(clips.iter().map(|c| (c.as_slice(), 1.0)))?;
    // Judge each clip against the others, so a bad one can't pull the mean to itself.
    let kept: Vec<&Vec<f32>> = clips
        .iter()
        .filter(|c| {
            if clips.len() < 3 {
                return true;
            }
            let others = weighted_mean(clips.iter().filter(|o| !std::ptr::eq(*o, *c)).map(|o| (o.as_slice(), 1.0)));
            others.is_none_or(|o| cosine(c, &o) >= OUTLIER_BELOW)
        })
        .collect();
    if kept.is_empty() {
        return Some((first, clips.len()));
    }
    let mean = weighted_mean(kept.iter().map(|c| (c.as_slice(), 1.0)))?;
    Some((mean, kept.len()))
}

/// A person's print from what each meeting taught: `(embedding, clips)`.
/// Each meeting weighs as many clips as it had, up to a cap.
pub fn combine(parts: &[(Vec<f32>, usize)]) -> Option<Vec<f32>> {
    weighted_mean(parts.iter().map(|(e, n)| (e.as_slice(), (*n).min(MEETING_WEIGHT_CAP) as f32)))
}

/// The person a voice belongs to: the closest print, if it's close enough and
/// clearly closer than the next one.
pub fn best_match(profile: &[f32], prints: &[Print]) -> Option<(String, f32)> {
    let mut scored: Vec<(&Print, f32)> = prints.iter().map(|p| (p, cosine(profile, &p.embedding))).collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    let (best, score) = *scored.first()?;
    let runner_up = scored.get(1).map_or(f32::MIN, |s| s.1);
    (score >= MATCH_THRESHOLD && score - runner_up >= MATCH_MARGIN).then(|| (best.name.clone(), score))
}

/// Names voice groups after remembered people. Each group gets its best match;
/// when two groups match the same person, only the closer one keeps the name
/// (the speaker pass already decided they're different people). Names in
/// `taken` (given by the user in this meeting) are never handed out again.
pub fn assign<K: Copy + Eq + std::hash::Hash>(
    groups: &[(K, Vec<f32>)],
    prints: &[Print],
    taken: &HashSet<String>,
) -> HashMap<K, (String, f32)> {
    let taken: HashSet<String> = taken.iter().map(|n| n.to_lowercase()).collect();
    let mut best: HashMap<String, (K, String, f32)> = HashMap::new();
    for (key, profile) in groups {
        let Some((name, score)) = best_match(profile, prints) else { continue };
        let folded = name.to_lowercase();
        if taken.contains(&folded) {
            continue;
        }
        if best.get(&folded).is_none_or(|b| score > b.2) {
            best.insert(folded, (*key, name, score));
        }
    }
    best.into_values().map(|(key, name, score)| (key, (name, score))).collect()
}

/// A speaker label Murmur made up ("Speaker 3"), or none.
pub fn is_auto_label(speaker: Option<&str>) -> bool {
    speaker.is_none_or(|s| s.strip_prefix("Speaker ").is_some_and(|n| n.parse::<u32>().is_ok()))
}

/// The lines that teach each person's voice: remote lines with a name the
/// user gave. `recognised` are names Murmur gave itself in this meeting; their
/// lines count only where the user moved them by hand. `forgotten` (lowercase)
/// are people the user told Murmur to forget for this meeting. Each person's
/// longest lines come first.
pub fn teaching_lines<'a>(
    lines: &'a [MeetingLine],
    recognised: &HashSet<String>,
    forgotten: &HashSet<String>,
) -> HashMap<String, Vec<&'a MeetingLine>> {
    let recognised: HashSet<String> = recognised.iter().map(|n| n.to_lowercase()).collect();
    let mut by_name: HashMap<String, Vec<&MeetingLine>> = HashMap::new();
    let mut spelling: HashMap<String, String> = HashMap::new();
    for line in lines {
        let Some(name) = line.speaker.as_deref().map(str::trim) else { continue };
        let folded = name.to_lowercase();
        if line.source != "them"
            || is_auto_label(Some(name))
            || folded == "you"
            || line.end_ms - line.start_ms < LEARN_MIN_MS
            || forgotten.contains(&folded)
            || (recognised.contains(&folded) && !line.manual)
        {
            continue;
        }
        let shown = spelling.entry(folded).or_insert_with(|| name.to_string()).clone();
        by_name.entry(shown).or_default().push(line);
    }
    for lines in by_name.values_mut() {
        lines.sort_by_key(|l| std::cmp::Reverse(l.end_ms - l.start_ms));
    }
    by_name.retain(|_, lines| lines.len() >= LEARN_MIN_LINES);
    by_name
}

/// What a meeting teaches: per person, the mean of their longest lines.
/// `embed(start_ms, end_ms)` returns a clip's normalized embedding.
pub fn learn_from(
    lines: &[MeetingLine],
    recognised: &HashSet<String>,
    forgotten: &HashSet<String>,
    mut embed: impl FnMut(i64, i64) -> Option<Vec<f32>>,
) -> Vec<Learned> {
    let mut out = Vec::new();
    for (name, own) in teaching_lines(lines, recognised, forgotten) {
        let mut clips = Vec::new();
        let mut speech_ms = 0;
        for line in own.into_iter().take(LEARN_CLIPS) {
            let end = line.end_ms.min(line.start_ms + LEARN_CLIP_MS);
            if let Some(e) = embed(line.start_ms, end) {
                clips.push(e);
                speech_ms += end - line.start_ms;
            }
        }
        if clips.len() < LEARN_MIN_LINES {
            continue;
        }
        if let Some((embedding, kept)) = clip_mean(&clips) {
            out.push(Learned { name, embedding, clips: kept, speech_ms });
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Reads `start_ms..end_ms` of a 16 kHz mono 16-bit WAV without loading the rest.
pub fn read_clip(reader: &mut hound::WavReader<std::io::BufReader<std::fs::File>>, start_ms: i64, end_ms: i64) -> Vec<f32> {
    let rate = reader.spec().sample_rate as i64;
    let from = (start_ms.max(0) * rate / 1000) as u32;
    let to = ((end_ms.max(0) * rate / 1000) as u32).min(reader.duration());
    if to <= from || reader.seek(from).is_err() {
        return Vec::new();
    }
    reader.samples::<i16>().take((to - from) as usize).filter_map(|s| s.ok()).map(|s| s as f32 / 32768.0).collect()
}

/// Learning runs one at a time, and a meeting asked for again while it's
/// queued is learned once.
static QUEUE: Mutex<Vec<i64>> = Mutex::new(Vec::new());
static RUNNING: Mutex<()> = Mutex::new(());

/// Re-learns what meeting `id` teaches, in the background, once its recording
/// is finished. Called after the speaker pass and whenever the user names
/// speakers in a saved meeting.
pub fn relearn(deps: &Deps, id: i64) {
    if !deps.settings.lock().remember_voices {
        return;
    }
    {
        let mut queue = QUEUE.lock();
        if queue.contains(&id) {
            return;
        }
        queue.push(id);
    }
    let deps = deps.clone();
    std::thread::spawn(move || {
        let _one_at_a_time = RUNNING.lock();
        QUEUE.lock().retain(|m| *m != id);
        if let Err(e) = learn_meeting(&deps, id) {
            eprintln!("learning voices from meeting {id}: {e:#}");
        }
    });
}

/// Rebuilds meeting `id`'s part of everyone's print from its current labels.
pub fn learn_meeting(deps: &Deps, id: i64) -> Result<()> {
    let settings = deps.settings.lock().clone();
    let models = diarize::SpeakerModels::in_dir(Path::new(&settings.sherpa_models));
    let path = meeting::meeting_dir(&deps.store, &settings, &deps.data_dir, id).join("them.wav");
    if !models.exist() || !path.is_file() {
        return Ok(());
    }
    let lines = deps.store.lines(id)?;
    let recognised = deps.store.recognised_names(id)?;
    let forgotten = deps.store.forgotten_voices(id)?;
    if teaching_lines(&lines, &recognised, &forgotten).is_empty() {
        // Nothing to learn, but something may have been learned before (a name since removed).
        deps.store.set_meeting_voices(id, &[])?;
        return Ok(());
    }
    let extractor = diarize::Embedder::new(&models)?;
    let mut reader = hound::WavReader::open(&path)?;
    if reader.spec().channels != 1 || reader.spec().bits_per_sample != 16 {
        return Err(anyhow!("unexpected recording format"));
    }
    let learned = learn_from(&lines, &recognised, &forgotten, |from, to| extractor.embed(&read_clip(&mut reader, from, to)));
    deps.store.set_meeting_voices(id, &learned)?;
    let _ = deps.app.emit("voices-changed", ());
    Ok(())
}

/// Once, after an update: learns from meetings named before this feature
/// existed (and any whose learning was cut short).
pub fn learn_past_meetings(deps: &Deps, skip: impl Fn(i64) -> bool) {
    if !deps.settings.lock().remember_voices {
        return;
    }
    let Ok(ids) = deps.store.meetings_to_learn() else { return };
    for id in ids.into_iter().filter(|id| !skip(*id)) {
        if deps.recording.load(Ordering::SeqCst) {
            // Leave the CPU to the meeting; the rest happens on a later start.
            return;
        }
        let _one_at_a_time = RUNNING.lock();
        if let Err(e) = learn_meeting(deps, id) {
            eprintln!("learning voices from meeting {id}: {e:#}");
        }
        let _ = deps.store.mark_voices_learned(id);
    }
}

/// At startup, once things have settled: learns from meetings named before
/// this feature existed.
pub(crate) fn setup(core: Arc<Core>) {
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(30));
        let busy = |id: i64| core.meetings.status().meeting_id == Some(id) || core.importer.meeting_id() == Some(id);
        learn_past_meetings(&core.deps(), busy);
    });
}

/// The user named speakers in meeting `id`: learn from it again. A meeting
/// still being recorded or transcribed learns when it ends instead.
pub(crate) fn named(core: &Core, id: i64) {
    let status = core.meetings.status();
    let recording = status.meeting_id == Some(id) && status.state != "finishing";
    if recording || core.importer.meeting_id() == Some(id) {
        return;
    }
    relearn(&core.deps(), id);
}

// ---------- Commands ----------

/// Everyone Murmur remembers, by name.
#[tauri::command]
pub fn list_voices(core: State<Arc<Core>>) -> Result<Vec<RememberedVoice>, String> {
    core.store.remembered_voices().map_err(|e| e.to_string())
}

/// Forgets a person's voice. Meetings they were learned from won't teach it
/// again; naming them in a new meeting starts a new print.
#[tauri::command]
pub fn forget_voice(app: tauri::AppHandle, core: State<Arc<Core>>, name: String) -> Result<(), String> {
    core.store.forget_voice(&name).map_err(|e| e.to_string())?;
    let _ = app.emit("voices-changed", ());
    Ok(())
}

/// Renames a remembered person (past meetings keep the name they had).
/// Renaming to someone already remembered merges the two prints.
#[tauri::command]
pub fn rename_voice(app: tauri::AppHandle, core: State<Arc<Core>>, from: String, to: String) -> Result<(), String> {
    let to = to.trim();
    if to.is_empty() {
        return Err("Name can't be empty".into());
    }
    if to.eq_ignore_ascii_case("you") || is_auto_label(Some(to)) {
        return Err("Choose a person's name".into());
    }
    core.store.rename_voice(&from, to).map_err(|e| e.to_string())?;
    let _ = app.emit("voices-changed", ());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(v: &[f32]) -> Vec<f32> {
        normalize(v.to_vec()).unwrap()
    }

    fn print(name: &str, v: &[f32]) -> Print {
        Print { name: name.into(), embedding: unit(v) }
    }

    fn line(id: i64, speaker: &str, secs: i64, manual: bool) -> MeetingLine {
        MeetingLine {
            id,
            meeting_id: 1,
            source: "them".into(),
            speaker: Some(speaker.into()),
            start_ms: id * 100_000,
            end_ms: id * 100_000 + secs * 1000,
            text: String::new(),
            translation: None,
            language: None,
            voice: Some("Speaker 1".into()),
            manual,
        }
    }

    #[test]
    fn matches_only_when_close_and_clearly_closest() {
        let prints = vec![print("Host", &[1.0, 0.0, 0.0]), print("Guest", &[0.0, 1.0, 0.0])];
        // Close to Host.
        assert_eq!(best_match(&unit(&[0.9, 0.2, 0.1]), &prints).map(|m| m.0), Some("Host".into()));
        // Halfway between the two: not clearly either.
        assert_eq!(best_match(&unit(&[0.7, 0.7, 0.1]), &prints), None);
        // Nobody known.
        assert_eq!(best_match(&unit(&[0.1, 0.1, 1.0]), &prints), None);
        // No prints at all, or a print from another model (other length).
        assert_eq!(best_match(&unit(&[1.0, 0.0, 0.0]), &[]), None);
        assert_eq!(best_match(&unit(&[1.0, 0.0]), &prints), None);
    }

    #[test]
    fn two_groups_never_share_a_name() {
        let prints = vec![print("Host", &[1.0, 0.0, 0.0]), print("Guest", &[0.0, 1.0, 0.0])];
        let groups = vec![(1, unit(&[0.8, 0.2, 0.0])), (2, unit(&[0.95, 0.05, 0.0])), (3, unit(&[0.0, 1.0, 0.1]))];
        let named = assign(&groups, &prints, &HashSet::new());
        assert_eq!(named.get(&2).map(|n| n.0.as_str()), Some("Host"));
        assert!(!named.contains_key(&1));
        assert_eq!(named.get(&3).map(|n| n.0.as_str()), Some("Guest"));
        // A name the user already gave someone in this meeting isn't handed out.
        let named = assign(&groups, &prints, &HashSet::from(["host".to_string()]));
        assert!(!named.contains_key(&2));
        assert!(named.contains_key(&3));
    }

    #[test]
    fn one_bad_clip_doesnt_move_the_print() {
        let host = [1.0, 0.1, 0.0];
        let clips = vec![unit(&host), unit(&[0.95, 0.15, 0.05]), unit(&[1.0, 0.05, 0.1]), unit(&[0.0, 0.0, 1.0])];
        let (mean, kept) = clip_mean(&clips).unwrap();
        assert_eq!(kept, 3);
        assert!(cosine(&mean, &unit(&host)) > 0.99);
    }

    #[test]
    fn meetings_mix_by_clips_up_to_a_cap() {
        let a = unit(&[1.0, 0.0]);
        let b = unit(&[0.0, 1.0]);
        // Equal weight when both meetings gave plenty of clips.
        let both = combine(&[(a.clone(), 16), (b.clone(), 400)]).unwrap();
        assert!((cosine(&both, &a) - cosine(&both, &b)).abs() < 1e-5);
        // A meeting with few clips counts for less.
        let mixed = combine(&[(a.clone(), 16), (b.clone(), 4)]).unwrap();
        assert!(cosine(&mixed, &a) > cosine(&mixed, &b));
    }

    #[test]
    fn learns_only_from_names_the_user_gave() {
        let mut lines = vec![
            line(1, "Host", 5, false),
            line(2, "Host", 4, false),
            line(3, "Host", 3, false),
            line(4, "Host", 1, false), // too short to learn from
            line(5, "Guest", 6, false),
            line(6, "Guest", 6, false),
            line(7, "Guest", 6, true), // moved by hand: the user's word
            line(8, "Speaker 2", 9, false),
            line(9, "Speaker 2", 9, false),
            line(10, "Speaker 2", 9, false),
            line(11, "Presenter", 9, false), // only two lines: not enough
            line(12, "Presenter", 9, false),
        ];
        lines.push(MeetingLine { source: "me".into(), ..line(13, "You", 9, false) });
        // Guest was recognised by Murmur: only the line the user moved counts, so not enough.
        let recognised = HashSet::from(["Guest".to_string()]);
        let by_name = teaching_lines(&lines, &recognised, &HashSet::new());
        let mut names: Vec<&String> = by_name.keys().collect();
        names.sort();
        assert_eq!(names, vec!["Host"]);
        assert_eq!(by_name["Host"].iter().map(|l| l.id).collect::<Vec<_>>(), vec![1, 2, 3]);
        // The user confirmed Guest: all three lines teach.
        let by_name = teaching_lines(&lines, &HashSet::new(), &HashSet::new());
        assert_eq!(by_name["Guest"].len(), 3);
        // Host was forgotten for this meeting.
        let by_name = teaching_lines(&lines, &HashSet::new(), &HashSet::from(["host".to_string()]));
        assert!(!by_name.contains_key("Host"));
    }

    #[test]
    fn learning_a_meeting_averages_each_person() {
        let lines = vec![line(1, "Host", 5, false), line(2, "Host", 5, false), line(3, "Host", 5, false), line(4, "Host", 5, false)];
        // Line 4 sounds like someone else (credited by mistake).
        let learned = learn_from(&lines, &HashSet::new(), &HashSet::new(), |from, _| {
            Some(if from == 400_000 { unit(&[0.0, 1.0]) } else { unit(&[1.0, 0.05 * (from / 100_000) as f32]) })
        });
        assert_eq!(learned.len(), 1);
        assert_eq!(learned[0].clips, 3);
        assert_eq!(learned[0].speech_ms, 20_000);
        assert!(cosine(&learned[0].embedding, &unit(&[1.0, 0.1])) > 0.99);
    }

    fn stats(v: &mut [f32]) -> String {
        if v.is_empty() {
            return "none".into();
        }
        v.sort_by(|a, b| a.total_cmp(b));
        let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
        format!("n={} min={:.2} p10={:.2} med={:.2} p90={:.2} max={:.2}", v.len(), at(0.0), at(0.1), at(0.5), at(0.9), at(1.0))
    }

    /// Measures recognition on real meetings: learns from meeting A, then
    /// recognises in meeting B (per line, per person, live tracker, speaker pass).
    /// MURMUR_DB=copy.sqlite MURMUR_A=<id> MURMUR_B=<id> MURMUR_SHERPA_MODELS=<folder> (audio from the meetings' folders).
    /// With MURMUR_SPLIT_S=1200 and A = B, learns from before that time and tests after it.
    /// Needs Murmur's onnxruntime.dll next to the test exe (see docs/ARCHITECTURE.md).
    #[test]
    #[ignore]
    fn real_meetings() {
        let store = crate::store::Store::open(Path::new(&std::env::var("MURMUR_DB").unwrap())).unwrap();
        let models = diarize::SpeakerModels::in_dir(Path::new(&std::env::var("MURMUR_SHERPA_MODELS").unwrap()));
        let embedder = diarize::Embedder::new(&models).unwrap();
        let id = |k: &str| std::env::var(k).unwrap().parse::<i64>().unwrap();
        let (a, b) = (id("MURMUR_A"), id("MURMUR_B"));
        let wav = |m: i64| Path::new(&store.audio_dir(m).unwrap().unwrap()).join("them.wav");
        let none = HashSet::new();
        let split = std::env::var("MURMUR_SPLIT_S").ok().and_then(|s| s.parse::<i64>().ok()).map_or((i64::MAX, 0), |s| (s * 1000, s * 1000));

        let lines_a: Vec<MeetingLine> = store.lines(a).unwrap().into_iter().filter(|l| l.start_ms < split.0).collect();
        let mut reader = hound::WavReader::open(wav(a)).unwrap();
        // How alike each person's own clips are (for the outlier rule).
        let mut own = Vec::new();
        for (_, ls) in teaching_lines(&lines_a, &none, &none) {
            let clips: Vec<Vec<f32>> = ls
                .iter()
                .take(LEARN_CLIPS)
                .filter_map(|l| embedder.embed(&read_clip(&mut reader, l.start_ms, l.end_ms.min(l.start_ms + LEARN_CLIP_MS))))
                .collect();
            if let Some((m, _)) = clip_mean(&clips) {
                own.extend(clips.iter().map(|c| cosine(c, &m)));
            }
        }
        println!("A clip vs own mean: {}", stats(&mut own));
        let t0 = std::time::Instant::now();
        let learned = learn_from(&lines_a, &none, &none, |f, t| embedder.embed(&read_clip(&mut reader, f, t)));
        println!(
            "learned from {a} in {:?}: {:?}",
            t0.elapsed(),
            learned.iter().map(|l| (&l.name, l.clips, l.speech_ms / 1000)).collect::<Vec<_>>()
        );
        let prints: Vec<Print> = learned.iter().map(|l| Print { name: l.name.clone(), embedding: l.embedding.clone() }).collect();
        for (i, p) in prints.iter().enumerate() {
            for q in &prints[i + 1..] {
                println!("  print {} vs {}: {:.2}", p.name, q.name, cosine(&p.embedding, &q.embedding));
            }
        }

        let lines_b: Vec<MeetingLine> = store.lines(b).unwrap().into_iter().filter(|l| l.start_ms >= split.1).collect();
        let mut reader = hound::WavReader::open(wav(b)).unwrap();
        let named_b: Vec<&MeetingLine> = lines_b
            .iter()
            .filter(|l| l.source == "them" && !is_auto_label(l.speaker.as_deref()) && l.end_ms - l.start_ms >= 2500)
            .collect();
        // Per line.
        let (mut same, mut diff) = (Vec::new(), Vec::new());
        let mut per_name: HashMap<String, Vec<Vec<f32>>> = HashMap::new();
        for l in &named_b {
            let Some(e) = embedder.embed(&read_clip(&mut reader, l.start_ms, l.end_ms.min(l.start_ms + LEARN_CLIP_MS))) else { continue };
            let who = l.speaker.clone().unwrap();
            for p in &prints {
                let s = cosine(&e, &p.embedding);
                if p.name.eq_ignore_ascii_case(&who) {
                    same.push(s)
                } else {
                    diff.push(s)
                }
            }
            per_name.entry(who).or_default().push(e);
        }
        println!("B single lines, same person: {}", stats(&mut same));
        println!("B single lines, other person: {}", stats(&mut diff));
        // Per person, averaging k lines at a time.
        for k in [1usize, 3, 5, 10, 1000] {
            let (mut same, mut diff) = (Vec::new(), Vec::new());
            let mut matched: HashMap<String, usize> = HashMap::new();
            for (who, es) in &per_name {
                for chunk in es.chunks(k.min(es.len())) {
                    let Some(m) = weighted_mean(chunk.iter().map(|e| (e.as_slice(), 1.0))) else { continue };
                    for p in &prints {
                        let s = cosine(&m, &p.embedding);
                        if p.name.eq_ignore_ascii_case(who) {
                            same.push(s)
                        } else {
                            diff.push(s)
                        }
                    }
                    let got = best_match(&m, &prints).map_or("-".to_string(), |x| x.0);
                    *matched.entry(format!("{who}->{got}")).or_default() += 1;
                }
            }
            let mut matched: Vec<_> = matched.into_iter().collect();
            matched.sort();
            println!("B mean of {k} lines: same {} | other {}\n   matches: {matched:?}", stats(&mut same), stats(&mut diff));
        }

        // Live: the tracker over B's remote lines in order.
        let mut tracker = diarize::SpeakerTracker::new(&models).unwrap();
        tracker.remember(prints.clone());
        let mut truth: HashMap<String, HashMap<String, usize>> = HashMap::new();
        for l in lines_b.iter().filter(|l| l.source == "them") {
            let samples = read_clip(&mut reader, l.start_ms, l.end_ms);
            if let Some(v) = tracker.identify(&samples) {
                *truth.entry(v.clone()).or_default().entry(l.speaker.clone().unwrap_or_default()).or_default() += 1;
                for r in tracker.take_recognised() {
                    println!("live at {}s: {} -> {} ({:.2}); voice so far {:?}", l.start_ms / 1000, r.voice, r.name, r.score, truth.get(&r.voice));
                }
            }
        }
        let mut t: Vec<_> = truth.into_iter().collect();
        t.sort_by(|x, y| x.0.cmp(&y.0));
        println!("live voices vs the names the user gave: {t:?}");

        // Speaker pass.
        let samples: Vec<f32> = hound::WavReader::open(wav(b))
            .unwrap()
            .into_samples::<i16>()
            .filter_map(|s| s.ok())
            .map(|s| s as f32 / 32768.0)
            .collect();
        let t0 = std::time::Instant::now();
        let (turns, profiles) = diarize::diarize_with_voices(&models, &samples, None).unwrap();
        println!("speaker pass on {b}: {} groups in {:?}", profiles.len(), t0.elapsed());
        let mut groups: Vec<(usize, Vec<f32>)> = profiles.into_iter().collect();
        groups.sort_by_key(|g| g.0);
        for (g, p) in &groups {
            let mut who: HashMap<&str, usize> = HashMap::new();
            for l in &named_b {
                if diarize::speaker_for(&turns, l.start_ms, l.end_ms) == Some(*g) {
                    *who.entry(l.speaker.as_deref().unwrap()).or_default() += 1;
                }
            }
            let mut scores: Vec<(String, f32)> = prints.iter().map(|q| (q.name.clone(), cosine(p, &q.embedding))).collect();
            scores.sort_by(|x, y| y.1.total_cmp(&x.1));
            println!("  group {g}: lines {who:?}; scores {:?}", scores.iter().map(|(n, s)| format!("{n} {s:.2}")).collect::<Vec<_>>());
        }
        println!("speaker pass names: {:?}", assign(&groups, &prints, &HashSet::new()));
    }
}
