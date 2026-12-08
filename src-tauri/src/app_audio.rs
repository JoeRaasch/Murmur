//! Recording one **App** (see GLOSSARY.md) as **Them**.
//!
//! Two jobs:
//! - Listing the Apps that are playing sound right now, grouped so that an App
//!   with several helper programs shows up once, under its friendly name.
//! - Recording one App with Windows process loopback, whatever output device it
//!   plays to (ADR 0001). The App's top-level process is targeted with its
//!   process tree included, so helper programs are heard too.
//!
//! The grouping and naming rules are pure functions over plain data (tested
//! below). The capture hands plain mono sample blocks to a callback, the same
//! shape the cpal loopback path gives the meeting pipeline.

use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::mem::ManuallyDrop;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Arc, OnceLock};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};
use serde::Serialize;
use windows::core::{implement, Interface, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    eRender, ActivateAudioInterfaceAsync, AudioSessionStateActive, IActivateAudioInterfaceAsyncOperation,
    IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Impl, IAudioCaptureClient,
    IAudioClient, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    AUDCLNT_STREAMFLAGS_LOOPBACK, AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
    AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, DEVICE_STATE_ACTIVE, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, BLOB, CLSCTX_ALL, COINIT_MULTITHREADED};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, WaitForSingleObject, PROCESS_NAME_WIN32,
    PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_SYNCHRONIZE,
};
use windows::Win32::System::Variant::VT_BLOB;

/// The first Windows 10 build with process loopback (version 2004).
const MIN_BUILD: u32 = 19041;

/// Process loopback delivers the format we ask for. The meeting pipeline
/// resamples to 16 kHz itself, so 48 kHz float stereo is fine.
pub(crate) const RATE: u32 = 48_000;
const CHANNELS: usize = 2;

/// A stream that is this far (in milliseconds) behind the meeting clock gets
/// silence to catch up: the App is quiet and Windows sends nothing, or the
/// device was reopened.
const MAX_GAP_MS: usize = 300;

/// How many frames of silence keep a stream level with the clock: the time that
/// has passed (`elapsed`, at `rate` frames a second) minus what was `written`,
/// or none while the difference is within the allowed gap. Used for Them by the
/// App capture below and by the meeting's stream workers.
pub(crate) fn silence_to_fill(elapsed: Duration, written: usize, rate: u32) -> usize {
    let expected = (elapsed.as_secs_f64() * rate as f64) as usize;
    if expected > written + rate as usize * MAX_GAP_MS / 1000 {
        expected - written
    } else {
        0
    }
}

/// Sentences shown to the user, kept in one place.
pub(crate) const UNSUPPORTED_WINDOWS: &str = "This version of Windows can't record a single app. Choose All computer audio instead";
const NO_ANSWER: &str = "Windows didn't answer when Murmur tried to listen to that app";

/// The error for an App that isn't running. `name` is its friendly name when known.
pub(crate) fn not_running_message(name: Option<&str>) -> String {
    format!("{} isn't running. Start the call first, or choose All computer audio.", name.unwrap_or("That app"))
}

/// Programs that are never offered as an App, and that the climb to an App's
/// top-level process stops in front of: the Windows shell and services, and
/// the terminals that launch programs. Lower-case executable stems.
const NOT_APPS: &[&str] = &[
    "system",
    "system idle process",
    "registry",
    "smss",
    "csrss",
    "wininit",
    "winlogon",
    "services",
    "lsass",
    "svchost",
    "audiodg",
    "dwm",
    "fontdrvhost",
    "sihost",
    "taskhostw",
    "ctfmon",
    "explorer",
    "runtimebroker",
    "searchhost",
    "startmenuexperiencehost",
    "shellexperiencehost",
    "applicationframehost",
    "cmd",
    "conhost",
    "powershell",
    "pwsh",
    "windowsterminal",
    "openconsole",
];

/// An App that is playing sound, as the picker shows it.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct AudioApp {
    /// The top-level executable stem, lower case (for example `ms-teams`).
    /// Stable between runs, unlike a process id.
    pub(crate) key: String,
    /// The friendly name (the file description), else the stem.
    pub(crate) name: String,
    /// The top-level process to record. Not sent to the UI.
    #[serde(skip)]
    pub(crate) pid: u32,
}

/// What the grouping needs to know about one running process.
#[derive(Clone, Debug)]
pub(crate) struct ProcInfo {
    pub(crate) parent: u32,
    /// Executable name without the extension.
    pub(crate) stem: String,
    /// When the process was created (Windows file time), if it could be read.
    /// Windows reuses process ids, so a parent id only counts when that process
    /// started before its child did.
    pub(crate) created: Option<u64>,
}

/// The App key for a program: its executable stem, lower case.
fn app_key(stem: &str) -> String {
    stem.to_lowercase()
}

fn is_system(stem: &str) -> bool {
    NOT_APPS.contains(&stem.to_lowercase().as_str())
}

/// Whether `parent` can really be `child`'s parent: it was created first. A
/// parent that has exited can have its id reused by an unrelated process, which
/// is always newer than the child. When either time is unknown the link is
/// trusted (the processes whose times can't be read are mostly system ones).
fn is_older(parent: &ProcInfo, child: &ProcInfo) -> bool {
    match (parent.created, child.created) {
        (Some(p), Some(c)) => p < c,
        _ => true,
    }
}

/// Climbs from a process to the top-level process of its App: the last one
/// before the shell, a service host or Murmur. None when it isn't an App
/// (a system process, Murmur itself, or a process we know nothing about).
fn top_level(pid: u32, procs: &HashMap<u32, ProcInfo>, own_pid: u32) -> Option<u32> {
    let mut current = pid;
    let mut seen = HashSet::from([pid]);
    loop {
        let info = procs.get(&current)?;
        if current == own_pid || is_system(&info.stem) {
            return None;
        }
        if info.parent == own_pid {
            return None;
        }
        match procs.get(&info.parent) {
            Some(parent) if !is_system(&parent.stem) && is_older(parent, info) && seen.insert(info.parent) => {
                current = info.parent
            }
            _ => return Some(current),
        }
    }
}

/// Turns the processes with an active sound session into the list of Apps:
/// helpers are grouped under their top-level process, then by its executable
/// stem. `describe` gives a process's file description (the friendly name).
pub(crate) fn group_apps(
    sessions: &[u32],
    procs: &HashMap<u32, ProcInfo>,
    own_pid: u32,
    describe: impl Fn(u32) -> Option<String>,
) -> Vec<AudioApp> {
    // Lowest pid per key, so the pick is the same on every refresh.
    let mut tops: HashMap<String, u32> = HashMap::new();
    for &pid in sessions {
        let Some(top) = top_level(pid, procs, own_pid) else { continue };
        let key = app_key(&procs[&top].stem);
        let entry = tops.entry(key).or_insert(top);
        *entry = (*entry).min(top);
    }
    let mut apps: Vec<AudioApp> = tops
        .into_iter()
        .map(|(key, pid)| AudioApp { key, name: friendly_name(pid, procs, &describe), pid })
        .collect();
    apps.sort_by(|a, b| a.name.to_lowercase().cmp(&b.name.to_lowercase()).then_with(|| a.key.cmp(&b.key)));
    apps
}

/// A process's friendly name (its file description), else its executable stem.
fn friendly_name(pid: u32, procs: &HashMap<u32, ProcInfo>, describe: &dyn Fn(u32) -> Option<String>) -> String {
    describe(pid)
        .map(|d| d.trim().to_string())
        .filter(|d| !d.is_empty())
        .unwrap_or_else(|| procs[&pid].stem.clone())
}

/// The App with this key, if it is in the list.
pub(crate) fn find_app<'a>(apps: &'a [AudioApp], key: &str) -> Option<&'a AudioApp> {
    let key = app_key(key.trim());
    apps.iter().find(|a| a.key == key)
}

/// The top-level process of a running App, whether or not it is playing sound:
/// process loopback doesn't need an active sound session, and a call app often
/// isn't playing yet when the call starts. The lowest pid when several run.
fn find_running(key: &str, procs: &HashMap<u32, ProcInfo>, own_pid: u32) -> Option<u32> {
    let key = app_key(key.trim());
    procs
        .iter()
        .filter(|&(&pid, info)| app_key(&info.stem) == key && top_level(pid, procs, own_pid) == Some(pid))
        .map(|(&pid, _)| pid)
        .min()
}

/// The App with this key: from the ones playing sound if it is there, else a
/// running program with that key. None only when no such program runs.
fn locate(
    key: &str,
    playing: &[AudioApp],
    procs: &HashMap<u32, ProcInfo>,
    own_pid: u32,
    describe: impl Fn(u32) -> Option<String>,
) -> Option<AudioApp> {
    if let Some(app) = find_app(playing, key) {
        return Some(app.clone());
    }
    let pid = find_running(key, procs, own_pid)?;
    Some(AudioApp { key: app_key(key.trim()), name: friendly_name(pid, procs, &describe), pid })
}

/// The key of the App that owns this process, using the same climb to the
/// top-level process as the App list. A browser's helper process gives the
/// browser's key. None for system processes, Murmur and unknown processes.
pub(crate) fn key_for_process(pid: u32, procs: &HashMap<u32, ProcInfo>, own_pid: u32) -> Option<String> {
    let top = top_level(pid, procs, own_pid)?;
    Some(app_key(&procs[&top].stem))
}

/// [`key_for_process`] over the programs running now. None on a Windows that
/// can't record one App, so the call prompt then starts with All computer audio.
pub(crate) fn key_for_pid(pid: u32) -> Option<String> {
    if !supported() {
        return None;
    }
    let procs = process_table().ok()?;
    key_for_process(pid, &procs, std::process::id())
}

/// What `list_audio_apps` answers: whether this Windows can record one App
/// (the UI hides the picker when not), and the Apps playing sound.
#[derive(Clone, Debug, Serialize, PartialEq, Eq)]
pub(crate) struct AppList {
    pub(crate) supported: bool,
    pub(crate) apps: Vec<AudioApp>,
}

/// Whether a Windows build number (as the registry gives it) can record one App.
fn build_supported(build: Option<&str>) -> bool {
    build.and_then(|b| b.trim().parse::<u32>().ok()).is_some_and(|build| build >= MIN_BUILD)
}

/// True on Windows 10 version 2004 or later. Read once.
pub(crate) fn supported() -> bool {
    static SUPPORTED: OnceLock<bool> = OnceLock::new();
    *SUPPORTED.get_or_init(|| build_supported(crate::report::reg_string("CurrentBuildNumber").as_deref()))
}

// ---------- Listing (Windows) ----------

/// Keeps COM initialised on the calling thread while it lives.
struct Com(bool);

impl Com {
    fn init() -> Self {
        Self(unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

/// The Apps playing sound right now plus whether this Windows can record one.
pub(crate) fn list() -> Result<AppList> {
    Ok(AppList { supported: supported(), apps: list_apps()? })
}

/// The Apps playing sound right now, on any active output device. Empty on a
/// Windows too old to record one App.
pub(crate) fn list_apps() -> Result<Vec<AudioApp>> {
    if !supported() {
        return Ok(Vec::new());
    }
    let _com = Com::init();
    playing_apps(&running_programs()?)
}

/// The App with this key right now. With `idle_ok`, a running App that isn't
/// playing sound counts too (see [`locate`]); without it, only a playing one.
/// None when it isn't found or this Windows can't record one App.
pub(crate) fn find_now(key: &str, idle_ok: bool) -> Result<Option<AudioApp>> {
    if !supported() {
        return Ok(None);
    }
    let _com = Com::init();
    let procs = running_programs()?;
    let playing = playing_apps(&procs)?;
    if !idle_ok {
        return Ok(find_app(&playing, key).cloned());
    }
    Ok(locate(key, &playing, &procs, std::process::id(), describe_process))
}

fn running_programs() -> Result<HashMap<u32, ProcInfo>> {
    process_table().map_err(|e| anyhow!("Couldn't read the list of running programs: {e}"))
}

fn describe_process(pid: u32) -> Option<String> {
    exe_path(pid).and_then(|path| file_description(&path))
}

/// The Apps with a sound session now. COM must be initialised on this thread.
fn playing_apps(procs: &HashMap<u32, ProcInfo>) -> Result<Vec<AudioApp>> {
    let sessions = render_session_pids().map_err(|e| anyhow!("Couldn't check which apps are playing sound: {e}"))?;
    Ok(group_apps(&sessions, procs, std::process::id(), describe_process))
}

/// Process ids with an active (not system-sounds) session on any active output device.
fn render_session_pids() -> windows::core::Result<Vec<u32>> {
    let mut pids = HashSet::new();
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let devices = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..devices.GetCount()? {
            let Ok(device) = devices.Item(i) else { continue };
            let Ok(manager) = device.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(sessions) = manager.GetSessionEnumerator() else { continue };
            for j in 0..sessions.GetCount().unwrap_or(0) {
                let Ok(session) = sessions.GetSession(j) else { continue };
                if session.GetState() != Ok(AudioSessionStateActive) {
                    continue;
                }
                let Ok(session) = session.cast::<IAudioSessionControl2>() else { continue };
                // S_OK means it's the system sounds session.
                if session.IsSystemSoundsSession() == HRESULT(0) {
                    continue;
                }
                if let Ok(pid) = session.GetProcessId() {
                    pids.insert(pid);
                }
            }
        }
    }
    Ok(pids.into_iter().collect())
}

fn process_table() -> windows::core::Result<HashMap<u32, ProcInfo>> {
    let mut procs = HashMap::new();
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)?;
        let mut entry = PROCESSENTRY32W { dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
        let mut more = Process32FirstW(snapshot, &mut entry).is_ok();
        while more {
            let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
            let name = String::from_utf16_lossy(&entry.szExeFile[..len]);
            let stem = std::path::Path::new(&name).file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or(name);
            let created = created_time(entry.th32ProcessID);
            procs.insert(entry.th32ProcessID, ProcInfo { parent: entry.th32ParentProcessID, stem, created });
            more = Process32NextW(snapshot, &mut entry).is_ok();
        }
        let _ = CloseHandle(snapshot);
    }
    Ok(procs)
}

/// When the process was created, as a Windows file time. None if Windows won't say.
fn created_time(pid: u32) -> Option<u64> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut created, mut exited, mut kernel, mut user) =
            (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let ok = GetProcessTimes(process, &mut created, &mut exited, &mut kernel, &mut user);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(((created.dwHighDateTime as u64) << 32) | created.dwLowDateTime as u64)
    }
}

fn exe_path(pid: u32) -> Option<String> {
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(process);
        ok.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// The executable's "file description" from its version resource, such as
/// "Microsoft Teams".
fn file_description(path: &str) -> Option<String> {
    let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut data = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wide.as_ptr()), None, size, data.as_mut_ptr().cast()).ok()?;

        // The file's own language first, then the usual ones.
        let mut langs: Vec<(u16, u16)> = Vec::new();
        let mut ptr: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let table: Vec<u16> = "\\VarFileInfo\\Translation\0".encode_utf16().collect();
        if VerQueryValueW(data.as_ptr().cast(), PCWSTR(table.as_ptr()), &mut ptr, &mut len).as_bool() && len >= 4 && !ptr.is_null() {
            let pairs = std::slice::from_raw_parts(ptr as *const u16, len as usize / 2);
            langs.extend(pairs.chunks_exact(2).map(|p| (p[0], p[1])));
        }
        langs.extend([(0x0409, 0x04b0), (0x0409, 0x04e4), (0x0000, 0x04b0)]);

        for (lang, code_page) in langs {
            let query: Vec<u16> =
                format!("\\StringFileInfo\\{lang:04x}{code_page:04x}\\FileDescription\0").encode_utf16().collect();
            let mut text: *mut c_void = std::ptr::null_mut();
            let mut chars = 0u32;
            if VerQueryValueW(data.as_ptr().cast(), PCWSTR(query.as_ptr()), &mut text, &mut chars).as_bool()
                && chars > 1
                && !text.is_null()
            {
                let s = std::slice::from_raw_parts(text as *const u16, chars as usize);
                // Some files report a length past the text's end: stop at the first NUL.
                let end = s.iter().position(|&c| c == 0).unwrap_or(s.len());
                let s = String::from_utf16_lossy(&s[..end]);
                let s = s.trim();
                if !s.is_empty() {
                    return Some(s.to_string());
                }
            }
        }
    }
    None
}

// ---------- Recording one App ----------

/// Records one App's sound until dropped. The sink gets mono blocks at [`RATE`].
/// `is_lost` turns true when the App's process ends or the stream stops working;
/// the caller then drops this and opens a new one.
pub(crate) struct AppCapture {
    stop: Arc<AtomicBool>,
    lost: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl AppCapture {
    /// Starts recording the App whose top-level process is `pid`, its helper
    /// programs included. Fails with a sentence the user can read.
    pub(crate) fn start(pid: u32, sink: impl FnMut(&[f32]) + Send + 'static) -> Result<Self> {
        if !supported() {
            bail!("{UNSUPPORTED_WINDOWS}");
        }
        let stop = Arc::new(AtomicBool::new(false));
        let lost = Arc::new(AtomicBool::new(false));
        let (ready_tx, ready_rx) = channel::<std::result::Result<(), String>>();
        let thread = {
            let (stop, lost) = (stop.clone(), lost.clone());
            std::thread::Builder::new().name("app-audio".into()).spawn(move || {
                let _com = Com::init();
                match open_stream(pid) {
                    Ok(stream) => {
                        let _ = ready_tx.send(Ok(()));
                        pump(stream, pid, sink, &stop, &lost);
                    }
                    Err(e) => {
                        let _ = ready_tx.send(Err(e.to_string()));
                    }
                }
            })?
        };
        match ready_rx.recv_timeout(Duration::from_secs(8)) {
            Ok(Ok(())) => Ok(Self { stop, lost, thread: Some(thread) }),
            Ok(Err(e)) => {
                let _ = thread.join();
                bail!("{e}")
            }
            Err(_) => {
                // Stop the thread and wait for it, so nothing keeps the sink after
                // this returns. The wait is bounded: opening gives up on Windows
                // after 5 seconds, and the pump checks the flag every 100 ms.
                stop.store(true, Ordering::Relaxed);
                let _ = thread.join();
                bail!("{NO_ANSWER}")
            }
        }
    }

    pub(crate) fn is_lost(&self) -> bool {
        self.lost.load(Ordering::Relaxed)
    }
}

impl Drop for AppCapture {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

/// What Windows reads while it makes the audio interface: the activation
/// parameters and the PROPVARIANT that points at them. Both live on the heap and
/// belong to [`Activated`], which Windows keeps alive until it has finished with
/// the call, so a callback that comes after we gave up waiting never reads freed
/// memory.
struct ActivationRequest {
    _params: Box<AUDIOCLIENT_ACTIVATION_PARAMS>,
    /// Never cleared: it would free the blob, which isn't ours to free.
    variant: ManuallyDrop<PROPVARIANT>,
}

impl ActivationRequest {
    fn new(pid: u32) -> Box<Self> {
        let mut params = Box::new(AUDIOCLIENT_ACTIVATION_PARAMS::default());
        params.ActivationType = AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK;
        params.Anonymous.ProcessLoopbackParams = AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
            TargetProcessId: pid,
            ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        };
        let mut variant = ManuallyDrop::new(PROPVARIANT::default());
        unsafe {
            let inner = &mut *variant.Anonymous.Anonymous;
            inner.vt = VT_BLOB;
            inner.Anonymous.blob = BLOB {
                cbSize: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                pBlobData: (&mut *params as *mut AUDIOCLIENT_ACTIVATION_PARAMS).cast(),
            };
        }
        Box::new(Self { _params: params, variant })
    }

    fn variant(&self) -> *const PROPVARIANT {
        &*self.variant
    }
}

/// Wakes the thread that asked for the audio interface once Windows has made
/// it, and owns the request Windows reads until then.
#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Activated {
    done: Sender<()>,
    _request: Box<ActivationRequest>,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Activated_Impl {
    fn ActivateCompleted(
        &self,
        _operation: windows::core::Ref<'_, IActivateAudioInterfaceAsyncOperation>,
    ) -> windows::core::Result<()> {
        let _ = self.done.send(());
        Ok(())
    }
}

struct ProcessLoopback {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
}

impl Drop for ProcessLoopback {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

fn open_stream(pid: u32) -> Result<ProcessLoopback> {
    let cant = |e: windows::core::Error| anyhow!("Couldn't listen to that app: {e}");
    unsafe {
        let request = ActivationRequest::new(pid);
        // The pointer stays valid when the box moves into the handler.
        let variant = request.variant();
        let (done_tx, done_rx) = channel::<()>();
        let handler: IActivateAudioInterfaceCompletionHandler = Activated { done: done_tx, _request: request }.into();
        let operation = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(variant),
            &handler,
        )
        .map_err(cant)?;
        done_rx.recv_timeout(Duration::from_secs(5)).map_err(|_| anyhow!("{NO_ANSWER}"))?;
        let mut result = HRESULT(0);
        let mut unknown = None;
        operation.GetActivateResult(&mut result, &mut unknown).map_err(cant)?;
        result.ok().map_err(cant)?;
        let client: IAudioClient = unknown
            .ok_or_else(|| anyhow!("Windows gave no audio for that app"))?
            .cast()
            .map_err(cant)?;

        // GetMixFormat isn't supported here: we choose the format.
        let format = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: CHANNELS as u16,
            nSamplesPerSec: RATE,
            nAvgBytesPerSec: RATE * CHANNELS as u32 * 4,
            nBlockAlign: CHANNELS as u16 * 4,
            wBitsPerSample: 32,
            cbSize: 0,
        };
        client
            .Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                200_000,
                0,
                &format,
                None,
            )
            .map_err(cant)?;
        let event = CreateEventW(None, false, false, None).map_err(cant)?;
        // From here the ProcessLoopback owns the event and closes it on any early return.
        let stream_event = event;
        let capture = (|| -> windows::core::Result<IAudioCaptureClient> {
            client.SetEventHandle(stream_event)?;
            let capture = client.GetService::<IAudioCaptureClient>()?;
            client.Start()?;
            Ok(capture)
        })();
        match capture {
            Ok(capture) => Ok(ProcessLoopback { client, capture, event }),
            Err(e) => {
                let _ = CloseHandle(event);
                Err(cant(e))
            }
        }
    }
}

/// Reads packets until stopped, the App's process ends, or the stream fails.
fn pump(stream: ProcessLoopback, pid: u32, mut sink: impl FnMut(&[f32]), stop: &AtomicBool, lost: &AtomicBool) {
    // Watching the process too: the stream itself may just go quiet when it ends.
    let process = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) }.ok();
    let started = Instant::now();
    let mut delivered: usize = 0;
    let mut mono: Vec<f32> = Vec::new();

    'run: while !stop.load(Ordering::Relaxed) {
        unsafe { WaitForSingleObject(stream.event, 100) };
        loop {
            match unsafe { stream.capture.GetNextPacketSize() } {
                Ok(0) => break,
                Ok(_) => {}
                Err(_) => {
                    lost.store(true, Ordering::Relaxed);
                    break 'run;
                }
            }
            let (mut data, mut got, mut flags) = (std::ptr::null_mut::<u8>(), 0u32, 0u32);
            if unsafe { stream.capture.GetBuffer(&mut data, &mut got, &mut flags, None, None) }.is_err() {
                lost.store(true, Ordering::Relaxed);
                break 'run;
            }
            mono.clear();
            if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 || data.is_null() {
                mono.resize(got as usize, 0.0);
            } else {
                let bytes = unsafe { std::slice::from_raw_parts(data, got as usize * CHANNELS * 4) };
                mono.extend(bytes.chunks_exact(CHANNELS * 4).map(|frame| {
                    let l = f32::from_le_bytes([frame[0], frame[1], frame[2], frame[3]]);
                    let r = f32::from_le_bytes([frame[4], frame[5], frame[6], frame[7]]);
                    (l + r) / 2.0
                }));
            }
            let _ = unsafe { stream.capture.ReleaseBuffer(got) };
            delivered += got as usize;
            sink(&mono);
        }
        if let Some(process) = &process {
            if unsafe { WaitForSingleObject(*process, 0) } == WAIT_OBJECT_0 {
                lost.store(true, Ordering::Relaxed);
                break;
            }
        }
        // Windows may send nothing while the App is silent. Fill the gap with
        // silence so Them's timeline keeps pace with the clock.
        let missing = silence_to_fill(started.elapsed(), delivered, RATE);
        if missing > 0 {
            mono.clear();
            mono.resize(missing, 0.0);
            delivered += missing;
            sink(&mono);
        }
    }
    if let Some(process) = process {
        unsafe {
            let _ = CloseHandle(process);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const OWN: u32 = 1000;

    fn procs(list: &[(u32, u32, &str)]) -> HashMap<u32, ProcInfo> {
        list.iter().map(|&(pid, parent, stem)| (pid, ProcInfo { parent, stem: stem.to_string(), created: None })).collect()
    }

    /// Like `procs`, with each process's creation time as the last item.
    fn timed(list: &[(u32, u32, &str, u64)]) -> HashMap<u32, ProcInfo> {
        list.iter()
            .map(|&(pid, parent, stem, created)| (pid, ProcInfo { parent, stem: stem.to_string(), created: Some(created) }))
            .collect()
    }

    fn no_description(_: u32) -> Option<String> {
        None
    }

    #[test]
    fn helpers_are_grouped_under_one_app() {
        let table = procs(&[
            (4, 0, "System"),
            (100, 4, "explorer"),
            (200, 100, "ms-teams"),
            (201, 200, "msedgewebview2"),
            (202, 201, "msedgewebview2"),
        ]);
        let apps = group_apps(&[201, 202, 200], &table, OWN, |pid| (pid == 200).then(|| "Microsoft Teams".to_string()));
        assert_eq!(apps, vec![AudioApp { key: "ms-teams".into(), name: "Microsoft Teams".into(), pid: 200 }]);
    }

    #[test]
    fn murmur_and_its_helpers_are_left_out() {
        let table = procs(&[(100, 4, "explorer"), (OWN, 100, "murmur"), (1001, OWN, "msedgewebview2"), (300, 100, "chrome")]);
        let apps = group_apps(&[OWN, 1001, 300], &table, OWN, no_description);
        assert_eq!(apps.iter().map(|a| a.key.as_str()).collect::<Vec<_>>(), vec!["chrome"]);
    }

    #[test]
    fn system_processes_are_left_out() {
        let table = procs(&[(500, 4, "svchost"), (501, 4, "audiodg"), (100, 4, "explorer"), (300, 100, "spotify")]);
        let apps = group_apps(&[500, 501, 100, 300], &table, OWN, no_description);
        assert_eq!(apps.iter().map(|a| a.key.as_str()).collect::<Vec<_>>(), vec!["spotify"]);
    }

    #[test]
    fn name_falls_back_to_the_executable_stem() {
        let table = procs(&[(100, 4, "explorer"), (300, 100, "Spotify"), (301, 100, "vlc")]);
        let apps = group_apps(&[300, 301], &table, OWN, |pid| (pid == 301).then(|| "   ".to_string()));
        assert_eq!(apps[0].key, "spotify");
        assert_eq!(apps[0].name, "Spotify");
        assert_eq!(apps[1].name, "vlc");
    }

    #[test]
    fn two_apps_stay_apart() {
        let table = procs(&[(100, 4, "explorer"), (300, 100, "ms-teams"), (400, 100, "chrome"), (401, 400, "chrome")]);
        let apps = group_apps(&[300, 401, 400], &table, OWN, |pid| match pid {
            300 => Some("Microsoft Teams".into()),
            400 => Some("Google Chrome".into()),
            _ => None,
        });
        let names: Vec<_> = apps.iter().map(|a| (a.key.as_str(), a.name.as_str(), a.pid)).collect();
        assert_eq!(names, vec![("chrome", "Google Chrome", 400), ("ms-teams", "Microsoft Teams", 300)]);
    }

    #[test]
    fn climb_stops_when_the_parent_is_gone_or_a_shell() {
        // The parent (50) already exited, so it isn't in the table.
        let table = procs(&[(300, 50, "vlc"), (400, 100, "cmd"), (100, 4, "explorer"), (401, 400, "ffplay")]);
        let apps = group_apps(&[300, 401], &table, OWN, no_description);
        let tops: Vec<_> = apps.iter().map(|a| a.pid).collect();
        assert_eq!(tops, vec![401, 300]);
    }

    #[test]
    fn a_reused_parent_id_is_not_climbed_to() {
        // 200 is the helper's recorded parent, but that process died and 200 now
        // belongs to an unrelated program that started later.
        let table = timed(&[(100, 4, "explorer", 10), (200, 100, "unrelated", 500), (300, 200, "vlc", 100)]);
        let apps = group_apps(&[300], &table, OWN, no_description);
        assert_eq!(apps.iter().map(|a| (a.key.as_str(), a.pid)).collect::<Vec<_>>(), vec![("vlc", 300)]);
    }

    #[test]
    fn an_older_parent_is_still_climbed_to() {
        let table = timed(&[(100, 4, "explorer", 10), (200, 100, "ms-teams", 50), (300, 200, "msedgewebview2", 100)]);
        let apps = group_apps(&[300], &table, OWN, no_description);
        assert_eq!(apps.iter().map(|a| (a.key.as_str(), a.pid)).collect::<Vec<_>>(), vec![("ms-teams", 200)]);
    }

    #[test]
    fn a_loop_in_the_parent_chain_does_not_hang() {
        let table = procs(&[(300, 301, "odd"), (301, 300, "odd")]);
        assert_eq!(group_apps(&[300], &table, OWN, no_description).len(), 1);
    }

    #[test]
    fn a_browser_helper_maps_to_the_browser_key() {
        let table = procs(&[
            (100, 4, "explorer"),
            (500, 100, "brave"),
            (501, 500, "brave"),
            (502, 501, "brave"),
            (600, 100, "ms-teams"),
            (601, 600, "msedgewebview2"),
            (OWN, 100, "murmur"),
            (1001, OWN, "msedgewebview2"),
            (700, 4, "svchost"),
        ]);
        assert_eq!(key_for_process(502, &table, OWN).as_deref(), Some("brave"));
        assert_eq!(key_for_process(500, &table, OWN).as_deref(), Some("brave"));
        assert_eq!(key_for_process(601, &table, OWN).as_deref(), Some("ms-teams"));
        // Not Apps, or not known.
        assert_eq!(key_for_process(OWN, &table, OWN), None);
        assert_eq!(key_for_process(1001, &table, OWN), None);
        assert_eq!(key_for_process(700, &table, OWN), None);
        assert_eq!(key_for_process(9999, &table, OWN), None);
        // Same key as the list gives for the same process.
        let apps = group_apps(&[502], &table, OWN, no_description);
        assert_eq!(apps[0].key, key_for_process(502, &table, OWN).unwrap());
    }

    #[test]
    fn an_app_that_is_not_playing_is_found_by_its_running_process() {
        let table = procs(&[
            (100, 4, "explorer"),
            (500, 100, "Brave"),
            (501, 500, "brave"),
            (900, 100, "brave"),
            (600, 100, "ms-teams"),
            (OWN, 100, "murmur"),
            (700, 4, "svchost"),
        ]);
        // The top-level process, the lowest when two browsers run.
        assert_eq!(find_running("brave", &table, OWN), Some(500));
        assert_eq!(find_running(" BRAVE ", &table, OWN), Some(500));
        assert_eq!(find_running("ms-teams", &table, OWN), Some(600));
        // Not running, Murmur itself, and Windows programs.
        assert_eq!(find_running("zoom", &table, OWN), None);
        assert_eq!(find_running("murmur", &table, OWN), None);
        assert_eq!(find_running("svchost", &table, OWN), None);
    }

    #[test]
    fn locate_prefers_the_playing_app_then_a_running_one() {
        let table = procs(&[(100, 4, "explorer"), (500, 100, "brave"), (600, 100, "ms-teams")]);
        let playing = vec![AudioApp { key: "brave".into(), name: "Brave Browser".into(), pid: 500 }];
        let describe = |pid: u32| (pid == 600).then(|| "Microsoft Teams".to_string());
        assert_eq!(locate("brave", &playing, &table, OWN, describe).map(|a| a.pid), Some(500));
        let idle = locate("ms-teams", &playing, &table, OWN, describe).unwrap();
        assert_eq!(idle, AudioApp { key: "ms-teams".into(), name: "Microsoft Teams".into(), pid: 600 });
        // No friendly name known: the executable stem.
        assert_eq!(locate("ms-teams", &[], &table, OWN, no_description).unwrap().name, "ms-teams");
        assert_eq!(locate("zoom", &playing, &table, OWN, describe), None);
    }

    #[test]
    fn not_running_message_names_the_app_when_known() {
        assert_eq!(
            not_running_message(Some("Brave Browser")),
            "Brave Browser isn't running. Start the call first, or choose All computer audio."
        );
        assert_eq!(not_running_message(None), "That app isn't running. Start the call first, or choose All computer audio.");
    }

    #[test]
    fn windows_builds_from_2004_can_record_one_app() {
        assert!(build_supported(Some("19041")));
        assert!(build_supported(Some(" 26200 ")));
        assert!(!build_supported(Some("18363")));
        assert!(!build_supported(Some("unknown")));
        assert!(!build_supported(None));
    }

    #[test]
    fn silence_fills_the_time_a_stream_was_gone() {
        // 10 s on the clock, 4 s written: 6 s of silence.
        assert_eq!(silence_to_fill(Duration::from_secs(10), 4 * 16_000, 16_000), 6 * 16_000);
        assert_eq!(silence_to_fill(Duration::from_secs(10), 4 * 48_000, 48_000), 6 * 48_000);
    }

    #[test]
    fn small_differences_are_left_alone() {
        assert_eq!(silence_to_fill(Duration::from_millis(4200), 4 * 16_000, 16_000), 0);
        assert_eq!(silence_to_fill(Duration::from_secs(3), 4 * 16_000, 16_000), 0);
    }

    #[test]
    fn gap_fill_is_exact_to_the_clock() {
        // After filling, the stream is level with the clock, so a second call adds nothing.
        let elapsed = Duration::from_millis(12_345);
        let written = 2 * 16_000;
        let filled = written + silence_to_fill(elapsed, written, 16_000);
        assert_eq!(silence_to_fill(elapsed, filled, 16_000), 0);
        assert_eq!(filled, (12.345 * 16_000f64) as usize);
    }

    #[test]
    fn finds_an_app_by_key() {
        let apps = vec![AudioApp { key: "ms-teams".into(), name: "Microsoft Teams".into(), pid: 7 }];
        assert_eq!(find_app(&apps, "MS-Teams").map(|a| a.pid), Some(7));
        assert!(find_app(&apps, "zoom").is_none());
    }
}
