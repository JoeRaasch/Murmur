//! Call detection: notices when another app starts using a microphone so Murmur
//! can offer to transcribe the call.
//!
//! A background thread polls every capture endpoint's WASAPI audio sessions and
//! tracks which processes hold an active one. A process is reported once it has
//! held the mic for a few seconds, and reported again as ended after it has let
//! go for a few seconds, so short blips (a notification sound test, a browser
//! permission probe) are ignored.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{channel, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::core::{Interface, GUID, HRESULT, PWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::Media::Audio::{
    eCapture, AudioSessionStateActive, IAudioSessionControl2, IAudioSessionManager2, IMMDevice,
    IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX, CLSCTX_ALL,
    COINIT_MULTITHREADED,
};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

/// How often the sessions are checked.
const POLL: Duration = Duration::from_millis(1500);
/// How long a process must hold the mic before it counts as a call.
const START_AFTER: Duration = Duration::from_secs(3);
/// How long a reported process must be off the mic before the call counts as over.
const END_AFTER: Duration = Duration::from_secs(5);

/// Executable stems (lower case) that hold a mic permanently or aren't apps.
const IGNORED: &[&str] = &[
    "nvidia broadcast",
    "nvidia broadcast ui",
    "nvbroadcast",
    "nvcontainer",
    "audiodg",
    "system",
    "svchost",
    "voicemeeter",
    "voicemeeterpro",
    "voicemeeter8",
    "voicemeeter8x64",
    "rtkauduservice64",
];

#[derive(Clone, Debug)]
pub enum CallEvent {
    Started { app: String, pid: u32 },
    Ended { pid: u32 },
}

/// Handle to the watcher thread; dropping it stops the thread.
pub struct CallWatch {
    enabled: Arc<AtomicBool>,
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
}

impl CallWatch {
    /// Starts a background thread. `own_pid` is Murmur's pid (always ignored).
    pub fn spawn(own_pid: u32, on_event: impl Fn(CallEvent) + Send + 'static) -> Self {
        let enabled = Arc::new(AtomicBool::new(true));
        let thread_enabled = enabled.clone();
        let (stop, stopped) = channel::<()>();
        let thread = std::thread::Builder::new()
            .name("callwatch".into())
            .spawn(move || {
                let _com = ComApartment::init();
                let mut sessions = Sessions::default();
                let mut tracker = Tracker::default();
                loop {
                    let result = catch_unwind(AssertUnwindSafe(|| {
                        let active = sessions.active(own_pid);
                        let events = tracker.update(
                            Instant::now(),
                            &active,
                            thread_enabled.load(Ordering::Relaxed),
                        );
                        for event in events {
                            on_event(event);
                        }
                    }));
                    if result.is_err() {
                        eprintln!("callwatch: poll panicked, continuing");
                    }
                    match stopped.recv_timeout(POLL) {
                        Err(RecvTimeoutError::Timeout) => {}
                        _ => break,
                    }
                }
            });
        let thread = match thread {
            Ok(handle) => Some(handle),
            Err(e) => {
                eprintln!("callwatch: failed to spawn thread: {e}");
                None
            }
        };
        Self { enabled, stop: Some(stop), thread }
    }

    /// Pauses/resumes reporting (e.g. while Murmur itself is recording or the setting is off).
    pub fn set_enabled(&self, enabled: bool) {
        self.enabled.store(enabled, Ordering::Relaxed);
    }
}

impl Drop for CallWatch {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// Keeps COM initialised (multithreaded) for the life of the watcher thread.
struct ComApartment(bool);

impl ComApartment {
    fn init() -> Self {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if hr.is_err() {
            eprintln!("callwatch: CoInitializeEx failed: {hr:?}");
        }
        Self(hr.is_ok())
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// Reads which processes hold an active capture session, caching COM objects
/// and process names between polls.
#[derive(Default)]
struct Sessions {
    enumerator: Option<IMMDeviceEnumerator>,
    /// Session managers by endpoint id; endpoints that vanish are dropped.
    managers: HashMap<String, IAudioSessionManager2>,
    /// Exe stem per pid, `None` when the process can't be opened.
    names: HashMap<u32, Option<String>>,
    last_error: Option<String>,
}

impl Sessions {
    /// Active capturing processes (pid → friendly app name), minus ignored ones.
    fn active(&mut self, own_pid: u32) -> HashMap<u32, String> {
        let pids = match self.active_pids() {
            Ok(pids) => {
                self.last_error = None;
                pids
            }
            Err(e) => {
                let message = e.to_string();
                if self.last_error.as_deref() != Some(message.as_str()) {
                    eprintln!("callwatch: {message}");
                }
                self.last_error = Some(message);
                // Rebuild everything next time: the audio service may have restarted.
                self.enumerator = None;
                self.managers.clear();
                return HashMap::new();
            }
        };
        self.names.retain(|pid, _| pids.contains(pid));
        let mut active = HashMap::new();
        for pid in pids {
            if pid == own_pid || pid == 0 || pid == 4 {
                continue;
            }
            let stem = self.names.entry(pid).or_insert_with(|| exe_stem(pid));
            let Some(stem) = stem else { continue };
            if IGNORED.contains(&stem.to_lowercase().as_str()) {
                continue;
            }
            active.insert(pid, friendly(stem));
        }
        active
    }

    fn active_pids(&mut self) -> windows::core::Result<HashSet<u32>> {
        if self.enumerator.is_none() {
            self.enumerator =
                Some(unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)? });
        }
        let Some(enumerator) = self.enumerator.as_ref() else {
            return Ok(HashSet::new());
        };
        let devices = unsafe { enumerator.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)? };
        let count = unsafe { devices.GetCount()? };

        let mut seen = HashSet::new();
        let mut pids = HashSet::new();
        for i in 0..count {
            let Ok(device) = (unsafe { devices.Item(i) }) else { continue };
            let Some(id) = device_id(&device) else { continue };
            seen.insert(id.clone());
            if !self.managers.contains_key(&id) {
                match unsafe { activate::<IAudioSessionManager2>(&device) } {
                    Ok(manager) => {
                        self.managers.insert(id.clone(), manager);
                    }
                    Err(e) => {
                        eprintln!("callwatch: can't open sessions for a capture device: {e}");
                        continue;
                    }
                }
            }
            let Some(manager) = self.managers.get(&id) else { continue };
            if collect_pids(manager, &mut pids).is_err() {
                // Stale manager (device reset); reopen it on the next poll.
                self.managers.remove(&id);
            }
        }
        self.managers.retain(|id, _| seen.contains(id));
        Ok(pids)
    }
}

/// Adds the pid of every active session on one endpoint.
fn collect_pids(manager: &IAudioSessionManager2, pids: &mut HashSet<u32>) -> windows::core::Result<()> {
    let sessions = unsafe { manager.GetSessionEnumerator()? };
    let count = unsafe { sessions.GetCount()? };
    for i in 0..count {
        let Ok(session) = (unsafe { sessions.GetSession(i) }) else { continue };
        if unsafe { session.GetState() } != Ok(AudioSessionStateActive) {
            continue;
        }
        let Ok(session) = session.cast::<IAudioSessionControl2>() else { continue };
        // S_OK means it's the system sounds session.
        if unsafe { session.IsSystemSoundsSession() } == HRESULT(0) {
            continue;
        }
        if let Ok(pid) = unsafe { session.GetProcessId() } {
            pids.insert(pid);
        }
    }
    Ok(())
}

/// `IMMDevice::Activate` called through the vtable. The `windows` crate only
/// exposes it with the `Win32_System_Com_StructuredStorage` and
/// `Win32_System_Variant` features; we pass no activation params, so we don't
/// need `PROPVARIANT`.
unsafe fn activate<T: Interface>(device: &IMMDevice) -> windows::core::Result<T> {
    type ActivateFn = unsafe extern "system" fn(
        *mut c_void,
        *const GUID,
        CLSCTX,
        *const c_void,
        *mut *mut c_void,
    ) -> HRESULT;
    let raw = device.as_raw();
    // Slot 3, after IUnknown's QueryInterface, AddRef and Release.
    let vtable = *(raw as *const *const usize);
    let activate: ActivateFn = std::mem::transmute(*vtable.add(3));
    let mut out = std::ptr::null_mut();
    activate(raw, &T::IID, CLSCTX_ALL, std::ptr::null(), &mut out).ok()?;
    if out.is_null() {
        return Err(windows::core::Error::empty());
    }
    Ok(T::from_raw(out))
}

fn device_id(device: &IMMDevice) -> Option<String> {
    unsafe {
        let id: PWSTR = device.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as *const c_void));
        text
    }
}

/// The process's executable name without extension, e.g. `"Zoom"`.
fn exe_stem(pid: u32) -> Option<String> {
    let path = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
        String::from_utf16_lossy(&buf[..len as usize])
    };
    std::path::Path::new(&path)
        .file_stem()
        .map(|s| s.to_string_lossy().to_string())
}

/// Friendly name for an exe stem: known call apps and browsers, otherwise the
/// stem capitalised.
fn friendly(stem: &str) -> String {
    let lower = stem.to_lowercase();
    let known = match lower.as_str() {
        "zoom" | "zoomwebviewhost" | "cpthost" => "Zoom",
        "ms-teams" | "teams" | "msteams" => "Teams",
        "discord" | "discordptb" | "discordcanary" => "Discord",
        "slack" => "Slack",
        "whatsapp" | "whatsapp.root" => "WhatsApp",
        "telegram" => "Telegram",
        "signal" => "Signal",
        "skype" | "skypeapp" | "skypehost" => "Skype",
        "webex" | "webexhost" | "ciscocollabhost" | "atmgr" => "Webex",
        "gotomeeting" | "g2mcomm" | "goto" => "GoTo Meeting",
        "ringcentral" => "RingCentral",
        "facetime" => "FaceTime",
        "phoneexperiencehost" | "phonelink" => "Phone Link",
        "chrome" => "Chrome",
        "msedge" => "Edge",
        "msedgewebview2" => "WebView2 app",
        "firefox" => "Firefox",
        "brave" => "Brave",
        "opera" | "opera_gx" => "Opera",
        "vivaldi" => "Vivaldi",
        "arc" => "Arc",
        "obs64" | "obs32" | "obs" => "OBS",
        "audacity" => "Audacity",
        "steam" | "steamwebhelper" => "Steam",
        _ => "",
    };
    if !known.is_empty() {
        return known.to_string();
    }
    let mut chars = stem.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
        None => String::new(),
    }
}

/// Per-pid debounce state.
struct Track {
    app: String,
    since: Instant,
    last_active: Instant,
    reported: bool,
}

/// Turns successive snapshots of active pids into Started/Ended events.
#[derive(Default)]
struct Tracker {
    tracks: HashMap<u32, Track>,
}

impl Tracker {
    /// Feeds one snapshot. While `enabled` is false (say, during a meeting)
    /// apps on the mic are marked as reported without an event, so a call
    /// that was already being recorded isn't offered again once the meeting
    /// ends. Ended still fires, so the UI never keeps a stale prompt.
    fn update(&mut self, now: Instant, active: &HashMap<u32, String>, enabled: bool) -> Vec<CallEvent> {
        let mut events = Vec::new();
        for (&pid, app) in active {
            let track = self.tracks.entry(pid).or_insert_with(|| Track {
                app: app.clone(),
                since: now,
                last_active: now,
                reported: false,
            });
            track.last_active = now;
            if !enabled {
                track.reported = true;
            } else if !track.reported && now.duration_since(track.since) >= START_AFTER {
                track.reported = true;
                events.push(CallEvent::Started { app: track.app.clone(), pid });
            }
        }
        self.tracks.retain(|&pid, track| {
            if active.contains_key(&pid) {
                return true;
            }
            if !track.reported {
                // Never reached the start threshold: the debounce restarts.
                return false;
            }
            if now.duration_since(track.last_active) >= END_AFTER {
                events.push(CallEvent::Ended { pid });
                return false;
            }
            true
        });
        events
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(pids: &[u32]) -> HashMap<u32, String> {
        pids.iter().map(|&p| (p, "Zoom".to_string())).collect()
    }

    fn at(t0: Instant, ms: u64) -> Instant {
        t0 + Duration::from_millis(ms)
    }

    #[test]
    fn starts_after_debounce_and_ends_after_grace() {
        let mut tr = Tracker::default();
        let t0 = Instant::now();
        assert!(tr.update(at(t0, 0), &snap(&[10]), true).is_empty());
        assert!(tr.update(at(t0, 1500), &snap(&[10]), true).is_empty());
        let ev = tr.update(at(t0, 3000), &snap(&[10]), true);
        assert!(matches!(ev.as_slice(), [CallEvent::Started { pid: 10, .. }]));
        assert!(tr.update(at(t0, 4500), &snap(&[10]), true).is_empty());
        assert!(tr.update(at(t0, 6000), &snap(&[]), true).is_empty());
        assert!(tr.update(at(t0, 9000), &snap(&[]), true).is_empty());
        let ev = tr.update(at(t0, 10500), &snap(&[]), true);
        assert!(matches!(ev.as_slice(), [CallEvent::Ended { pid: 10 }]));
    }

    #[test]
    fn short_blip_is_ignored() {
        let mut tr = Tracker::default();
        let t0 = Instant::now();
        tr.update(at(t0, 0), &snap(&[10]), true);
        tr.update(at(t0, 1500), &snap(&[]), true);
        // Back on the mic: the 3 s count starts again.
        assert!(tr.update(at(t0, 3000), &snap(&[10]), true).is_empty());
        assert!(tr.update(at(t0, 4500), &snap(&[10]), true).is_empty());
        assert_eq!(tr.update(at(t0, 6000), &snap(&[10]), true).len(), 1);
    }

    #[test]
    fn brief_gap_does_not_end_or_restart() {
        let mut tr = Tracker::default();
        let t0 = Instant::now();
        tr.update(at(t0, 0), &snap(&[10]), true);
        assert_eq!(tr.update(at(t0, 3000), &snap(&[10]), true).len(), 1);
        assert!(tr.update(at(t0, 4500), &snap(&[]), true).is_empty());
        assert!(tr.update(at(t0, 6000), &snap(&[10]), true).is_empty());
        assert!(tr.update(at(t0, 30000), &snap(&[10]), true).is_empty());
    }

    #[test]
    fn call_during_meeting_is_not_offered_afterwards() {
        let mut tr = Tracker::default();
        let t0 = Instant::now();
        tr.update(at(t0, 0), &snap(&[10]), false);
        assert!(tr.update(at(t0, 4500), &snap(&[10]), false).is_empty());
        // The meeting ends but the call goes on: no offer.
        assert!(tr.update(at(t0, 6000), &snap(&[10]), true).is_empty());
        tr.update(at(t0, 7500), &snap(&[]), false);
        let ev = tr.update(at(t0, 13000), &snap(&[]), false);
        assert!(matches!(ev.as_slice(), [CallEvent::Ended { pid: 10 }]));
        // A new call after that is offered as usual.
        tr.update(at(t0, 14000), &snap(&[11]), true);
        assert_eq!(tr.update(at(t0, 17000), &snap(&[11]), true).len(), 1);
    }

    #[test]
    fn friendly_names() {
        assert_eq!(friendly("Zoom"), "Zoom");
        assert_eq!(friendly("ms-teams"), "Teams");
        assert_eq!(friendly("msedge"), "Edge");
        assert_eq!(friendly("obs64"), "OBS");
        assert_eq!(friendly("myapp"), "Myapp");
    }
}
