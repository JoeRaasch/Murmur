//! Transcribing from a link: a YouTube video or any other page yt-dlp knows.
//! yt-dlp (an on-demand component, see components.rs) downloads the sound
//! only into a folder inside the new meeting's folder; from there the file
//! goes through the same steps as a dropped file (import.rs), and the
//! download is deleted as soon as its sound is in them.wav.
//!
//! yt-dlp runs hidden, in its own job object (it's a PyInstaller bundle that
//! runs as two processes, and may start ffmpeg), with the URL as one argument
//! after `--`, no shell, no config files, plugins, cache or cookies.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use anyhow::{anyhow, bail, Context, Result};
use parking_lot::Mutex;
use reqwest::Url;
use serde::Deserialize;

use crate::child::Tree;
use crate::settings::Settings;

/// The start of the error when yt-dlp or ffmpeg isn't installed; the UI then
/// offers to download them (the user starts that).
pub const LINK_TOOLS_MISSING: &str = "Transcribing a link needs the link reader";

/// The folder inside the meeting's folder that the download goes into.
pub const DOWNLOAD_FOLDER: &str = "download";

/// Longest link accepted.
const MAX_URL: usize = 2048;
/// Longest title kept from the page.
const MAX_TITLE: usize = 200;
/// Marks Murmur's own lines in yt-dlp's output.
const INFO: &str = "murmur-info ";
const PROGRESS: &str = "murmur-progress ";

/// A literal address that is this PC or the local network: loopback,
/// unspecified, link-local, private and shared (CGNAT) ranges, IPv6 unique
/// local, and IPv4 addresses written as IPv6 (::ffff:127.0.0.1).
fn is_local_address(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(v4) => {
            let [a, b, ..] = v4.octets();
            v4.is_loopback()
                || v4.is_unspecified()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || a == 0
                || (a == 100 && (64..128).contains(&b))
        }
        IpAddr::V6(v6) => {
            let first = v6.segments()[0];
            v6.is_loopback()
                || v6.is_unspecified()
                || (first & 0xffc0) == 0xfe80
                || (first & 0xfe00) == 0xfc00
                || (first & 0xffc0) == 0xfec0
        }
    }
}

/// Checks a pasted link: a web address (http or https) with a host, no
/// user name or password in it, and not this PC (Murmur's own engines
/// listen there) or a literal local/private address. Host names are not
/// resolved here; yt-dlp resolves them. Returns it tidied up.
pub fn check_url(text: &str) -> Result<Url> {
    let text = text.trim();
    if text.is_empty() {
        bail!("Paste a link to a video first");
    }
    if text.len() > MAX_URL || text.chars().any(|c| c.is_whitespace() || c.is_control()) {
        bail!("That doesn't look like a single link");
    }
    let url = Url::parse(text).map_err(|_| anyhow!("That isn't a web link. Copy the address from the browser, starting with https://"))?;
    if !matches!(url.scheme(), "http" | "https") {
        bail!("Only web links (https://…) can be transcribed");
    }
    let host = url.host_str().unwrap_or("").trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() {
        bail!("That link has no website in it");
    }
    if !url.username().is_empty() || url.password().is_some() {
        bail!("Links with a user name or password in them aren't supported");
    }
    // The URL parser has already turned 127.1, 2130706433 and 0x7f000001 into 127.0.0.1.
    let literal = host.trim_start_matches('[').trim_end_matches(']').parse::<IpAddr>().ok();
    if host == "localhost" || host.ends_with(".localhost") || literal.is_some_and(|ip| ip.to_canonical().is_loopback() || ip.is_unspecified()) {
        bail!("That link points at this PC");
    }
    if literal.is_some_and(is_local_address) {
        bail!("That link points at a local network address. Only links to websites can be transcribed");
    }
    Ok(url)
}

/// The website's name for a link, without "www.": "youtube.com".
pub fn site(url: &Url) -> String {
    let host = url.host_str().unwrap_or("").to_ascii_lowercase();
    host.strip_prefix("www.").or_else(|| host.strip_prefix("m.")).unwrap_or(&host).to_string()
}

/// yt-dlp's arguments: the sound only (the best audio-only format, else the
/// smallest-effort "best"), saved as `audio.<ext>` in `folder`, with Murmur's
/// own progress and info lines on stdout. User config files, plugins, the
/// cache and live streams are all off, and the link comes after `--`, so it
/// can never be read as an option.
pub fn ytdlp_args(url: &Url, folder: &Path, ffmpeg: Option<&Path>) -> Vec<OsString> {
    let mut args: Vec<OsString> = [
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-cache-dir",
        "--no-update",
        "--no-playlist",
        "--playlist-items",
        "1",
        "--no-mtime",
        "--newline",
        "--color",
        "never",
        "--encoding",
        "utf-8",
        "--retries",
        "3",
        "--fragment-retries",
        "3",
        "--socket-timeout",
        "30",
        "--max-filesize",
        "4G",
        "--match-filters",
        "!is_live",
        "-f",
        "bestaudio/best",
        "--progress",
        "--progress-template",
        "download:murmur-progress %(progress.downloaded_bytes)s %(progress.total_bytes)s %(progress.total_bytes_estimate)s",
        "--print",
        "before_dl:murmur-info %(.{title,webpage_url,duration,is_live})j",
        "--no-simulate",
        "-o",
        "audio.%(ext)s",
    ]
    .iter()
    .map(OsString::from)
    .collect();
    // Folders go through -P, which yt-dlp never reads as a template (a "%" in
    // the Recordings folder's name stays a "%").
    let mut home = OsString::from("home:");
    home.push(folder.as_os_str());
    let mut temp = OsString::from("temp:");
    temp.push(folder.as_os_str());
    args.extend([OsString::from("-P"), home, OsString::from("-P"), temp]);
    if let Some(ffmpeg) = ffmpeg {
        args.extend([OsString::from("--ffmpeg-location"), ffmpeg.as_os_str().to_owned()]);
    }
    args.extend([OsString::from("--"), OsString::from(url.as_str())]);
    args
}

/// What yt-dlp said about the video before downloading it.
#[derive(Debug, Default, Clone, Deserialize, PartialEq)]
pub struct Info {
    pub title: Option<String>,
    pub webpage_url: Option<String>,
    pub duration: Option<f64>,
    pub is_live: Option<bool>,
}

impl Info {
    /// The title to give the meeting: one line, not too long.
    pub fn clean_title(&self) -> Option<String> {
        let flat = self.title.as_deref()?.split_whitespace().collect::<Vec<_>>().join(" ");
        if flat.is_empty() {
            return None;
        }
        Some(if flat.chars().count() > MAX_TITLE { flat.chars().take(MAX_TITLE - 1).collect::<String>() + "…" } else { flat })
    }
}

#[derive(Debug, PartialEq)]
pub enum Line {
    Info(Info),
    /// How far along the download is, 0–1; None when the size isn't known.
    Progress(Option<f32>),
}

/// Reads one of Murmur's own lines from yt-dlp's output; None for anything else.
pub fn parse_line(line: &str) -> Option<Line> {
    let line = line.trim_end();
    if let Some(json) = line.strip_prefix(INFO) {
        return serde_json::from_str(json).ok().map(Line::Info);
    }
    let mut fields = line.strip_prefix(PROGRESS)?.split_whitespace();
    let number = |s: Option<&str>| s.and_then(|s| s.parse::<f64>().ok()).filter(|n| n.is_finite() && *n >= 0.0);
    let done = number(fields.next())?;
    let (total, estimate) = (number(fields.next()), number(fields.next()));
    let size = total.or(estimate).filter(|n| *n > 0.0);
    Some(Line::Progress(size.map(|size| (done / size).min(1.0) as f32)))
}

/// Turns yt-dlp's error output into one plain sentence. `outdated`: the
/// installed yt-dlp isn't the version this Murmur pins.
pub fn explain(tail: &[String], outdated: bool) -> String {
    let errors: Vec<&str> = tail.iter().map(|l| l.trim()).filter(|l| l.starts_with("ERROR:")).collect();
    let all = if errors.is_empty() { tail.join("\n") } else { errors.join("\n") };
    let has = |words: &[&str]| words.iter().any(|w| all.to_ascii_lowercase().contains(&w.to_ascii_lowercase()));
    let update = if outdated {
        " Murmur has a newer link reader: update it in Settings → Components."
    } else {
        " Sites change often; if this keeps happening, a newer version of Murmur usually fixes it."
    };

    if has(&["getaddrinfo", "Failed to resolve", "Name or service not known", "No address associated", "Network is unreachable", "Errno 11001", "Errno 11002", "WinError 10051", "WinError 10065", "Connection refused", "WinError 10061"]) {
        return "Couldn't reach the site. Check your internet connection and try again.".into();
    }
    if has(&["timed out", "WinError 10060"]) {
        return "The site took too long to answer. Check your internet connection and try again.".into();
    }
    if has(&["Private video"]) {
        return "This video is private. Murmur doesn't sign in to sites, so it can only transcribe public videos.".into();
    }
    if has(&["confirm your age", "age-restricted", "age restricted", "inappropriate for some users"]) {
        return "This video is age-restricted, and Murmur doesn't sign in to sites.".into();
    }
    if has(&["members-only", "Join this channel", "available to this channel's members"]) {
        return "This video is for channel members only.".into();
    }
    if has(&["not a bot"]) {
        return "YouTube asked Murmur to prove it isn't a bot. Wait a while and try again.".into();
    }
    if has(&["Premieres in", "live event will begin", "This live event", "is_upcoming"]) {
        return "This video hasn't started yet.".into();
    }
    if has(&["available in your country", "geo restrict", "geo-restrict", "blocked it in your country"]) {
        return "This video isn't available in your country.".into();
    }
    if has(&["Video unavailable", "is unavailable", "has been removed", "is not available", "HTTP Error 404", "does not exist", "no longer available", "terminated"]) {
        return "This video isn't available. It may have been removed, or the link is wrong.".into();
    }
    if has(&["Sign in", "login required", "logged-in", "--cookies"]) {
        return "This video needs a sign-in, and Murmur doesn't sign in to sites.".into();
    }
    if has(&["Unsupported URL"]) {
        return "Murmur can't get the sound from this page. Try a link to the video itself, or download the file and drop it here.".into();
    }
    if has(&["max-filesize", "larger than max"]) {
        return "This video is too big to download (over 4 GB).".into();
    }
    if has(&["Requested format is not available", "No video formats found", "no suitable formats"]) {
        return format!("Couldn't find any sound to download on this page.{update}");
    }
    if has(&["HTTP Error 403", "Forbidden", "nsig", "Signature extraction failed", "Unable to extract", "Some formats may be missing"]) {
        return format!("The site wouldn't hand over the sound.{update}");
    }
    let last = errors
        .last()
        .copied()
        .or_else(|| tail.iter().rev().map(|l| l.trim()).find(|l| !l.is_empty()))
        .map(strip_prefixes);
    match last {
        Some(line) if !line.is_empty() => format!("The link reader couldn't get this video: {line}.{update}"),
        _ => format!("The link reader couldn't get this video.{update}"),
    }
}

/// "ERROR: [youtube] abc123: Video unavailable" → "Video unavailable".
fn strip_prefixes(line: &str) -> &str {
    let mut rest = line.strip_prefix("ERROR:").unwrap_or(line).trim();
    if rest.starts_with('[') {
        if let Some(end) = rest.find(']') {
            rest = rest[end + 1..].trim();
            // The video id, when there is one.
            if let Some((id, after)) = rest.split_once(": ") {
                if !id.contains(' ') {
                    rest = after.trim();
                }
            }
        }
    }
    rest.trim_end_matches('.')
}

/// The yt-dlp to use, if one is set up and allowed to run.
pub fn ytdlp_exe(settings: &Settings) -> Result<Option<PathBuf>> {
    let path = settings.link_reader_path.trim();
    if path.is_empty() || !Path::new(path).is_file() {
        return Ok(None);
    }
    crate::components::may_run(path)?;
    Ok(Some(PathBuf::from(path)))
}

/// The file yt-dlp left in `folder` (anything but its unfinished pieces).
fn downloaded_file(folder: &Path) -> Option<PathBuf> {
    std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| e.path())
        .filter(|p| {
            let name = p.file_name().unwrap_or_default().to_string_lossy().to_ascii_lowercase();
            name.starts_with("audio.") && ![".part", ".ytdl", ".temp", ".tmp"].iter().any(|x| name.ends_with(x)) && !name.contains(".part-")
        })
        .max_by_key(|p| std::fs::metadata(p).map(|m| m.len()).unwrap_or(0))
}

/// Downloads the sound of `url` into `folder` and returns the file. `on_info`
/// gets the title (before the download starts), `on_progress` how far along
/// it is. The running yt-dlp sits in `slot`, so a cancel can end it.
pub fn download(
    exe: &Path,
    url: &Url,
    folder: &Path,
    ffmpeg: Option<&Path>,
    cancelled: &AtomicBool,
    slot: &Mutex<Option<Tree>>,
    mut on_info: impl FnMut(&Info),
    mut on_progress: impl FnMut(Option<f32>),
) -> Result<(PathBuf, Info)> {
    let mut tree = crate::child::spawn_tree(exe, ytdlp_args(url, folder, ffmpeg))?;
    let stdout = tree.child.stdout.take().ok_or_else(|| anyhow!("the link reader gave no output"))?;
    let stderr = tree.child.stderr.take().ok_or_else(|| anyhow!("the link reader gave no output"))?;
    *slot.lock() = Some(tree);
    // A cancel that came in before the slot was filled.
    if cancelled.load(Ordering::SeqCst) {
        if let Some(t) = slot.lock().as_mut() {
            t.kill();
        }
    }

    // Errors and warnings arrive on stderr; the last lines explain a failure.
    let tail = Arc::new(Mutex::new(VecDeque::<String>::new()));
    let log = {
        let tail = tail.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stderr).split(b'\n').map_while(|l| l.ok()) {
                let line = String::from_utf8_lossy(&line).trim_end().to_string();
                let mut tail = tail.lock();
                tail.push_back(line);
                if tail.len() > 20 {
                    tail.pop_front();
                }
            }
        })
    };

    let mut info = Info::default();
    let mut skipped = false;
    for line in BufReader::new(stdout).split(b'\n').map_while(|l| l.ok()) {
        let line = String::from_utf8_lossy(&line).to_string();
        match parse_line(&line) {
            Some(Line::Info(i)) => {
                info = i;
                on_info(&info);
            }
            Some(Line::Progress(fraction)) => on_progress(fraction),
            None if line.contains("does not pass filter") || line.contains("File is larger than max-filesize") => {
                skipped = true;
                tail.lock().push_back(format!("ERROR: {}", line.trim()));
            }
            None => {}
        }
    }
    let mut tree = slot.lock().take();
    let status = tree.as_mut().map(|t| t.child.wait());
    let _ = log.join();
    drop(tree);
    if cancelled.load(Ordering::SeqCst) {
        bail!("cancelled");
    }
    let tail: Vec<String> = tail.lock().iter().cloned().collect();
    let outdated = crate::components::link_reader_outdated(&exe.to_string_lossy());
    match status {
        Some(Ok(s)) if s.success() => {}
        Some(Ok(_)) => bail!("{}", explain(&tail, outdated)),
        Some(Err(e)) => return Err(e).context("waiting for the link reader"),
        None => bail!("the link reader stopped unexpectedly"),
    }
    if info.is_live == Some(true) {
        bail!("This is a live stream. Murmur can transcribe it once the stream has ended.");
    }
    if skipped {
        bail!("{}", explain(&tail, outdated));
    }
    let file = downloaded_file(folder).ok_or_else(|| anyhow!("The link reader finished but didn't save any sound"))?;
    Ok((file, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn takes_only_web_links() {
        let ok = check_url("  https://www.youtube.com/watch?v=jNQXAC9IVRw&t=4s ").unwrap();
        assert_eq!(ok.as_str(), "https://www.youtube.com/watch?v=jNQXAC9IVRw&t=4s");
        assert!(check_url("http://youtu.be/jNQXAC9IVRw").is_ok());
        assert!(check_url("https://vimeo.com/76979871").is_ok());
        // Public literal addresses are fine; local and private ones are not.
        assert!(check_url("http://93.184.215.14/talk.mp4").is_ok());
        assert!(check_url("http://[2606:2800:21f:cb07:6820:80da:af6b:8b2c]/talk.mp4").is_ok());

        for bad in [
            "",
            "   ",
            "youtube.com/watch?v=x",
            "www.youtube.com/watch?v=x",
            "-o evil.exe",
            "--exec calc",
            "file:///C:/Windows/win.ini",
            "ftp://example.com/a.mp3",
            "javascript:alert(1)",
            "https://",
            "https://example.com/a b",
            "https://example.com/a\nb",
            "https://user:pass@example.com/v",
            "https://user@example.com/v",
            "http://localhost:8080/inference",
            "http://127.0.0.1:5000/",
            "http://[::1]/x",
            "http://0.0.0.0/x",
            "http://foo.localhost/x",
            "http://192.168.1.20/talk.mp4",
            "http://10.0.0.5/x",
            "http://172.16.3.4/x",
            "http://169.254.169.254/latest/meta-data",
            "http://100.64.0.1/x",
            "http://127.1/x",
            "http://2130706433/x",
            "http://0x7f000001/x",
            "http://[::ffff:127.0.0.1]/x",
            "http://[::ffff:192.168.0.1]/x",
            "http://[::ffff:7f00:1]/x",
            "http://[fe80::1]/x",
            "http://[fd12:3456::1]/x",
            "http://[::]/x",
        ] {
            assert!(check_url(bad).is_err(), "{bad:?} should be refused");
        }
        assert!(check_url(&format!("https://example.com/{}", "a".repeat(3000))).is_err());
    }

    #[test]
    fn names_the_site() {
        assert_eq!(site(&check_url("https://www.youtube.com/watch?v=x").unwrap()), "youtube.com");
        assert_eq!(site(&check_url("https://m.youtube.com/watch?v=x").unwrap()), "youtube.com");
        assert_eq!(site(&check_url("https://Vimeo.com/1").unwrap()), "vimeo.com");
    }

    #[test]
    fn link_is_one_argument_after_the_options() {
        let url = check_url("https://example.com/watch?v=1&list=2").unwrap();
        let folder = Path::new(r"D:\Recordings\meetings\5-x 100%\download");
        let args = ytdlp_args(&url, folder, Some(Path::new(r"C:\ff\ffmpeg.exe")));
        let dashes = args.iter().position(|a| a == "--").unwrap();
        assert_eq!(dashes, args.len() - 2);
        assert_eq!(args.last().unwrap(), "https://example.com/watch?v=1&list=2");
        // Folders are paths, never output templates.
        assert!(args.iter().any(|a| a == r"home:D:\Recordings\meetings\5-x 100%\download"));
        assert!(args.iter().any(|a| a == r"temp:D:\Recordings\meetings\5-x 100%\download"));
        for flag in ["--ignore-config", "--no-plugin-dirs", "--no-cache-dir", "--no-playlist", "--no-simulate"] {
            assert!(args[..dashes].iter().any(|a| a == flag), "{flag}");
        }
        for pair in [["-f", "bestaudio/best"], ["-o", "audio.%(ext)s"], ["--ffmpeg-location", r"C:\ff\ffmpeg.exe"], ["--match-filters", "!is_live"]] {
            assert!(args.windows(2).any(|w| w[0] == pair[0] && w[1] == pair[1]), "{pair:?}");
        }
        // Nothing that signs in or runs commands.
        assert!(!args.iter().any(|a| a.to_string_lossy().contains("cookies") || a.to_string_lossy().starts_with("--exec")));
        let without = ytdlp_args(&url, folder, None);
        assert!(!without.iter().any(|a| a == "--ffmpeg-location"));
    }

    #[test]
    fn reads_progress_and_info() {
        assert_eq!(parse_line("murmur-progress 1024 252182 NA"), Some(Line::Progress(Some(1024.0 / 252182.0))));
        assert_eq!(parse_line("murmur-progress 252182 252182 NA\r"), Some(Line::Progress(Some(1.0))));
        // DASH pieces: only an estimate of the total.
        assert_eq!(parse_line("murmur-progress 500 NA 1000.0"), Some(Line::Progress(Some(0.5))));
        assert_eq!(parse_line("murmur-progress 500 NA NA"), Some(Line::Progress(None)));
        // An estimate that turned out low never goes past 100%.
        assert_eq!(parse_line("murmur-progress 1500 NA 1000"), Some(Line::Progress(Some(1.0))));
        assert_eq!(parse_line("murmur-progress NA NA NA"), None);
        assert_eq!(parse_line("murmur-progress 10 0 NA"), Some(Line::Progress(None)));
        assert_eq!(parse_line("[download] 12.0% of 3.4MiB"), None);
        assert_eq!(parse_line("WARNING: [youtube] No supported JavaScript runtime"), None);

        let info = parse_line(r#"murmur-info {"title": "Me at the zoo", "webpage_url": "https://www.youtube.com/watch?v=jNQXAC9IVRw", "duration": 19, "is_live": false}"#);
        let Some(Line::Info(info)) = info else { panic!("{info:?}") };
        assert_eq!(info.title.as_deref(), Some("Me at the zoo"));
        assert_eq!(info.duration, Some(19.0));
        assert_eq!(info.is_live, Some(false));
        let Some(Line::Info(info)) = parse_line(r#"murmur-info {"title": "東京の朝\n  ニュース", "webpage_url": null, "duration": null, "is_live": null}"#) else {
            panic!()
        };
        assert_eq!(info.clean_title().as_deref(), Some("東京の朝 ニュース"));
        assert_eq!(Info { title: Some("x".repeat(500)), ..Info::default() }.clean_title().unwrap().chars().count(), MAX_TITLE);
        assert_eq!(Info { title: Some("  ".into()), ..Info::default() }.clean_title(), None);
        assert_eq!(parse_line("murmur-info {broken"), None);
    }

    #[test]
    fn explains_failures_plainly() {
        let say = |lines: &[&str]| explain(&lines.iter().map(|s| s.to_string()).collect::<Vec<_>>(), false);
        assert!(say(&["ERROR: [youtube] abc: Private video. Sign in if you've been granted access to this video"]).starts_with("This video is private"));
        assert!(say(&["ERROR: [youtube] abc: Video unavailable. This video has been removed by the uploader"]).starts_with("This video isn't available"));
        // Real messages from yt-dlp 2026.08.19.
        assert!(say(&["ERROR: [youtube] aaaaaaaaaaa: This video is unavailable"]).starts_with("This video isn't available"));
        assert!(say(&["ERROR: [generic] v: Unable to download webpage: HTTPSConnection(host='x.invalid', port=443): Failed to resolve 'x.invalid' ([Errno 11001] getaddrinfo failed)"]).starts_with("Couldn't reach the site"));
        assert!(say(&["ERROR: [youtube] abc: Video unavailable. This video is no longer available because the YouTube account associated with this video has been terminated."]).starts_with("This video isn't available"));
        assert!(say(&["ERROR: [youtube] abc: Video unavailable. The uploader has not made this video available in your country"]).contains("your country"));
        assert!(say(&["ERROR: Unsupported URL: https://example.com/"]).starts_with("Murmur can't get the sound from this page"));
        assert!(say(&["ERROR: [generic] Unable to download webpage: <urlopen error [Errno 11001] getaddrinfo failed> (caused by URLError)"]).starts_with("Couldn't reach the site"));
        assert!(say(&["ERROR: [youtube] abc: Sign in to confirm your age. This video may be inappropriate for some users."]).contains("age-restricted"));
        assert!(say(&["ERROR: [youtube] abc: Sign in to confirm you’re not a bot."]).contains("bot"));
        assert!(say(&["ERROR: [youtube] abc: Join this channel to get access to members-only content"]).contains("members"));
        assert!(say(&["ERROR: [youtube] abc: This live event will begin in 3 hours."]).contains("hasn't started"));
        assert!(say(&["ERROR: Me at the zoo does not pass filter (!is_live), skipping .."]).len() > 10);
        assert!(say(&["ERROR: unable to download video data: HTTP Error 403: Forbidden"]).starts_with("The site wouldn't hand over the sound"));
        let odd = say(&["WARNING: something", "ERROR: [youtube] abc: Something new went wrong."]);
        assert!(odd.starts_with("The link reader couldn't get this video: Something new went wrong."), "{odd}");
        assert!(odd.contains("newer version of Murmur"));
        let outdated = explain(&["ERROR: HTTP Error 403: Forbidden".to_string()], true);
        assert!(outdated.contains("Settings → Components"), "{outdated}");
        assert_eq!(say(&[]), "The link reader couldn't get this video. Sites change often; if this keeps happening, a newer version of Murmur usually fixes it.");
    }

    #[test]
    fn finds_the_finished_download() {
        let dir = std::env::temp_dir().join(format!("murmur-link-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(downloaded_file(&dir), None);
        std::fs::write(dir.join("audio.webm.part"), b"xx").unwrap();
        std::fs::write(dir.join("audio.webm.ytdl"), b"xx").unwrap();
        assert_eq!(downloaded_file(&dir), None);
        std::fs::write(dir.join("audio.webm"), b"xxxx").unwrap();
        assert_eq!(downloaded_file(&dir), Some(dir.join("audio.webm")));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Cancelling ends yt-dlp and the second process it runs, quickly, and
    /// the download reports "cancelled". Needs a long video:
    /// MURMUR_YTDLP=… MURMUR_LONG_URL=https://… MURMUR_SCRATCH=D:\scratch
    /// cargo test --lib link::tests::cancel_ends_every_process -- --ignored --nocapture
    #[test]
    #[ignore]
    fn cancel_ends_every_process() {
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
        let exe = PathBuf::from(var("MURMUR_YTDLP"));
        let url = check_url(&var("MURMUR_LONG_URL")).unwrap();
        let folder = PathBuf::from(var("MURMUR_SCRATCH")).join(format!("link-cancel-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let running = || {
            let out = std::process::Command::new("tasklist").args(["/FI", "IMAGENAME eq yt-dlp.exe", "/NH"]).output().unwrap();
            String::from_utf8_lossy(&out.stdout).matches("yt-dlp.exe").count()
        };
        let cancelled = Arc::new(AtomicBool::new(false));
        let slot = Arc::new(Mutex::new(None));
        let started = std::time::Instant::now();
        let worker = {
            let (cancelled, slot, folder) = (cancelled.clone(), slot.clone(), folder.clone());
            std::thread::spawn(move || download(&exe, &url, &folder, None, &cancelled, &slot, |_| {}, |_| {}).map(|_| ()))
        };
        // Wait until the download itself is under way.
        while running() < 2 && started.elapsed().as_secs() < 30 {
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert_eq!(running(), 2, "yt-dlp runs as two processes");
        std::thread::sleep(std::time::Duration::from_secs(2));
        let asked = std::time::Instant::now();
        cancelled.store(true, Ordering::SeqCst);
        if let Some(t) = slot.lock().as_mut() {
            t.kill();
        }
        let result = worker.join().unwrap();
        println!("stopped {:?} after the cancel: {result:?}", asked.elapsed());
        assert!(result.unwrap_err().to_string().contains("cancelled"));
        assert!(asked.elapsed().as_secs() < 5);
        std::thread::sleep(std::time::Duration::from_millis(500));
        assert_eq!(running(), 0, "nothing left running");
        let _ = std::fs::remove_dir_all(&folder);
    }

    /// The whole thing for real: yt-dlp downloads a short public video, the
    /// pinned ffmpeg turns it into 16 kHz PCM, and a whisper-server you
    /// started transcribes it. Nothing touches Murmur's settings or database.
    ///
    /// MURMUR_YTDLP=…\yt-dlp.exe MURMUR_FFMPEG=…\ffmpeg.exe MURMUR_URL=https://…
    /// MURMUR_WHISPER=http://127.0.0.1:port (optional) MURMUR_SCRATCH=D:\scratch
    /// cargo test --lib link::tests::transcribes_a_real_link -- --ignored --nocapture
    #[test]
    #[ignore]
    fn transcribes_a_real_link() {
        use std::io::Read;
        let var = |k: &str| std::env::var(k).unwrap_or_else(|_| panic!("{k}"));
        let exe = PathBuf::from(var("MURMUR_YTDLP"));
        let ffmpeg = PathBuf::from(var("MURMUR_FFMPEG"));
        let url = check_url(&var("MURMUR_URL")).unwrap();
        let scratch = PathBuf::from(var("MURMUR_SCRATCH")).join(format!("link-test-{}", std::process::id()));
        let folder = scratch.join(DOWNLOAD_FOLDER);
        std::fs::create_dir_all(&folder).unwrap();

        let started = std::time::Instant::now();
        let mut fractions = Vec::new();
        let mut titles = Vec::new();
        let (file, info) = download(&exe, &url, &folder, Some(&ffmpeg), &AtomicBool::new(false), &Mutex::new(None), |i| titles.push(i.clean_title()), |f| fractions.push(f))
            .unwrap();
        println!("downloaded {} ({} bytes) in {:?}; title {:?}; {} progress lines, last {:?}", file.display(), std::fs::metadata(&file).unwrap().len(), started.elapsed(), info.clean_title(), fractions.len(), fractions.last());
        assert_eq!(titles.len(), 1);
        assert!(!fractions.is_empty() && fractions.last() == Some(&Some(1.0)));

        let mut child = crate::child::spawn_piped(&ffmpeg, crate::import::ffmpeg_args(&file)).unwrap();
        let mut pcm = Vec::new();
        child.stdout.take().unwrap().read_to_end(&mut pcm).unwrap();
        assert!(child.wait().unwrap().success());
        let samples: Vec<f32> = pcm.chunks_exact(2).map(|p| i16::from_le_bytes([p[0], p[1]]) as f32 / 32768.0).collect();
        let seconds = samples.len() as f64 / 16_000.0;
        println!("decoded {seconds:.1} s (page says {:?} s)", info.duration);
        if let Some(d) = info.duration {
            assert!((seconds - d).abs() < 2.0);
        }

        // Cut at pauses and transcribed piece by piece, as import.rs does, by
        // a whisper-server of the test's own (a free port, a secret path),
        // which stops when the test ends.
        if let (Ok(server), Ok(model), Ok(vad_model)) =
            (std::env::var("MURMUR_WHISPER_SERVER"), std::env::var("MURMUR_WHISPER_MODEL"), std::env::var("MURMUR_VAD"))
        {
            let whisper = crate::whisper::Whisper::new();
            whisper.start(&server, &model, &|_, _| {}).unwrap();
            let started = std::time::Instant::now();
            let mut vad = crate::vad::Vad::new(Path::new(&vad_model)).unwrap();
            let mut lines = Vec::new();
            for (i, block) in samples.chunks(16_000).enumerate() {
                vad.accept(block);
                if (i + 1) * 16_000 >= samples.len() {
                    vad.flush();
                }
                while let Some(seg) = vad.pop() {
                    if seg.samples.len() < crate::meeting::MIN_SEGMENT {
                        continue;
                    }
                    let heard = whisper.transcribe(crate::audio::encode_wav(&seg.samples).unwrap(), "auto", "").unwrap();
                    let text = crate::whisper::strip_name_tags(&crate::whisper::tidy(&heard.text));
                    if !text.is_empty() {
                        println!("  [{:>6.1} s] {text}", seg.start_sample as f64 / 16_000.0);
                        lines.push(text);
                    }
                }
            }
            whisper.stop();
            println!("transcribed {} lines in {:?}", lines.len(), started.elapsed());
            assert!(lines.iter().map(|l| l.split_whitespace().count()).sum::<usize>() > 5);
        }
        let _ = std::fs::remove_dir_all(&scratch);
    }
}
