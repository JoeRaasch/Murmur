//! Hidden helper processes (whisper-server, llama-server, ffmpeg, yt-dlp). All of them are put
//! in one job object, so Windows kills them when Murmur exits, even on a crash.

use std::net::TcpListener;
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::OnceLock;

use anyhow::{bail, Context, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
use windows_sys::Win32::Security::Cryptography::{BCryptGenRandom, BCRYPT_USE_SYSTEM_PREFERRED_RNG};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
    SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;

static JOB: OnceLock<usize> = OnceLock::new();

fn job() -> HANDLE {
    *JOB.get_or_init(|| new_job() as usize) as HANDLE
}

/// A job object whose processes all end when its last handle closes; null if
/// Windows wouldn't make one.
fn new_job() -> HANDLE {
    unsafe {
        let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if handle.is_null() {
            return handle;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(
            handle,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const _,
            size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        handle
    }
}

pub fn free_port() -> Result<u16> {
    Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
}

/// A fresh random token (hex) for a helper server. The helpers only listen on
/// localhost, but a web page in the user's browser can still reach localhost,
/// so every request has to carry this.
pub fn secret() -> Result<String> {
    let mut bytes = [0u8; 24];
    let status = unsafe {
        BCryptGenRandom(std::ptr::null_mut(), bytes.as_mut_ptr(), bytes.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG)
    };
    if status != 0 {
        bail!("couldn't generate a random token ({status:#x})");
    }
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// Starts `exe` with no console window, in its own directory, tied to Murmur's lifetime.
pub fn spawn_hidden(exe: &str, args: &[String]) -> Result<Child> {
    if !Path::new(exe).exists() {
        bail!("{exe} not found");
    }
    let child = Command::new(exe)
        .args(args)
        .current_dir(Path::new(exe).parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .with_context(|| format!("starting {exe}"))?;
    let job = job();
    if !job.is_null() {
        unsafe {
            AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
        }
    }
    Ok(child)
}

/// Starts `exe` like `spawn_hidden`, but with its output and errors piped
/// back (for decoders that stream their result). Arguments go straight to
/// the program, never through a shell.
pub fn spawn_piped<I, S>(exe: &Path, args: I) -> Result<Child>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    if !exe.is_file() {
        bail!("{} not found", exe.display());
    }
    let child = Command::new(exe)
        .args(args)
        .current_dir(exe.parent().unwrap_or(Path::new(".")))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .with_context(|| format!("starting {}", exe.display()))?;
    let job = job();
    if !job.is_null() {
        unsafe {
            AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE);
        }
    }
    Ok(child)
}

/// A helper started by `spawn_tree`, with everything it starts itself.
/// yt-dlp.exe is a PyInstaller bundle that runs the real program as a second
/// process (which may start ffmpeg), so ending the first one alone would leave
/// the rest running until Murmur exits.
pub struct Tree {
    pub child: Child,
    /// Its own job object, inside Murmur's (jobs nest on Windows 8 and later).
    job: usize,
}

impl Tree {
    /// Ends the program and everything it started.
    pub fn kill(&mut self) {
        if self.job != 0 {
            unsafe {
                TerminateJobObject(self.job as HANDLE, 1);
            }
        }
        let _ = self.child.kill();
    }
}

impl Drop for Tree {
    /// Closing the job ends anything still running in it.
    fn drop(&mut self) {
        if self.job != 0 {
            unsafe {
                CloseHandle(self.job as HANDLE);
            }
        }
    }
}

/// Starts `exe` like `spawn_piped`, in a job object of its own as well, so
/// `Tree::kill` (or dropping the tree) also ends whatever it started.
pub fn spawn_tree<I, S>(exe: &Path, args: I) -> Result<Tree>
where
    I: IntoIterator<Item = S>,
    S: AsRef<std::ffi::OsStr>,
{
    let child = spawn_piped(exe, args)?;
    let job = new_job();
    if !job.is_null() && unsafe { AssignProcessToJobObject(job, child.as_raw_handle() as HANDLE) } == 0 {
        unsafe {
            CloseHandle(job);
        }
        return Ok(Tree { child, job: 0 });
    }
    Ok(Tree { child, job: job as usize })
}
