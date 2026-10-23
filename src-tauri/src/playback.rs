//! Meeting playback. The "me" and "them" recordings are mixed into one WAV and served to
//! the main window over a custom URI scheme, `murmur-audio://<meeting id>` (WebView2 sees
//! it as `http://murmur-audio.localhost/<id>`).
//!
//! The mix is made on the fly for each byte range the player asks for, so nothing extra is
//! written to disk and a long meeting starts playing at once. Only a meeting id is accepted:
//! the folder comes from the database, never from the URL, so no other file can be reached.

use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use tauri::http::{header, Request, Response, StatusCode};
use tauri::{AppHandle, Manager, UriSchemeContext, UriSchemeResponder, Wry};

pub const SCHEME: &str = "murmur-audio";

const HEADER_LEN: u64 = 44;
/// The most sent per request (about a minute of 16 kHz audio); the player asks for more as it goes.
const MAX_CHUNK: u64 = 2 << 20;

/// The meeting's recordings, read as one mono 16-bit WAV.
pub struct Mix {
    sources: Vec<PathBuf>,
    rate: u32,
    frames: u32,
}

impl Mix {
    /// `None` when the folder has no usable recording.
    pub fn open(dir: &Path) -> Option<Self> {
        let mut found: Vec<(PathBuf, u32, u32)> = Vec::new();
        for name in ["me.wav", "them.wav"] {
            let path = dir.join(name);
            let Ok(reader) = hound::WavReader::open(&path) else { continue };
            let spec = reader.spec();
            if spec.channels == 1 && spec.bits_per_sample == 16 && spec.sample_format == hound::SampleFormat::Int && reader.duration() > 0 {
                found.push((path, spec.sample_rate, reader.duration()));
            }
        }
        // Murmur writes both at one rate. If they ever differ, play the longer one alone
        // rather than one of them at the wrong speed.
        let rate = found.iter().max_by_key(|f| f.2)?.1;
        found.retain(|f| f.1 == rate);
        let frames = found.iter().map(|f| f.2).max()?;
        Some(Self { sources: found.into_iter().map(|f| f.0).collect(), rate, frames })
    }

    pub fn duration_ms(&self) -> u64 {
        self.frames as u64 * 1000 / self.rate.max(1) as u64
    }

    /// Size of the whole mixed file in bytes.
    pub fn len(&self) -> u64 {
        HEADER_LEN + self.frames as u64 * 2
    }

    /// Bytes `start..=end` of the mixed file (`end` is clamped to the file).
    pub fn read(&self, start: u64, end: u64) -> io::Result<Vec<u8>> {
        let end = end.min(self.len() - 1);
        if start > end {
            return Ok(Vec::new());
        }
        let mut out = Vec::with_capacity((end + 1 - start) as usize);
        if start < HEADER_LEN {
            out.extend_from_slice(&wav_header(self.rate, self.frames)[start as usize..(end + 1).min(HEADER_LEN) as usize]);
        }
        if end >= HEADER_LEN {
            // Byte offsets into the sample data; a range may start or end mid-sample.
            let from = start.max(HEADER_LEN) - HEADER_LEN;
            let to = end + 1 - HEADER_LEN;
            let first = (from / 2) as u32;
            let samples = self.mixed(first, to.div_ceil(2) as u32)?;
            let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
            let skip = (from - first as u64 * 2) as usize;
            out.extend_from_slice(&bytes[skip..skip + (to - from) as usize]);
        }
        Ok(out)
    }

    /// The whole mix as a WAV file, a minute at a time so a long meeting needs little memory.
    pub fn write_wav(&self, out: &mut impl io::Write) -> io::Result<()> {
        out.write_all(&wav_header(self.rate, self.frames))?;
        let step = self.rate.max(1) * 60;
        let mut first = 0;
        while first < self.frames {
            let last = (first + step).min(self.frames);
            let bytes: Vec<u8> = self.mixed(first, last)?.iter().flat_map(|s| s.to_le_bytes()).collect();
            out.write_all(&bytes)?;
            first = last;
        }
        out.flush()
    }

    /// Frames `first..last`, both recordings summed. A shorter recording is silence at its end.
    fn mixed(&self, first: u32, last: u32) -> io::Result<Vec<i16>> {
        let mut acc = vec![0i32; last.saturating_sub(first) as usize];
        for path in &self.sources {
            let mut reader = hound::WavReader::open(path).map_err(io::Error::other)?;
            if first >= reader.duration() {
                continue;
            }
            reader.seek(first)?;
            for (slot, sample) in acc.iter_mut().zip(reader.samples::<i16>()) {
                *slot += sample.map_err(io::Error::other)? as i32;
            }
        }
        Ok(acc.into_iter().map(clip).collect())
    }
}

/// Two voices at once can add up past full scale; hold them at the limit instead of wrapping.
fn clip(sum: i32) -> i16 {
    sum.clamp(i16::MIN as i32, i16::MAX as i32) as i16
}

/// The 44-byte header of a mono 16-bit PCM WAV with `frames` samples.
fn wav_header(rate: u32, frames: u32) -> [u8; 44] {
    let data = frames * 2;
    let mut h = [0u8; 44];
    h[0..4].copy_from_slice(b"RIFF");
    h[4..8].copy_from_slice(&(36 + data).to_le_bytes());
    h[8..12].copy_from_slice(b"WAVE");
    h[12..16].copy_from_slice(b"fmt ");
    h[16..20].copy_from_slice(&16u32.to_le_bytes());
    h[20..22].copy_from_slice(&1u16.to_le_bytes()); // PCM
    h[22..24].copy_from_slice(&1u16.to_le_bytes()); // mono
    h[24..28].copy_from_slice(&rate.to_le_bytes());
    h[28..32].copy_from_slice(&(rate * 2).to_le_bytes());
    h[32..34].copy_from_slice(&2u16.to_le_bytes());
    h[34..36].copy_from_slice(&16u16.to_le_bytes());
    h[36..40].copy_from_slice(b"data");
    h[40..44].copy_from_slice(&data.to_le_bytes());
    h
}

/// The byte range asked for in a `Range` header, as `(start, end)` inclusive. `Ok(None)`:
/// no (usable) header, send from the start. `Err`: the range is past the end.
pub fn parse_range(value: Option<&str>, len: u64) -> Result<Option<(u64, u64)>, ()> {
    let Some(spec) = value.and_then(|v| v.trim().strip_prefix("bytes=")) else { return Ok(None) };
    // Several ranges at once: answer the first, which players are fine with.
    let first = spec.split(',').next().unwrap_or("").trim();
    let Some((a, b)) = first.split_once('-') else { return Ok(None) };
    let (a, b) = (a.trim(), b.trim());
    let range = if a.is_empty() {
        // "-500": the last 500 bytes.
        let Ok(n) = b.parse::<u64>() else { return Ok(None) };
        if n == 0 || len == 0 {
            return Err(());
        }
        (len.saturating_sub(n), len - 1)
    } else {
        let Ok(start) = a.parse::<u64>() else { return Ok(None) };
        let end = if b.is_empty() {
            u64::MAX
        } else {
            match b.parse::<u64>() {
                Ok(end) if end >= start => end,
                _ => return Ok(None),
            }
        };
        if start >= len {
            return Err(());
        }
        (start, end.min(len - 1))
    };
    Ok(Some(range))
}

/// "/15" → 15. Anything else (other characters, extra path parts) is refused.
fn meeting_id(path: &str) -> Option<i64> {
    let digits = path.strip_prefix('/')?.trim_end_matches('/');
    if digits.is_empty() || digits.len() > 18 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok().filter(|id| *id > 0)
}

/// The meeting's recordings, when it exists and isn't being recorded right now.
pub fn open_meeting(core: &crate::Core, id: i64) -> Option<Mix> {
    // Also confirms the meeting exists: the folder for an unknown id is never looked at.
    core.store.audio_dir(id).ok()?;
    let status = core.meetings.status();
    if status.meeting_id == Some(id) && status.state != "idle" && status.state != "finishing" {
        return None;
    }
    let settings = core.settings.lock().clone();
    Mix::open(&crate::meeting::meeting_dir(&core.store, &settings, &core.data_dir, id))
}

fn empty(status: StatusCode) -> Response<Vec<u8>> {
    Response::builder().status(status).body(Vec::new()).expect("valid response")
}

fn serve(app: &AppHandle, request: &Request<Vec<u8>>) -> Response<Vec<u8>> {
    let Some(id) = meeting_id(request.uri().path()) else { return empty(StatusCode::NOT_FOUND) };
    let Some(core) = app.try_state::<Arc<crate::Core>>() else { return empty(StatusCode::SERVICE_UNAVAILABLE) };
    let Some(mix) = open_meeting(&core, id) else { return empty(StatusCode::NOT_FOUND) };
    let len = mix.len();
    let asked = request.headers().get(header::RANGE).and_then(|v| v.to_str().ok());
    let (start, end) = match parse_range(asked, len) {
        Ok(range) => range.unwrap_or((0, len - 1)),
        Err(()) => {
            return Response::builder()
                .status(StatusCode::RANGE_NOT_SATISFIABLE)
                .header(header::CONTENT_RANGE, format!("bytes */{len}"))
                .body(Vec::new())
                .expect("valid response")
        }
    };
    let end = end.min(start + MAX_CHUNK - 1);
    let body = match mix.read(start, end) {
        Ok(body) => body,
        Err(e) => {
            eprintln!("meeting {id}: couldn't read the recording: {e}");
            return empty(StatusCode::INTERNAL_SERVER_ERROR);
        }
    };
    let whole = start == 0 && end == len - 1 && asked.is_none();
    let mut response = Response::builder()
        .status(if whole { StatusCode::OK } else { StatusCode::PARTIAL_CONTENT })
        .header(header::CONTENT_TYPE, "audio/wav")
        .header(header::ACCEPT_RANGES, "bytes")
        .header(header::CONTENT_LENGTH, body.len().to_string())
        .header(header::CACHE_CONTROL, "no-cache");
    if !whole {
        response = response.header(header::CONTENT_RANGE, format!("bytes {start}-{end}/{len}"));
    }
    response.body(body).expect("valid response")
}

/// The `murmur-audio` scheme handler, registered in `lib.rs`.
pub fn handle(ctx: UriSchemeContext<'_, Wry>, request: Request<Vec<u8>>, responder: UriSchemeResponder) {
    // Only the main window plays meetings.
    if ctx.webview_label() != "main" {
        responder.respond(empty(StatusCode::FORBIDDEN));
        return;
    }
    let app = ctx.app_handle().clone();
    // Reading and mixing touches the disk; keep it off the webview's thread.
    tauri::async_runtime::spawn_blocking(move || responder.respond(serve(&app, &request)));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct TempDir(PathBuf);
    impl Drop for TempDir {
        fn drop(&mut self) {
            for name in ["me.wav", "them.wav"] {
                let _ = std::fs::remove_file(self.0.join(name));
            }
            let _ = std::fs::remove_dir(&self.0);
        }
    }

    fn temp_dir() -> TempDir {
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
        let dir = std::env::temp_dir().join(format!("murmur-mix-{}-{nanos}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        TempDir(dir)
    }

    fn write(path: &Path, rate: u32, samples: &[i16]) {
        let spec = hound::WavSpec { channels: 1, sample_rate: rate, bits_per_sample: 16, sample_format: hound::SampleFormat::Int };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for s in samples {
            w.write_sample(*s).unwrap();
        }
        w.finalize().unwrap();
    }

    fn decode(bytes: Vec<u8>) -> (hound::WavSpec, Vec<i16>) {
        let mut r = hound::WavReader::new(io::Cursor::new(bytes)).unwrap();
        (r.spec(), r.samples::<i16>().map(Result::unwrap).collect())
    }

    #[test]
    fn writes_the_whole_mix_as_a_file() {
        let dir = temp_dir();
        write(&dir.0.join("me.wav"), 16000, &vec![3; 100_000]);
        write(&dir.0.join("them.wav"), 16000, &vec![4; 50_000]);
        let mix = Mix::open(&dir.0).unwrap();
        let mut file = Vec::new();
        mix.write_wav(&mut file).unwrap();
        assert_eq!(file, mix.read(0, mix.len() - 1).unwrap());
        let (_, samples) = decode(file);
        assert_eq!((samples.len(), samples[0], samples[99_999]), (100_000, 7, 3));
    }

    #[test]
    fn mixes_both_recordings_with_clipping() {
        let dir = temp_dir();
        write(&dir.0.join("me.wav"), 16000, &[1000, 30000, -30000, 5, 7]);
        write(&dir.0.join("them.wav"), 16000, &[-1000, 10000, -10000]);
        let mix = Mix::open(&dir.0).unwrap();
        assert_eq!(mix.len(), 44 + 10);
        let whole = mix.read(0, u64::MAX).unwrap();
        let (spec, samples) = decode(whole.clone());
        assert_eq!((spec.channels, spec.sample_rate, spec.bits_per_sample), (1, 16000, 16));
        // Summed, held at full scale, and the longer recording carries on alone.
        assert_eq!(samples, vec![0, i16::MAX, i16::MIN, 5, 7]);
        // Any range, even one starting or ending mid-sample or inside the header, is the same bytes.
        for (a, b) in [(0, 10), (43, 44), (45, 50), (47, 53), (44, 53), (20, 47)] {
            assert_eq!(mix.read(a, b).unwrap(), whole[a as usize..=b as usize], "{a}-{b}");
        }
    }

    #[test]
    fn plays_one_recording_or_none() {
        let dir = temp_dir();
        assert!(Mix::open(&dir.0).is_none());
        write(&dir.0.join("them.wav"), 16000, &vec![100; 16000]);
        let mix = Mix::open(&dir.0).unwrap();
        assert_eq!(mix.duration_ms(), 1000);
        assert_eq!(decode(mix.read(0, u64::MAX).unwrap()).1, vec![100; 16000]);
        // A recording at another rate is left out rather than played at the wrong speed.
        write(&dir.0.join("me.wav"), 48000, &[5; 10]);
        assert_eq!(decode(Mix::open(&dir.0).unwrap().read(0, u64::MAX).unwrap()).1, vec![100; 16000]);
    }

    #[test]
    fn ranges() {
        assert_eq!(parse_range(None, 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=0-"), 100), Ok(Some((0, 99))));
        assert_eq!(parse_range(Some("bytes=10-19"), 100), Ok(Some((10, 19))));
        assert_eq!(parse_range(Some("bytes=90-500"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=-10"), 100), Ok(Some((90, 99))));
        assert_eq!(parse_range(Some("bytes=5-9, 20-30"), 100), Ok(Some((5, 9))));
        assert_eq!(parse_range(Some("bytes=100-"), 100), Err(()));
        assert_eq!(parse_range(Some("bytes=-0"), 100), Err(()));
        // Nonsense is ignored, as HTTP says.
        assert_eq!(parse_range(Some("bytes=9-3"), 100), Ok(None));
        assert_eq!(parse_range(Some("items=1-2"), 100), Ok(None));
        assert_eq!(parse_range(Some("bytes=x-"), 100), Ok(None));
    }

    #[test]
    fn only_plain_ids_are_accepted() {
        assert_eq!(meeting_id("/15"), Some(15));
        assert_eq!(meeting_id("/15/"), Some(15));
        for bad in ["/", "/0", "/-1", "/15/me.wav", "/..%2F..%2Fsecret", "/1e3", "/ 15", "15", "/99999999999999999999"] {
            assert_eq!(meeting_id(bad), None, "{bad}");
        }
    }
}
