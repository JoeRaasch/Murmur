//! Meeting exports: Markdown, plain text, and SRT / WebVTT subtitles of the transcript.
//! Pure formatting; `library.rs` asks where to save and writes the file.

use crate::store::{MeetingDetail, MeetingLine};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    Markdown,
    Text,
    Srt,
    Vtt,
}

impl Format {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "markdown" => Some(Self::Markdown),
            "text" => Some(Self::Text),
            "srt" => Some(Self::Srt),
            "vtt" => Some(Self::Vtt),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Text => "txt",
            Self::Srt => "srt",
            Self::Vtt => "vtt",
        }
    }

    /// The file type's name in the save dialog.
    pub fn label(self) -> &'static str {
        match self {
            Self::Markdown => "Markdown",
            Self::Text => "Plain text",
            Self::Srt => "SubRip subtitles",
            Self::Vtt => "WebVTT subtitles",
        }
    }
}

pub fn render(detail: &MeetingDetail, format: Format) -> String {
    match format {
        Format::Markdown => markdown(detail),
        Format::Text => text(detail),
        Format::Srt => srt(&detail.lines),
        Format::Vtt => vtt(&detail.lines),
    }
}

/// Just the transcript, as on screen: "[01:23] Guest: text", translation underneath.
pub fn transcript_text(lines: &[MeetingLine]) -> String {
    let mut out = String::new();
    for line in lines {
        out.push_str(&format!("[{}] {}: {}\n", clock(line.start_ms), speaker(line), one_line(&line.text)));
        if let Some(t) = translation(line) {
            out.push_str(&format!("    {t}\n"));
        }
    }
    out
}

fn title(detail: &MeetingDetail) -> &str {
    let t = detail.meeting.title.trim();
    if t.is_empty() { "Untitled meeting" } else { t }
}

/// "Wednesday, October 21, 2026, 10:34 AM · 1 hr 18 min".
fn when(detail: &MeetingDetail) -> String {
    let date = chrono::DateTime::parse_from_rfc3339(&detail.meeting.started_at)
        .map(|d| d.format("%A, %B %-d, %Y, %-I:%M %p").to_string())
        .unwrap_or_else(|_| detail.meeting.started_at.clone());
    format!("{date} · {}", duration(detail.meeting.duration_ms))
}

/// "Source: https://…" and a line break, for a meeting transcribed from a link; else nothing.
fn source(detail: &MeetingDetail) -> String {
    match detail.source_url.as_deref().map(str::trim).filter(|u| !u.is_empty()) {
        Some(url) => format!("Source: {}\n", one_line(url)),
        None => String::new(),
    }
}

fn notes(detail: &MeetingDetail) -> Option<&str> {
    detail.notes.as_deref().map(str::trim).filter(|n| !n.is_empty())
}

fn markdown(detail: &MeetingDetail) -> String {
    let mut out = format!("# {}\n\n{}\n", one_line(title(detail)), when(detail));
    let source = source(detail);
    if !source.is_empty() {
        out.push_str(&format!("\n{source}"));
    }
    if let Some(notes) = notes(detail) {
        out.push_str(&format!("\n## Notes\n\n{notes}\n"));
    }
    out.push_str("\n## Transcript\n\n");
    if detail.lines.is_empty() {
        out.push_str("Nothing was transcribed.\n");
    }
    for line in &detail.lines {
        out.push_str(&format!("**[{}] {}:** {}\n", clock(line.start_ms), speaker(line), one_line(&line.text)));
        if let Some(t) = translation(line) {
            out.push_str(&format!("> {t}\n"));
        }
        out.push('\n');
    }
    out.truncate(out.trim_end().len());
    out.push('\n');
    out
}

fn text(detail: &MeetingDetail) -> String {
    let mut out = format!("{}\n{}\n{}", one_line(title(detail)), when(detail), source(detail));
    if let Some(notes) = notes(detail) {
        out.push_str(&format!("\nNOTES\n\n{notes}\n"));
    }
    out.push_str("\nTRANSCRIPT\n\n");
    out.push_str(&transcript_text(&detail.lines));
    out
}

fn srt(lines: &[MeetingLine]) -> String {
    let mut out = String::new();
    for (i, line) in lines.iter().enumerate() {
        let (start, end) = cue_times(line);
        // A blank line ends a cue and "-->" marks timings, so neither may appear in the text.
        let mut body = format!("{}: {}", speaker(line), one_line(&line.text));
        if let Some(t) = translation(line) {
            body.push('\n');
            body.push_str(&t);
        }
        out.push_str(&format!("{}\n{} --> {}\n{}\n\n", i + 1, srt_time(start), srt_time(end), body.replace("-->", "->")));
    }
    out
}

fn vtt(lines: &[MeetingLine]) -> String {
    let mut out = String::from("WEBVTT\n\n");
    for line in lines {
        let (start, end) = cue_times(line);
        let mut body = format!("<v {}>{}", vtt_escape(&speaker(line)), vtt_escape(&one_line(&line.text)));
        if let Some(t) = translation(line) {
            body.push('\n');
            body.push_str(&vtt_escape(&t));
        }
        out.push_str(&format!("{} --> {}\n{}\n\n", vtt_time(start), vtt_time(end), body));
    }
    out
}

/// Players reject cues that end before they start; give those a moment on screen.
fn cue_times(line: &MeetingLine) -> (i64, i64) {
    let start = line.start_ms.max(0);
    let end = if line.end_ms > start { line.end_ms } else { start + 1000 };
    (start, end)
}

/// Cue text is HTML-like: `&`, `<` and `>` must be written as entities (this also keeps "-->" out).
fn vtt_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

fn speaker(line: &MeetingLine) -> String {
    let name = line.speaker.as_deref().map(str::trim).filter(|s| !s.is_empty());
    one_line(name.unwrap_or(if line.source == "me" { "You" } else { "Speaker" }))
}

fn translation(line: &MeetingLine) -> Option<String> {
    line.translation.as_deref().map(one_line).filter(|t| !t.is_empty())
}

/// Collapses line breaks and runs of spaces, so a line stays one line in every format.
fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The transcript's own clock: "02:03", or "1:02:03" past an hour.
pub fn clock(ms: i64) -> String {
    let s = ms.max(0) / 1000;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 { format!("{h}:{m:02}:{s:02}") } else { format!("{m:02}:{s:02}") }
}

fn hms(ms: i64) -> (i64, i64, i64, i64) {
    let ms = ms.max(0);
    (ms / 3_600_000, (ms / 60_000) % 60, (ms / 1000) % 60, ms % 1000)
}

pub fn srt_time(ms: i64) -> String {
    let (h, m, s, f) = hms(ms);
    format!("{h:02}:{m:02}:{s:02},{f:03}")
}

pub fn vtt_time(ms: i64) -> String {
    let (h, m, s, f) = hms(ms);
    format!("{h:02}:{m:02}:{s:02}.{f:03}")
}

/// "38 sec", "42 min", "1 hr 5 min", like the meetings list.
fn duration(ms: i64) -> String {
    if ms < 60_000 {
        return format!("{} sec", (ms.max(0) as f64 / 1000.0).round() as i64);
    }
    let min = (ms as f64 / 60_000.0).round() as i64;
    if min < 60 {
        return format!("{min} min");
    }
    if min % 60 == 0 { format!("{} hr", min / 60) } else { format!("{} hr {} min", min / 60, min % 60) }
}

/// The meeting's recording, both sides mixed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Audio {
    Wav,
    /// Through ffmpeg, about a quarter of the size.
    Mp3,
}

impl Audio {
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "audio-wav" => Some(Self::Wav),
            "audio-mp3" => Some(Self::Mp3),
            _ => None,
        }
    }

    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Mp3 => "mp3",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Wav => "WAV audio",
            Self::Mp3 => "MP3 audio",
        }
    }
}

/// A Windows-safe file name from the meeting title.
pub fn file_name(title: &str, format: Format) -> String {
    format!("{}.{}", file_stem(title), format.extension())
}

pub fn audio_file_name(title: &str, audio: Audio) -> String {
    format!("{}.{}", file_stem(title), audio.extension())
}

fn file_stem(title: &str) -> String {
    let mut base: String = title
        .chars()
        .map(|c| if c.is_control() || "<>:\"/\\|?*".contains(c) { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(80)
        .collect();
    base = base.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    let reserved = ["CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "LPT1", "LPT2", "LPT3"];
    if base.is_empty() || reserved.iter().any(|r| r.eq_ignore_ascii_case(&base)) {
        base = "Meeting".into();
    }
    base
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::MeetingSummary;

    fn line(id: i64, source: &str, speaker: Option<&str>, start_ms: i64, end_ms: i64, text: &str, translation: Option<&str>) -> MeetingLine {
        MeetingLine {
            id,
            meeting_id: 1,
            source: source.into(),
            speaker: speaker.map(Into::into),
            start_ms,
            end_ms,
            text: text.into(),
            translation: translation.map(Into::into),
            language: None,
            voice: None,
            manual: false,
        }
    }

    fn detail() -> MeetingDetail {
        MeetingDetail {
            meeting: MeetingSummary {
                id: 1,
                title: "Team meeting".into(),
                started_at: "2026-10-21T10:34:13+09:00".into(),
                duration_ms: 78 * 60_000,
                line_count: 3,
                language: "auto".into(),
                translate: true,
                has_notes: true,
                notes_stale: false,
                preview: String::new(),
            },
            lines: vec![
                line(1, "me", Some("You"), 1_250, 3_000, "Hi everyone.", None),
                line(2, "them", Some("Guest"), 3_723_456, 3_725_000, "a < b && c --> d\n\nok", None),
                line(3, "them", None, 5_000, 5_000, "こんにちは", Some("Hello")),
            ],
            notes: Some("## Decisions\n- Ship it".into()),
            source_url: None,
            recognised: Vec::new(),
        }
    }

    #[test]
    fn timestamps() {
        assert_eq!(srt_time(3_723_456), "01:02:03,456");
        assert_eq!(vtt_time(3_723_456), "01:02:03.456");
        assert_eq!(srt_time(-5), "00:00:00,000");
        assert_eq!(clock(83_000), "01:23");
        assert_eq!(clock(3_723_456), "1:02:03");
        assert_eq!(duration(78 * 60_000), "1 hr 18 min");
        assert_eq!(duration(38_000), "38 sec");
    }

    #[test]
    fn srt_cues() {
        let s = render(&detail(), Format::Srt);
        let cues: Vec<&str> = s.trim_end().split("\n\n").collect();
        assert_eq!(cues.len(), 3);
        assert_eq!(cues[0], "1\n00:00:01,250 --> 00:00:03,000\nYou: Hi everyone.");
        // No blank line or extra arrow inside a cue.
        assert_eq!(cues[1], "2\n01:02:03,456 --> 01:02:05,000\nGuest: a < b && c -> d ok");
        // Zero-length cue gets a second; missing speaker falls back; translation underneath.
        assert_eq!(cues[2], "3\n00:00:05,000 --> 00:00:06,000\nSpeaker: こんにちは\nHello");
    }

    #[test]
    fn vtt_cues() {
        let v = render(&detail(), Format::Vtt);
        assert!(v.starts_with("WEBVTT\n\n00:00:01.250 --> 00:00:03.000\n<v You>Hi everyone.\n\n"), "{v}");
        assert!(v.contains("<v Guest>a &lt; b &amp;&amp; c --&gt; d ok\n"), "{v}");
        assert!(v.contains("00:00:05.000 --> 00:00:06.000\n<v Speaker>こんにちは\nHello\n"));
        assert_eq!(v.matches(" --> ").count(), 3);
    }

    #[test]
    fn markdown_and_text() {
        let md = render(&detail(), Format::Markdown);
        assert!(md.starts_with("# Team meeting\n\nWednesday, October 21, 2026, 10:34 AM · 1 hr 18 min\n\n## Notes\n\n## Decisions\n- Ship it\n\n## Transcript\n\n"), "{md}");
        assert!(md.contains("**[00:01] You:** Hi everyone.\n"));
        assert!(md.contains("**[00:05] Speaker:** こんにちは\n> Hello\n"));
        assert!(md.ends_with("> Hello\n"));
        let mut linked = detail();
        linked.source_url = Some("https://www.youtube.com/watch?v=jNQXAC9IVRw".into());
        let md = render(&linked, Format::Markdown);
        assert!(md.starts_with("# Team meeting\n\nWednesday, October 21, 2026, 10:34 AM · 1 hr 18 min\n\nSource: https://www.youtube.com/watch?v=jNQXAC9IVRw\n\n## Notes"), "{md}");
        let txt = render(&linked, Format::Text);
        assert!(txt.starts_with("Team meeting\nWednesday, October 21, 2026, 10:34 AM · 1 hr 18 min\nSource: https://www.youtube.com/watch?v=jNQXAC9IVRw\n\nNOTES"), "{txt}");
        let txt = render(&detail(), Format::Text);
        assert!(txt.contains("\nTRANSCRIPT\n\n[00:01] You: Hi everyone.\n"), "{txt}");
        assert!(txt.contains("[00:05] Speaker: こんにちは\n    Hello\n"));
        let mut empty = detail();
        empty.notes = None;
        assert!(!render(&empty, Format::Text).contains("NOTES"));
    }

    #[test]
    fn file_names() {
        assert_eq!(file_name("Q3: plan/review?", Format::Markdown), "Q3 plan review.md");
        assert_eq!(file_name("  ..  ", Format::Srt), "Meeting.srt");
        assert_eq!(file_name("con", Format::Text), "Meeting.txt");
        assert_eq!(file_name("Meeting · Oct 21, 10:34 AM", Format::Vtt), "Meeting · Oct 21, 10 34 AM.vtt");
    }
}
