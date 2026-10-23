//! Start fresh (Settings → Start fresh): erases what Murmur keeps on this PC
//! and restarts into first-run setup.
//!
//! It happens in two halves. While Murmur runs (`erase_everything` in
//! lib.rs): each meeting's recordings and, unless the user keeps them, what
//! Murmur installed in its components folder. The files Murmur holds open
//! while it runs (the database, the WebView2 profile, settings and keys) go
//! at the next start (`on_start`), from a marker file, before anything opens
//! them.
//!
//! The deleting functions take every folder as an argument (no environment
//! lookups), delete only names Murmur itself writes, never go through a link
//! or junction, and ask a `Guard` before each deletion. The guard refuses
//! drive roots, the user's profile and its usual folders, %APPDATA% and
//! %LOCALAPPDATA% themselves, and anything in Windows or Program Files.

use std::fs;
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use anyhow::{bail, Result};
use serde::{Deserialize, Serialize};

use crate::components::{self, Layout};
use crate::settings::Settings;

/// In Murmur's local data folder: erase the rest at the next start.
pub const MARKER: &str = "erase-on-start";

/// WebView2's profile, inside the folder Tauri gives it (the local data folder).
pub const WEBVIEW_FOLDER: &str = "EBWebView";

/// Tries for each file at startup, 200 ms apart: the Murmur that asked for
/// the erase may still be closing and holding the database open.
const ATTEMPTS_ON_START: u32 = 25;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub keep_models: bool,
    /// When the user asked (RFC 3339), for the log.
    #[serde(default)]
    pub requested_at: String,
}

/// Murmur's folders on this PC (see `lib.rs` setup).
#[derive(Clone, Debug)]
pub struct Folders {
    /// settings.json and api-keys.bin (%APPDATA%\com.joeraasch.murmur).
    pub config: PathBuf,
    /// Where older versions kept the database (%APPDATA%\com.joeraasch.murmur).
    pub roaming: PathBuf,
    /// The database and the marker (%LOCALAPPDATA%\com.joeraasch.murmur).
    pub local: PathBuf,
    /// The WebView2 profile (%LOCALAPPDATA%\com.joeraasch.murmur\EBWebView).
    pub webview: PathBuf,
    /// %LOCALAPPDATA%\Murmur, home of the default recordings and components folders.
    pub murmur: PathBuf,
    /// MURMUR_PROFILE_DIR in a debug build: nothing outside it is touched.
    pub profile: Option<PathBuf>,
}

impl Folders {
    /// Reads the protected folders from the environment.
    pub fn guard(&self) -> Guard {
        Guard::for_this_pc(self.profile.as_deref())
    }

    pub fn default_components(&self) -> PathBuf {
        self.murmur.join("components")
    }

    pub fn default_recordings(&self) -> PathBuf {
        self.murmur.join("meetings")
    }
}

// ---------- The marker ----------

pub fn write_marker(local: &Path, keep_models: bool) -> Result<()> {
    fs::create_dir_all(local)?;
    let marker = Marker { keep_models, requested_at: chrono::Local::now().to_rfc3339() };
    let tmp = local.join(format!("{MARKER}.tmp"));
    fs::write(&tmp, serde_json::to_vec_pretty(&marker)?)?;
    fs::rename(&tmp, local.join(MARKER))?;
    Ok(())
}

/// Reads the marker and removes it before anything is erased, so an erase
/// happens once, never at every start. If it can't be removed, nothing is
/// erased. A marker that doesn't parse still erases, keeping the models.
pub fn take_marker(local: &Path) -> Option<Marker> {
    let path = local.join(MARKER);
    let meta = fs::symlink_metadata(&path).ok()?;
    if !meta.is_file() || components::is_link(&path) {
        eprintln!("Start fresh: {} isn't a plain file; ignoring it", path.display());
        return None;
    }
    let text = fs::read_to_string(&path).unwrap_or_default();
    if let Err(e) = fs::remove_file(&path) {
        eprintln!("Start fresh: couldn't remove {} ({e}), so nothing is erased", path.display());
        return None;
    }
    Some(serde_json::from_str(&text).unwrap_or(Marker { keep_models: true, requested_at: String::new() }))
}

// ---------- The guard ----------

/// Lowercase, backslashes, no `\\?\` prefix and no trailing backslash.
fn norm(path: &Path) -> String {
    let mut s = path.to_string_lossy().replace('/', "\\").to_lowercase();
    if let Some(rest) = s.strip_prefix(r"\\?\unc\") {
        s = format!(r"\\{rest}");
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        s = rest.to_string();
    }
    while s.ends_with('\\') {
        s.pop();
    }
    s
}

/// `path` is strictly inside `dir` (both from `norm`).
fn inside(path: &str, dir: &str) -> bool {
    path.len() > dir.len() && path.starts_with(dir) && path.as_bytes()[dir.len()] == b'\\'
}

pub(crate) fn same(a: &Path, b: &Path) -> bool {
    norm(a) == norm(b)
}

/// Decides whether a path may be deleted, or have Murmur's files deleted
/// from inside it.
pub struct Guard {
    /// Never deleted or worked in, nor any folder that contains one.
    keep: Vec<String>,
    /// Windows and Program Files: nothing in them is touched either.
    system: Vec<String>,
    /// Only paths inside this one are touched (a debug build's test profile).
    confine: Option<String>,
}

impl Guard {
    pub fn new(keep: &[PathBuf], system: &[PathBuf], confine: Option<&Path>) -> Self {
        let list = |paths: &[PathBuf]| paths.iter().map(|p| norm(p)).filter(|p| !p.is_empty()).collect();
        Self { keep: list(keep), system: list(system), confine: confine.map(norm) }
    }

    /// The user's profile and its usual folders, the app data roots, the temp
    /// folder, and the system folders, from the environment.
    pub fn for_this_pc(profile: Option<&Path>) -> Self {
        let var = |name: &str| std::env::var_os(name).map(PathBuf::from).filter(|p| p.is_absolute());
        let mut keep: Vec<PathBuf> = ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "TEMP", "TMP", "PUBLIC", "ProgramData", "OneDrive", "OneDriveConsumer", "OneDriveCommercial", "ALLUSERSPROFILE"]
            .iter()
            .filter_map(|v| var(v))
            .collect();
        if let Some(home) = var("USERPROFILE") {
            for name in ["Desktop", "Documents", "Downloads", "Music", "Pictures", "Videos", "OneDrive", "AppData", "Favorites", "Contacts", "Links", "Saved Games", "Searches", "3D Objects", ".cache"] {
                keep.push(home.join(name));
            }
        }
        let system: Vec<PathBuf> = ["SystemRoot", "windir", "ProgramFiles", "ProgramFiles(x86)", "ProgramW6432", "CommonProgramFiles", "CommonProgramFiles(x86)"]
            .iter()
            .filter_map(|v| var(v))
            .collect();
        Self::new(&keep, &system, profile)
    }

    fn refusal(&self, path: &Path, working_in: bool) -> Option<String> {
        let shown = path.display();
        if !path.is_absolute() || path.components().any(|c| matches!(c, Component::ParentDir | Component::CurDir)) {
            return Some(format!("{shown} isn't a plain full path"));
        }
        if !path.components().any(|c| matches!(c, Component::Normal(_))) {
            return Some(format!("{shown} is a drive root"));
        }
        let p = norm(path);
        if self.keep.iter().any(|k| *k == p || inside(k, &p)) {
            return Some(format!("{shown} is (or holds) a folder Murmur never deletes"));
        }
        if self.system.iter().any(|s| *s == p || inside(&p, s) || inside(s, &p)) {
            return Some(format!("{shown} is a Windows system folder"));
        }
        if let Some(c) = &self.confine {
            if !(inside(&p, c) || (working_in && p == *c)) {
                return Some(format!("{shown} is outside the test profile folder"));
            }
        }
        if components::is_link(path) {
            return Some(format!("{shown} is a link or junction, which Murmur never follows"));
        }
        None
    }

    /// A file or folder about to be deleted.
    pub fn may_remove(&self, path: &Path) -> Result<()> {
        match self.refusal(path, false) {
            Some(why) => bail!("{why}"),
            None => Ok(()),
        }
    }

    /// A folder whose Murmur files are about to be deleted.
    pub fn may_work_in(&self, dir: &Path) -> Result<()> {
        match self.refusal(dir, true) {
            Some(why) => bail!("{why}"),
            None => Ok(()),
        }
    }
}

// ---------- Deleting ----------

/// What an erase removed and what it couldn't.
#[derive(Default, Debug)]
pub struct Report {
    pub removed: Vec<PathBuf>,
    pub problems: Vec<String>,
}

fn retry(attempts: u32, mut op: impl FnMut() -> std::io::Result<()>) -> std::io::Result<()> {
    let mut tries = 1;
    loop {
        match op() {
            Err(e) if e.kind() != ErrorKind::NotFound && tries < attempts => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(200));
            }
            other => return other,
        }
    }
}

impl Report {
    fn problem(&mut self, text: String) {
        self.problems.push(text);
    }

    /// Deletes a file, if it's there.
    fn file(&mut self, guard: &Guard, path: &Path, attempts: u32) {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => self.problem(format!("{}: {e}", path.display())),
            Ok(meta) if meta.is_dir() => self.problem(format!("{} is a folder, not a file", path.display())),
            Ok(_) => match guard.may_remove(path) {
                Err(e) => self.problem(format!("{e}")),
                Ok(()) => match retry(attempts, || fs::remove_file(path)) {
                    Ok(()) => self.removed.push(path.to_path_buf()),
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => self.problem(format!("{}: {e}", path.display())),
                },
            },
        }
    }

    /// Deletes a folder Murmur made and everything in it. Links inside are
    /// removed as links; what they point at is left alone.
    fn tree(&mut self, guard: &Guard, path: &Path, attempts: u32) {
        match fs::symlink_metadata(path) {
            Err(e) if e.kind() == ErrorKind::NotFound => {}
            Err(e) => self.problem(format!("{}: {e}", path.display())),
            Ok(meta) if !meta.is_dir() => self.file(guard, path, attempts),
            Ok(_) => match guard.may_remove(path) {
                Err(e) => self.problem(format!("{e}")),
                Ok(()) => match retry(attempts, || fs::remove_dir_all(path)) {
                    Ok(()) => self.removed.push(path.to_path_buf()),
                    Err(e) if e.kind() == ErrorKind::NotFound => {}
                    Err(e) => self.problem(format!("{}: {e}", path.display())),
                },
            },
        }
    }

    /// Deletes a folder only if nothing is left in it.
    fn folder_if_empty(&mut self, guard: &Guard, path: &Path) {
        let Ok(meta) = fs::symlink_metadata(path) else { return };
        if !meta.is_dir() || fs::read_dir(path).map_or(true, |mut d| d.next().is_some()) {
            return;
        }
        match guard.may_remove(path) {
            Err(e) => self.problem(format!("{e}")),
            Ok(()) => match fs::remove_dir(path) {
                Ok(()) => self.removed.push(path.to_path_buf()),
                Err(e) => self.problem(format!("{}: {e}", path.display())),
            },
        }
    }

    pub fn log(&self, what: &str) {
        eprintln!("Start fresh, {what}: removed {} item(s)", self.removed.len());
        for p in &self.problems {
            eprintln!("Start fresh, {what}: left {p}");
        }
    }
}

// ---------- At the next start ----------

/// Deletes settings, keys, the database (with its log files and the roaming
/// copy older versions left) and the WebView2 profile: exact names only, from
/// Murmur's own folders. Unrelated files beside them stay.
pub fn erase_saved_data(folders: &Folders, guard: &Guard, attempts: u32) -> Report {
    let mut report = Report::default();
    let usable = |report: &mut Report, dir: &Path| match guard.may_work_in(dir) {
        Ok(()) => true,
        Err(e) => {
            report.problem(format!("{e}"));
            false
        }
    };
    if usable(&mut report, &folders.config) {
        for name in ["settings.json", "settings.json.bak", "settings.json.tmp", "api-keys.bin", "api-keys.tmp"] {
            report.file(guard, &folders.config.join(name), attempts);
        }
        // Key files another account couldn't read (secrets.rs `set_aside`).
        for path in names_in(&folders.config, |n| n.starts_with("api-keys.bin.unreadable-")) {
            report.file(guard, &path, attempts);
        }
    }
    for dir in [&folders.local, &folders.roaming] {
        if usable(&mut report, dir) {
            for suffix in ["", "-wal", "-shm", "-journal"] {
                report.file(guard, &dir.join(format!("murmur.sqlite{suffix}")), attempts);
            }
            // The roaming copy store::move_to_local set aside.
            for path in names_in(dir, |n| n.starts_with("murmur.sqlite") && n.contains(crate::store::MOVED_SUFFIX)) {
                report.file(guard, &path, attempts);
            }
        }
    }
    let webview_named = folders.webview.file_name().is_some_and(|n| n.eq_ignore_ascii_case(WEBVIEW_FOLDER));
    if webview_named && folders.webview.parent().is_some_and(|dir| usable(&mut report, dir)) {
        report.tree(guard, &folders.webview, attempts);
    } else if !webview_named {
        report.problem(format!("{} isn't the WebView2 profile folder", folders.webview.display()));
    }
    report
}

/// Files (not folders or links) directly in `dir` whose lowercase name passes `keep`.
fn names_in(dir: &Path, keep: impl Fn(&str) -> bool) -> Vec<PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter(|e| keep(&e.file_name().to_string_lossy().to_lowercase()))
        .map(|e| e.path())
        .collect()
}

/// The components folders Murmur may have installed into: the one in the
/// settings and the default one (engines go there when the chosen one can't
/// be made private).
pub fn component_roots(settings: &Settings, folders: &Folders) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if !settings.components_dir.trim().is_empty() {
        roots.push(PathBuf::from(settings.components_dir.trim()));
    }
    roots.push(folders.default_components());
    roots
}

/// Model files used where they are: chosen by the user ("Use a file you
/// already have", LM Studio, Ollama) or found in a folder they picked. Never
/// Murmur's to delete. (Murmur's own downloads aren't recorded here.)
pub fn in_place(settings: &Settings) -> Vec<PathBuf> {
    settings.model_checks.iter().map(|c| PathBuf::from(&c.path)).collect()
}

/// Runs at startup, before the database is opened, settings are read or any
/// window exists. Returns whether an erase happened (setup then shows).
pub fn on_start(folders: &Folders) -> bool {
    let Some(marker) = take_marker(&folders.local) else { return false };
    eprintln!("Start fresh (asked for {}): erasing, keep models: {}", marker.requested_at, marker.keep_models);
    let guard = folders.guard();
    let settings_path = folders.config.join("settings.json");
    // Read before it's deleted: where the components are, and which files are the user's.
    let old = Settings::load(&settings_path);
    if !marker.keep_models {
        // Again, in case an engine still had a file open during the first pass.
        let plan = plan_components(&component_roots(&old, folders), &components::layout(), &in_place(&old), &guard);
        run_plan(&plan, &guard, ATTEMPTS_ON_START).log("components");
    }
    let mut report = erase_saved_data(folders, &guard, ATTEMPTS_ON_START);
    if marker.keep_models {
        let mut fresh = Settings::default();
        components::keep_installed(&old, &mut fresh);
        if let Err(e) = fresh.save(&settings_path) {
            report.problem(format!("couldn't keep the model locations: {e:#}"));
        }
    } else {
        report.folder_if_empty(&guard, &folders.murmur);
    }
    report.log("saved data");
    true
}

// ---------- Recordings ----------

/// Deletes each meeting's recordings the way deleting one meeting does
/// (`meeting::delete_recordings`: me.wav, them.wav, then the folder if
/// empty), plus a link download left in it. Each folder must be named for its
/// meeting (`<id>` or `<id>-<time>`), so a wrong path in the database can
/// never take a Recordings folder with it. Then `parents` (the recordings
/// folders) go, but only if empty.
pub fn erase_recordings(meetings: &[(i64, PathBuf)], parents: &[PathBuf], guard: &Guard) -> Report {
    let mut report = Report::default();
    for (id, dir) in meetings {
        if fs::symlink_metadata(dir).is_err() {
            continue;
        }
        let name = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name != id.to_string() && !name.starts_with(&format!("{id}-")) {
            report.problem(format!("{} isn't meeting {id}'s folder", dir.display()));
            continue;
        }
        if let Err(e) = guard.may_remove(dir) {
            report.problem(format!("{e}"));
            continue;
        }
        let download = dir.join(crate::link::DOWNLOAD_FOLDER);
        if !components::is_link(&download) {
            report.tree(guard, &download, 1);
        }
        crate::meeting::delete_recordings(dir);
        match fs::symlink_metadata(dir) {
            Err(_) => report.removed.push(dir.clone()),
            Ok(_) => report.problem(format!("{} still holds other files", dir.display())),
        }
    }
    let mut seen: Vec<String> = Vec::new();
    for parent in parents {
        if !seen.contains(&norm(parent)) {
            seen.push(norm(parent));
            report.folder_if_empty(guard, parent);
        }
    }
    report
}

/// The size of the recordings `erase_recordings` would delete.
pub fn recordings_size(meetings: &[(i64, PathBuf)]) -> u64 {
    meetings
        .iter()
        .flat_map(|(_, dir)| ["me.wav", "them.wav"].map(|n| dir.join(n)))
        .filter_map(|p| fs::symlink_metadata(p).ok())
        .filter(|m| m.is_file())
        .map(|m| m.len())
        .sum()
}

// ---------- Components ----------

/// What erasing the components would delete.
#[derive(Default, Debug)]
pub struct Plan {
    files: Vec<PathBuf>,
    /// Murmur's unfinished downloads and installs (`.murmur-*`).
    trees: Vec<PathBuf>,
    /// Removed afterwards if empty, deepest first.
    folders: Vec<PathBuf>,
    /// Left alone, and why.
    pub skipped: Vec<String>,
}

/// An install placed beside one that was in use (`components::replace_folder`):
/// `<folder>-<hex nonce>`.
fn beside(folder: &str, name: &str) -> bool {
    let name = name.to_lowercase();
    name.strip_prefix(folder).and_then(|rest| rest.strip_prefix('-')).is_some_and(|nonce| nonce.len() >= 8 && nonce.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Lists what Murmur installed in each components folder (`layout`): each
/// component's own folder, the model files in the shared model folder, and
/// unfinished downloads. Leaves files in `keep` (used in place), anything
/// reached through a link, folders on network drives (a team may share
/// them), and every name Murmur doesn't write.
pub fn plan_components(roots: &[PathBuf], layout: &Layout, keep: &[PathBuf], guard: &Guard) -> Plan {
    let mut plan = Plan::default();
    let kept = |path: &Path| keep.iter().any(|k| same(k, path));
    let mut seen: Vec<String> = Vec::new();
    for root in roots {
        if seen.contains(&norm(root)) || fs::symlink_metadata(root).is_err() {
            continue;
        }
        seen.push(norm(root));
        if let Err(e) = guard.may_work_in(root) {
            plan.skipped.push(format!("{e}"));
            continue;
        }
        if components::on_network_drive(root) {
            plan.skipped.push(format!("{} is on a network drive, which others may share", root.display()));
            continue;
        }
        let entries: Vec<(String, PathBuf)> = fs::read_dir(root)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().to_string(), e.path()))
            .collect();

        for (folder, files) in &layout.own {
            let mut dirs = vec![root.join(folder)];
            dirs.extend(entries.iter().filter(|(name, _)| beside(folder, name)).map(|(_, path)| path.clone()));
            for dir in dirs {
                if !fs::symlink_metadata(&dir).is_ok_and(|m| m.is_dir()) {
                    continue;
                }
                if components::is_link(&dir) {
                    plan.skipped.push(format!("{} is a link", dir.display()));
                    continue;
                }
                let mut subfolders: Vec<PathBuf> = Vec::new();
                for rel in files {
                    let path = dir.join(rel);
                    let via_link = rel.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()).any(|a| components::is_link(&dir.join(a)));
                    if via_link {
                        plan.skipped.push(format!("{} is reached through a link", path.display()));
                        continue;
                    }
                    if fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) && !kept(&path) {
                        plan.files.push(path);
                    }
                    for a in rel.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()) {
                        let sub = dir.join(a);
                        if !subfolders.contains(&sub) {
                            subfolders.push(sub);
                        }
                    }
                }
                // Deepest first.
                subfolders.sort_by_key(|p| std::cmp::Reverse(p.components().count()));
                plan.folders.extend(subfolders);
                plan.folders.push(dir);
            }
        }

        let models = root.join(layout.models_folder);
        if fs::symlink_metadata(&models).is_ok_and(|m| m.is_dir()) {
            if components::is_link(&models) {
                plan.skipped.push(format!("{} is a link", models.display()));
            } else {
                for name in &layout.models {
                    let path = models.join(name);
                    if !fs::symlink_metadata(&path).is_ok_and(|m| m.is_file()) {
                        continue;
                    }
                    if kept(&path) {
                        plan.skipped.push(format!("{} is used in place, so it stays", path.display()));
                    } else {
                        plan.files.push(path);
                    }
                }
                plan.folders.push(models);
            }
        }

        for (name, path) in &entries {
            if !name.starts_with(".murmur-") {
                continue;
            }
            if components::is_link(path) {
                plan.skipped.push(format!("{} is a link", path.display()));
            } else {
                plan.trees.push(path.clone());
            }
        }
        plan.folders.push(root.clone());
    }
    plan
}

/// Bytes a plan would free (not following links).
pub fn plan_size(plan: &Plan) -> u64 {
    fn walk(path: &Path, budget: &mut u32) -> u64 {
        let Ok(meta) = fs::symlink_metadata(path) else { return 0 };
        if *budget == 0 || components::is_link(path) {
            return 0;
        }
        *budget -= 1;
        if meta.is_file() {
            return meta.len();
        }
        fs::read_dir(path).into_iter().flatten().flatten().map(|e| walk(&e.path(), budget)).sum()
    }
    let mut budget = 20_000;
    plan.files.iter().chain(&plan.trees).map(|p| walk(p, &mut budget)).sum()
}

pub fn run_plan(plan: &Plan, guard: &Guard, attempts: u32) -> Report {
    let mut report = Report::default();
    for file in &plan.files {
        report.file(guard, file, attempts);
    }
    for tree in &plan.trees {
        report.tree(guard, tree, attempts);
    }
    for folder in &plan.folders {
        report.folder_if_empty(guard, folder);
    }
    report.problems.extend(plan.skipped.iter().cloned());
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ModelCheck;

    /// A fresh folder under the temp folder, removed when dropped.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(name: &str) -> Self {
            let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos();
            let dir = std::env::temp_dir().join(format!("murmur-erase-{name}-{}-{nanos}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn put(&self, rel: &str) -> PathBuf {
            let path = self.0.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, b"x").unwrap();
            path
        }

        fn guard(&self) -> Guard {
            Guard::new(&[], &[], Some(&self.0))
        }

        fn folders(&self) -> Folders {
            let local = self.0.join("local");
            Folders {
                config: self.0.join("config"),
                roaming: self.0.join("config"),
                webview: local.join(WEBVIEW_FOLDER),
                local,
                murmur: self.0.join("Murmur"),
                profile: Some(self.0.clone()),
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn junction(link: &Path, target: &Path) {
        let ok = std::process::Command::new("cmd")
            .args(["/c", "mklink", "/J"])
            .arg(link)
            .arg(target)
            .stdout(std::process::Stdio::null())
            .status()
            .unwrap()
            .success();
        assert!(ok, "couldn't make a junction at {}", link.display());
    }

    #[test]
    fn the_marker_round_trips_once() {
        let s = Scratch::new("marker");
        assert_eq!(take_marker(&s.0), None);
        write_marker(&s.0, false).unwrap();
        let marker = take_marker(&s.0).unwrap();
        assert!(!marker.keep_models);
        assert!(!marker.requested_at.is_empty());
        // One-shot: gone once read.
        assert!(!s.0.join(MARKER).exists());
        assert_eq!(take_marker(&s.0), None);
        write_marker(&s.0, true).unwrap();
        assert!(take_marker(&s.0).unwrap().keep_models);
        // Unreadable: still erases, but keeps the models.
        fs::write(s.0.join(MARKER), b"{not json").unwrap();
        assert!(take_marker(&s.0).unwrap().keep_models);
        // A folder of that name isn't a marker.
        fs::create_dir(s.0.join(MARKER)).unwrap();
        assert_eq!(take_marker(&s.0), None);
    }

    #[test]
    fn startup_erase_deletes_exactly_the_known_files() {
        let s = Scratch::new("startup");
        let f = s.folders();
        let gone = [
            s.put("config/settings.json"),
            s.put("config/settings.json.bak"),
            s.put("config/api-keys.bin"),
            s.put("config/api-keys.bin.unreadable-20260101-101010"),
            s.put("config/murmur.sqlite.moved-to-local"),
            s.put("config/murmur.sqlite-wal.moved-to-local"),
            s.put("config/murmur.sqlite"),
            s.put("local/murmur.sqlite"),
            s.put("local/murmur.sqlite-wal"),
            s.put("local/murmur.sqlite-shm"),
            s.put("local/EBWebView/Default/Local Storage/leveldb/000003.log"),
        ];
        let stay = [
            s.put("config/notes.txt"),
            s.put("config/settings.json.mine"),
            s.put("config/api-keys.txt"),
            s.put("local/notes.txt"),
            s.put("local/murmur.sqlite.backup-by-me"),
            s.put("local/Other/murmur.sqlite"),
        ];
        let report = erase_saved_data(&f, &s.guard(), 1);
        assert!(report.problems.is_empty(), "{:?}", report.problems);
        for p in &gone {
            assert!(!p.exists(), "{} should be gone", p.display());
        }
        assert!(!f.webview.exists());
        for p in &stay {
            assert!(p.exists(), "{} should stay", p.display());
        }
    }

    #[test]
    fn startup_erase_runs_once_and_keeps_models_when_asked() {
        let s = Scratch::new("keep");
        let f = s.folders();
        let root = s.0.join("components");
        let engine = s.put("components/whisper-cpp/Release/whisper-server.exe");
        let model = s.put("components/models/ggml-large-v3-turbo.bin");
        let mut old = Settings::default();
        old.components_dir = root.to_string_lossy().into();
        old.whisper_server = engine.to_string_lossy().into();
        old.model_path = model.to_string_lossy().into();
        old.onboarded = true;
        old.dictionary = vec!["Murmur".into()];
        old.save(&f.config.join("settings.json")).unwrap();
        s.put("local/murmur.sqlite");

        write_marker(&f.local, true).unwrap();
        assert!(on_start(&f));
        assert!(engine.exists() && model.exists());
        assert!(!f.local.join("murmur.sqlite").exists());
        // Fresh settings that still know where the models are.
        let fresh = Settings::load(&f.config.join("settings.json"));
        assert!(!fresh.onboarded && fresh.dictionary.is_empty());
        assert_eq!(fresh.whisper_server, old.whisper_server);
        assert_eq!(fresh.model_path, old.model_path);
        assert_eq!(fresh.components_dir, old.components_dir);
        // Once only.
        assert!(!on_start(&f));
        assert!(f.config.join("settings.json").exists());
    }

    #[test]
    fn erasing_models_leaves_files_that_are_not_murmurs() {
        let s = Scratch::new("models");
        let f = s.folders();
        let root = s.0.join("components");
        let layout = components::layout();
        let murmurs = [
            s.put("components/whisper-cpp/Release/whisper-server.exe"),
            s.put("components/whisper-cpp/Release/ggml-cuda.dll"),
            s.put("components/whisper-cpp-0123456789abcdef/Release/whisper-server.exe"),
            s.put("components/llama-cpp/llama-server.exe"),
            s.put("components/sherpa-models/silero_vad.onnx"),
            s.put("components/models/ggml-large-v3-turbo.bin"),
            s.put("components/models/translategemma-4b-it.Q4_K_M.gguf"),
            s.put("components/.murmur-partial/0123-ggml-base.bin.part"),
            s.put("components/.murmur-tmp-abc/install/x.dll"),
        ];
        let theirs = [
            // Chosen by the user and used in place, inside and outside the folder.
            s.put("LM Studio/qwen.gguf"),
            s.put("components/models/Qwen3.5-9B-Q4_K_M.gguf"),
            // Not a name Murmur writes.
            s.put("components/readme.txt"),
            s.put("components/models/my-own.gguf"),
            s.put("components/whisper-cpp/Release/my-notes.txt"),
            s.put("components/ffmpeg-tools/ffmpeg.exe"),
        ];
        let mut settings = Settings::default();
        settings.components_dir = root.to_string_lossy().into();
        settings.model_checks = [&theirs[0], &theirs[1]]
            .iter()
            .map(|p| ModelCheck { path: p.to_string_lossy().into(), chosen: true, ..Default::default() })
            .collect();

        let plan = plan_components(&component_roots(&settings, &f), &layout, &in_place(&settings), &s.guard());
        assert!(plan_size(&plan) >= murmurs.len() as u64);
        let report = run_plan(&plan, &s.guard(), 1);
        for p in &murmurs {
            assert!(!p.exists(), "{} should be gone", p.display());
        }
        for p in &theirs {
            assert!(p.exists(), "{} should stay", p.display());
        }
        // Emptied folders go; ones with something of the user's stay, the root too.
        assert!(!root.join("llama-cpp").exists() && !root.join("sherpa-models").exists());
        assert!(root.join("whisper-cpp/Release").exists() && root.is_dir());
        assert!(report.problems.iter().any(|p| p.contains("used in place")));

        // Keeping the models: nothing in the components folder is planned at all.
        let keep_engine = s.put("components/whisper-cpp/Release/whisper-server.exe");
        write_marker(&f.local, true).unwrap();
        settings.save(&f.config.join("settings.json")).unwrap();
        assert!(on_start(&f));
        assert!(keep_engine.exists());
    }

    #[test]
    fn meeting_folders_go_but_the_recordings_folder_keeps_other_files() {
        let s = Scratch::new("meetings");
        let store = crate::store::Store::open(&s.0.join("murmur.sqlite")).unwrap();
        let recordings = s.0.join("Recordings");
        let mut meetings = Vec::new();
        for _ in 0..2 {
            let m = store.create_meeting("Weekly sync", "en", false).unwrap();
            let dir = recordings.join(format!("{}-20260101-101010", m.id));
            store.set_audio_dir(m.id, &dir.to_string_lossy()).unwrap();
            for name in ["me.wav", "them.wav", "download/audio.webm.part"] {
                s.put(&format!("Recordings/{}-20260101-101010/{name}", m.id));
            }
            meetings.push(m.id);
        }
        // A meeting whose recorded folder is the Recordings folder itself (a bad row).
        let bad = store.create_meeting("Host", "en", false).unwrap();
        store.set_audio_dir(bad.id, &recordings.to_string_lossy()).unwrap();
        let theirs = [s.put("Recordings/holiday.mp3"), s.put("Recordings/them.wav")];

        let settings = Settings { meeting_audio_dir: recordings.to_string_lossy().into(), ..Settings::default() };
        let dirs: Vec<(i64, PathBuf)> = store
            .meeting_ids()
            .unwrap()
            .into_iter()
            .map(|id| (id, crate::meeting::meeting_dir(&store, &settings, &s.0, id)))
            .collect();
        assert_eq!(dirs.len(), 3);
        assert!(recordings_size(&dirs[..2]) >= 4);
        let report = erase_recordings(&dirs, &[recordings.clone()], &s.guard());
        for id in meetings {
            assert!(!recordings.join(format!("{id}-20260101-101010")).exists());
        }
        for p in &theirs {
            assert!(p.exists(), "{} should stay", p.display());
        }
        assert!(report.problems.iter().any(|p| p.contains("isn't meeting")));

        // Empty now except the user's files; once they're gone it's removed too.
        for p in &theirs {
            fs::remove_file(p).unwrap();
        }
        erase_recordings(&[], &[recordings.clone()], &s.guard());
        assert!(!recordings.exists());
    }

    #[test]
    fn the_guard_refuses_roots_profiles_system_folders_and_links() {
        let s = Scratch::new("guard");
        let profile = s.0.join("Users").join("someone");
        fs::create_dir_all(profile.join("Documents")).unwrap();
        let windows = s.0.join("Windows");
        let guard = Guard::new(&[profile.clone(), profile.join("Documents")], &[windows.clone()], None);
        for root in [r"C:\", "C:", r"\\server\share\", "relative\\path", r"C:\Murmur\..\Windows"] {
            assert!(guard.may_remove(Path::new(root)).is_err(), "{root}");
            assert!(guard.may_work_in(Path::new(root)).is_err(), "{root}");
        }
        assert!(guard.may_remove(&profile).is_err());
        assert!(guard.may_work_in(&profile).is_err());
        // Nor a folder holding the profile, nor its usual folders, in any case.
        assert!(guard.may_remove(&s.0.join("Users")).is_err());
        assert!(guard.may_remove(Path::new(&profile.join("documents").to_string_lossy().to_uppercase())).is_err());
        assert!(guard.may_remove(&windows.join("System32").join("x.dll")).is_err());
        // Something of Murmur's inside the profile is fine.
        assert!(guard.may_remove(&profile.join("Murmur").join("meetings")).is_ok());

        // Junctions are never deleted or followed.
        let target = s.0.join("target");
        let file = s.put("target/me.wav");
        s.put("target/models/ggml-base.bin");
        let link = s.0.join("5-20260101-101010");
        junction(&link, &target);
        assert!(guard.may_remove(&link).is_err());
        assert!(guard.may_work_in(&link).is_err());
        let report = erase_recordings(&[(5, link.clone())], &[], &guard);
        assert!(file.exists() && link.exists(), "{:?}", report);
        let plan = plan_components(&[link.clone()], &components::layout(), &[], &guard);
        run_plan(&plan, &guard, 1);
        assert!(target.join("models/ggml-base.bin").exists());
        // A link inside a components folder isn't followed either.
        let root = s.0.join("components");
        fs::create_dir_all(&root).unwrap();
        junction(&root.join("models"), &target.join("models"));
        let plan = plan_components(&[root.clone()], &components::layout(), &[], &guard);
        run_plan(&plan, &guard, 1);
        assert!(target.join("models/ggml-base.bin").exists());
        let _ = fs::remove_dir(root.join("models"));
        let _ = fs::remove_dir(&link);
    }

    #[test]
    fn the_real_guard_protects_this_pcs_folders() {
        let guard = Guard::for_this_pc(None);
        for var in ["USERPROFILE", "APPDATA", "LOCALAPPDATA", "SystemRoot", "ProgramFiles"] {
            if let Some(path) = std::env::var_os(var) {
                assert!(guard.may_remove(Path::new(&path)).is_err(), "{var}");
            }
        }
        if let Some(root) = std::env::var_os("SystemRoot") {
            assert!(guard.may_remove(&Path::new(&root).join("System32")).is_err());
        }
        // Confined to a test profile, the real folders are out of reach.
        let s = Scratch::new("confine");
        let guard = Guard::for_this_pc(Some(&s.0));
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            assert!(guard.may_remove(&Path::new(&local).join("Murmur").join("components")).is_err());
        }
        assert!(guard.may_remove(&s.0.join("components")).is_ok());
        assert!(guard.may_remove(&s.0).is_err());
    }
}
