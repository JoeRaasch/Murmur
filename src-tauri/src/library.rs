//! Commands for finding and reusing what Murmur has stored: search across meetings and
//! history, meeting exports, and meeting playback. Everything stays on this PC.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, State};

use crate::export::{self, Audio, Format};
use crate::{import, playback, store, Core};

/// Searches every meeting's title, notes and transcript.
#[tauri::command]
pub async fn search_meetings(core: State<'_, Arc<Core>>, query: String) -> Result<store::MeetingSearch, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || core.store.search_meetings(&query))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

/// Searches all dictation history, not just the entries on screen.
#[tauri::command]
pub async fn search_history(core: State<'_, Arc<Core>>, query: String, limit: Option<u32>) -> Result<store::HistorySearch, String> {
    let core = core.inner().clone();
    let limit = limit.unwrap_or(200).min(1000);
    tauri::async_runtime::spawn_blocking(move || core.store.search_history(&query, limit))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

fn format(name: &str) -> Result<Format, String> {
    Format::parse(name).ok_or_else(|| format!("Unknown export format: {name}"))
}

/// A meeting as text in one of the export formats, or `"transcript"` for just the
/// transcript as shown (what Copy transcript puts on the clipboard).
#[tauri::command]
pub fn meeting_as_text(core: State<Arc<Core>>, id: i64, format: String) -> Result<String, String> {
    let detail = core.store.meeting(id).map_err(|e| e.to_string())?;
    if format == "transcript" {
        return Ok(export::transcript_text(&detail.lines));
    }
    Ok(export::render(&detail, self::format(&format)?))
}

/// Asks where to save, then writes the export there: a text format, or the recording
/// (`"audio-wav"`, `"audio-mp3"`). Returns the path, or `None` if the user cancelled.
#[tauri::command]
pub async fn export_meeting(app: AppHandle, core: State<'_, Arc<Core>>, id: i64, format: String) -> Result<Option<String>, String> {
    let core = core.inner().clone();
    if let Some(audio) = Audio::parse(&format) {
        return tauri::async_runtime::spawn_blocking(move || export_audio(&app, &core, id, audio))
            .await
            .map_err(|e| e.to_string())?;
    }
    let format = self::format(&format)?;
    tauri::async_runtime::spawn_blocking(move || {
        let detail = core.store.meeting(id).map_err(|e| e.to_string())?;
        let file_name = export::file_name(&detail.meeting.title, format);
        let Some(path) = save_dialog(&app, &file_name, format.label(), format.extension()) else { return Ok(None) };
        std::fs::write(&path, export::render(&detail, format)).map_err(|e| format!("Couldn't save {}: {e}", path.display()))?;
        Ok(Some(path.to_string_lossy().into_owned()))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// "Save as", over the main window. `None` if the user cancelled.
fn save_dialog(app: &AppHandle, file_name: &str, label: &str, extension: &str) -> Option<PathBuf> {
    use tauri_plugin_dialog::DialogExt;
    let mut dialog = app.dialog().file().set_title("Export meeting").set_file_name(file_name).add_filter(label, &[extension]);
    if let Some(main) = tauri::Manager::get_webview_window(app, "main") {
        dialog = dialog.set_parent(&main);
    }
    dialog.blocking_save_file()?.into_path().ok()
}

/// The meeting's recording, both sides mixed as in playback.
fn export_audio(app: &AppHandle, core: &Core, id: i64, audio: Audio) -> Result<Option<String>, String> {
    let title = core.store.meeting(id).map_err(|e| e.to_string())?.meeting.title;
    let mix = playback::open_meeting(core, id).ok_or("This meeting has no recording to export")?;
    // Check before asking where to save, so nobody picks a place for nothing.
    let ffmpeg = match audio {
        Audio::Wav => None,
        Audio::Mp3 => Some(
            import::ffmpeg_exe(&core.settings.lock().clone())
                .map_err(|e| e.to_string())?
                .ok_or("MP3 needs the Video & audio decoder. Download it in Settings → Components, or export WAV")?,
        ),
    };
    let Some(path) = save_dialog(app, &export::audio_file_name(&title, audio), audio.label(), audio.extension()) else { return Ok(None) };
    let failed = |e: &dyn std::fmt::Display| format!("Couldn't save {}: {e}", path.display());
    let write_wav = |to: &Path| -> Result<(), String> {
        let mut file = std::io::BufWriter::new(std::fs::File::create(to).map_err(|e| failed(&e))?);
        mix.write_wav(&mut file).map_err(|e| failed(&e))
    };
    match ffmpeg {
        None => write_wav(&path)?,
        Some(ffmpeg) => {
            // ffmpeg encodes from a WAV written next to the result, deleted afterwards.
            let wav = path.with_extension("murmur-export.wav");
            let encoded = write_wav(&wav).and_then(|_| encode_mp3(&ffmpeg, &wav, &path).map_err(|e| failed(&e)));
            let _ = std::fs::remove_file(&wav);
            if encoded.is_err() {
                let _ = std::fs::remove_file(&path);
            }
            encoded?;
        }
    }
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Speech at 64 kbit/s mono: about 29 MB an hour, against 115 MB for the WAV.
fn encode_mp3(ffmpeg: &Path, wav: &Path, mp3: &Path) -> anyhow::Result<()> {
    let file = |p: &Path| {
        let mut arg = std::ffi::OsString::from("file:");
        arg.push(p.as_os_str());
        arg
    };
    let mut args: Vec<std::ffi::OsString> =
        ["-hide_banner", "-nostdin", "-loglevel", "error", "-protocol_whitelist", "file", "-i"].iter().map(Into::into).collect();
    args.push(file(wav));
    args.extend(["-vn", "-c:a", "libmp3lame", "-b:a", "64k", "-y"].iter().map(Into::into));
    args.push(file(mp3));
    let output = crate::child::spawn_piped(ffmpeg, args)?.wait_with_output()?;
    if !output.status.success() {
        let message = String::from_utf8_lossy(&output.stderr);
        anyhow::bail!("the decoder couldn't encode MP3: {}", message.lines().last().unwrap_or("unknown error").trim());
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MeetingAudio {
    pub duration_ms: u64,
}

/// Whether the meeting's recording can be played (and how long it is). `None` when its
/// audio folder is gone or it's still being recorded. The audio itself is served at
/// `murmur-audio://<id>` (see `playback`).
#[tauri::command]
pub async fn meeting_audio(core: State<'_, Arc<Core>>, id: i64) -> Result<Option<MeetingAudio>, String> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        playback::open_meeting(&core, id).map(|mix| MeetingAudio { duration_ms: mix.duration_ms() })
    })
    .await
    .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A real meeting folder to WAV and MP3, as Export does. Set MURMUR_TEST_MEETING_DIR,
    /// MURMUR_TEST_FFMPEG and MURMUR_TEST_OUT (a folder), then run with --ignored.
    #[test]
    #[ignore]
    fn exports_a_real_recording() {
        let var = |name: &str| PathBuf::from(std::env::var(name).unwrap_or_else(|_| panic!("set {name}")));
        let (meeting, ffmpeg, out) = (var("MURMUR_TEST_MEETING_DIR"), var("MURMUR_TEST_FFMPEG"), var("MURMUR_TEST_OUT"));
        let mix = playback::Mix::open(&meeting).expect("a recording");
        let wav = out.join("export.wav");
        let started = std::time::Instant::now();
        mix.write_wav(&mut std::io::BufWriter::new(std::fs::File::create(&wav).unwrap())).unwrap();
        let wav_time = started.elapsed();
        let mp3 = out.join("export.mp3");
        encode_mp3(&ffmpeg, &wav, &mp3).unwrap();
        let size = |p: &Path| std::fs::metadata(p).unwrap().len() / 1_000_000;
        println!(
            "{} min: WAV {} MB in {wav_time:?}, MP3 {} MB in {:?}",
            mix.duration_ms() / 60_000,
            size(&wav),
            size(&mp3),
            started.elapsed() - wav_time
        );
        assert_eq!(hound::WavReader::open(&wav).unwrap().duration() as u64 * 1000 / 16_000, mix.duration_ms());
    }
}
