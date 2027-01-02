//! Online update core: GitHub Release discovery, asset matching, verified HTTPS downloads,
//! archive staging, and atomic in-place replacement with rollback.

use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::settings::UpdateChannel;

pub const RELEASES_URL: &str = "https://github.com/tenyi/MadEdit/releases/latest";
const LATEST_RELEASE_API: &str = "https://api.github.com/repos/tenyi/MadEdit/releases/latest";
const RELEASES_LIST_API: &str = "https://api.github.com/repos/tenyi/MadEdit/releases?per_page=20";
const USER_AGENT: &str = concat!("MadEdit/", env!("CARGO_PKG_VERSION"));
#[cfg(target_os = "macos")]
const MACOS_BUNDLE_ID: &str = "io.github.madedit.MadEdit";
const UPDATE_NOTICE_FILE: &str = "update-notice.json";
const MAX_REDIRECTS: usize = 5;
#[cfg_attr(target_os = "macos", allow(dead_code))]
const MAX_ARCHIVE_BYTES: u64 = 1024 * 1024 * 1024; // 1 GiB extraction safety cap
const MAX_CHECKSUM_FILE_BYTES: u64 = 16 * 1024;
const DOWNLOAD_CHUNK_SIZE: usize = 64 * 1024;
const DOWNLOAD_STALL_TIMEOUT: Duration = Duration::from_secs(60);
const STAGING_PREFIX: &str = "madedit-update-";
const UPDATER_DIR_PREFIX: &str = "madedit-updater-";
const JOB_FILE_PREFIX: &str = "job-";
const STATUS_FILE_PREFIX: &str = "status-";
const PENDING_CLEANUP_FILE: &str = "pending-cleanup.json";
const UPDATER_LOCK_FILE: &str = "updater.lock";
/// Age after which a staging folder is abandoned. Another running instance may still hold a
/// younger one ready to install.
const STALE_STAGING_SECS: u64 = 7 * 86400;

/// Target OS used for release asset selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetOs {
    MacOs,
    Windows,
    Linux,
}

/// Target CPU architecture used for release asset selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TargetArch {
    X86_64,
    Aarch64,
}

/// Runtime platform fingerprint that determines which GitHub Release asset to download.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlatformTarget {
    pub os: TargetOs,
    pub arch: TargetArch,
    pub with_dprint: bool,
    pub linux_appimage: bool,
}

impl PlatformTarget {
    /// Detects the running binary's platform, architecture, bundled-formatter variant, and
    /// AppImage packaging mode.
    pub fn current() -> Option<Self> {
        let exe = std::env::current_exe().ok();
        let with_dprint = exe.as_deref().is_some_and(has_bundled_dprint);
        let linux_appimage =
            cfg!(target_os = "linux") && exe.as_deref().and_then(running_appimage).is_some();
        Self::from_env(
            std::env::consts::OS,
            std::env::consts::ARCH,
            with_dprint,
            linux_appimage,
        )
    }

    pub fn from_env(os: &str, arch: &str, with_dprint: bool, linux_appimage: bool) -> Option<Self> {
        let os = match os {
            "macos" => TargetOs::MacOs,
            "windows" => TargetOs::Windows,
            "linux" => TargetOs::Linux,
            _ => return None,
        };
        let arch = match arch {
            "x86_64" => TargetArch::X86_64,
            "aarch64" => TargetArch::Aarch64,
            _ => return None,
        };
        Some(Self {
            os,
            arch,
            with_dprint,
            linux_appimage: matches!(os, TargetOs::Linux) && linux_appimage,
        })
    }

    /// Expected release asset filename for `version` (without leading `v`), matching the naming
    /// conventions in `scripts/make_*` and `.github/workflows/release.yml`.
    pub fn expected_asset_name(&self, version: &str) -> String {
        let dprint = if self.with_dprint { "-dprint" } else { "" };
        match self.os {
            TargetOs::MacOs => {
                let arch = match self.arch {
                    TargetArch::Aarch64 => "arm64",
                    TargetArch::X86_64 => "x86_64",
                };
                format!("MadEdit-{version}-macOS-{arch}{dprint}.dmg")
            }
            TargetOs::Windows => {
                let arch = match self.arch {
                    TargetArch::Aarch64 => "aarch64",
                    TargetArch::X86_64 => "x86_64",
                };
                format!("MadEdit-{version}-windows-{arch}{dprint}.zip")
            }
            TargetOs::Linux => {
                let arch = match self.arch {
                    TargetArch::Aarch64 => "aarch64",
                    TargetArch::X86_64 => "x86_64",
                };
                let ext = if self.linux_appimage {
                    "AppImage"
                } else {
                    "tar.gz"
                };
                format!("MadEdit-{version}-linux-{arch}{dprint}.{ext}")
            }
        }
    }
}

/// Checks whether the running binary belongs to a `-dprint` release bundle.
/// Only checks bundle/executable-relative locations, never `CARGO_MANIFEST_DIR`.
pub fn has_bundled_dprint(exe: &Path) -> bool {
    let Some(exe_dir) = exe.parent() else {
        return false;
    };
    let helper = if cfg!(windows) {
        "dprint.exe"
    } else {
        "dprint"
    };
    if exe_dir.join("../Helpers").join(helper).is_file()
        && exe_dir
            .join("../Resources/formatters/dprint.json")
            .is_file()
    {
        return true;
    }
    let dir = exe_dir.join("formatters");
    dir.join(helper).is_file() && dir.join("dprint.json").is_file()
}

/// Replacement mode passed to the updater process.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ApplyKind {
    MacApp,
    WinDir,
    LinuxDir,
    LinuxAppImage,
}

impl ApplyKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::MacApp => "mac-app",
            Self::WinDir => "win-dir",
            Self::LinuxDir => "linux-dir",
            Self::LinuxAppImage => "linux-appimage",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "mac-app" => Some(Self::MacApp),
            "win-dir" => Some(Self::WinDir),
            "linux-dir" => Some(Self::LinuxDir),
            "linux-appimage" => Some(Self::LinuxAppImage),
            _ => None,
        }
    }
}

/// Why in-place replacement is unavailable and the updater falls back to download-only mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DownloadOnlyReason {
    DevBuild,
    ReadOnlyLocation,
    MountedDiskImage,
    AppTranslocated,
    NotAppBundle,
    NotDedicatedFolder,
    SymlinkTarget,
    UnsupportedPlatform,
}

/// How an update should be applied for the current installation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InstallTarget {
    InPlace { kind: ApplyKind, target: PathBuf },
    DownloadOnly { reason: DownloadOnlyReason },
}

impl InstallTarget {
    pub fn can_replace_in_place(&self) -> bool {
        matches!(self, Self::InPlace { .. })
    }

    /// Detects whether the currently running binary can be replaced in place.
    pub fn detect_current() -> Self {
        let Ok(exe) = std::env::current_exe() else {
            return Self::DownloadOnly {
                reason: DownloadOnlyReason::UnsupportedPlatform,
            };
        };
        let appimage = running_appimage(&exe);
        let os = match std::env::consts::OS {
            "macos" => TargetOs::MacOs,
            "windows" => TargetOs::Windows,
            "linux" => TargetOs::Linux,
            _ => {
                return Self::DownloadOnly {
                    reason: DownloadOnlyReason::UnsupportedPlatform,
                };
            }
        };
        Self::detect_for(os, &exe, appimage.as_deref())
    }

    pub fn detect_for(os: TargetOs, exe: &Path, appimage: Option<&Path>) -> Self {
        if is_dev_build_path(exe) {
            return Self::DownloadOnly {
                reason: DownloadOnlyReason::DevBuild,
            };
        }
        match os {
            TargetOs::MacOs => {
                let exe_str = exe.to_string_lossy();
                if exe_str.contains("/AppTranslocation/") {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::AppTranslocated,
                    };
                }
                let Some(bundle) = macos_app_bundle_from_exe(exe) else {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::NotAppBundle,
                    };
                };
                if bundle.starts_with("/Volumes/") {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::MountedDiskImage,
                    };
                }
                if bundle.is_symlink() {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::SymlinkTarget,
                    };
                }
                let Some(parent) = bundle.parent() else {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                };
                if !is_dir_writable(parent) || !is_dir_writable(&bundle) {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                }
                Self::InPlace {
                    kind: ApplyKind::MacApp,
                    target: bundle,
                }
            }
            TargetOs::Windows => {
                let Some(dir) = exe.parent() else {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                };
                if !is_dir_writable(dir) {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                }
                if !is_dedicated_install_dir(dir) {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::NotDedicatedFolder,
                    };
                }
                Self::InPlace {
                    kind: ApplyKind::WinDir,
                    target: dir.to_path_buf(),
                }
            }
            TargetOs::Linux => {
                if let Some(appimage_path) = appimage {
                    if appimage_path.is_symlink() {
                        return Self::DownloadOnly {
                            reason: DownloadOnlyReason::SymlinkTarget,
                        };
                    }
                    let Some(parent) = appimage_path.parent() else {
                        return Self::DownloadOnly {
                            reason: DownloadOnlyReason::ReadOnlyLocation,
                        };
                    };
                    if !appimage_path.is_file() || !is_dir_writable(parent) {
                        return Self::DownloadOnly {
                            reason: DownloadOnlyReason::ReadOnlyLocation,
                        };
                    }
                    return Self::InPlace {
                        kind: ApplyKind::LinuxAppImage,
                        target: appimage_path.to_path_buf(),
                    };
                }
                let Some(dir) = exe.parent() else {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                };
                if !is_dir_writable(dir) {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::ReadOnlyLocation,
                    };
                }
                if !is_dedicated_install_dir(dir) {
                    return Self::DownloadOnly {
                        reason: DownloadOnlyReason::NotDedicatedFolder,
                    };
                }
                Self::InPlace {
                    kind: ApplyKind::LinuxDir,
                    target: dir.to_path_buf(),
                }
            }
        }
    }
}

/// The AppImage file this process runs from, if any.
fn running_appimage(exe: &Path) -> Option<PathBuf> {
    appimage_for_exe(
        exe,
        std::env::var_os("APPIMAGE"),
        std::env::var_os("APPDIR"),
    )
}

/// `APPIMAGE` is inherited by every child process, so it names our own AppImage only when `exe`
/// lives inside the `APPDIR` mount point set along with it.
fn appimage_for_exe(
    exe: &Path,
    appimage: Option<std::ffi::OsString>,
    appdir: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    let appimage = appimage.filter(|v| !v.is_empty())?;
    let appdir = PathBuf::from(appdir.filter(|v| !v.is_empty())?);
    let inside = exe.starts_with(&appdir)
        || fs::canonicalize(&appdir).is_ok_and(|real| exe.starts_with(real));
    inside.then(|| PathBuf::from(appimage))
}

/// Shared/system directory names that must never be treated as a dedicated MadEdit folder
/// purely by folder name.
const SHARED_DIR_NAMES: &[&str] = &[
    "bin",
    "sbin",
    "usr",
    "local",
    "desktop",
    "downloads",
    "documents",
    "windows",
    "system32",
    "syswow64",
    "program files",
    "program files (x86)",
    "applications",
    "tmp",
    "temp",
];

/// Whether `dir` is a dedicated MadEdit installation folder. A bare binary copied into a shared
/// folder such as `~/bin` must not have the release's `README.txt` or `install.sh` written over
/// its neighbours. Release packages ship `theme-notices` and `dictionaries`; a folder explicitly
/// named for MadEdit (for example `D:\Editor\MadEdit`) is also treated as dedicated.
fn is_dedicated_install_dir(dir: &Path) -> bool {
    if dir.join("theme-notices").is_dir() || dir.join("dictionaries").is_dir() {
        return true;
    }
    dir.file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase())
        .is_some_and(|name| name.contains("madedit") && !SHARED_DIR_NAMES.contains(&name.as_str()))
}

/// Extracts `.../MadEdit.app` from `.../MadEdit.app/Contents/MacOS/MadEdit`.
fn macos_app_bundle_from_exe(exe: &Path) -> Option<PathBuf> {
    let macos_dir = exe.parent()?;
    if macos_dir.file_name()?.to_str()? != "MacOS" {
        return None;
    }
    let contents_dir = macos_dir.parent()?;
    if contents_dir.file_name()?.to_str()? != "Contents" {
        return None;
    }
    let bundle = contents_dir.parent()?;
    if bundle.extension().and_then(|e| e.to_str()) != Some("app") {
        return None;
    }
    Some(bundle.to_path_buf())
}

/// Returns true when the executable appears to live inside a Cargo `target/` directory of a
/// source checkout, so developers running `cargo run` are never overwritten in place.
fn is_dev_build_path(exe: &Path) -> bool {
    let mut cur = exe.parent();
    while let Some(dir) = cur {
        if dir.file_name().and_then(|n| n.to_str()) == Some("target")
            && dir.parent().is_some_and(|p| p.join("Cargo.toml").is_file())
        {
            return true;
        }
        cur = dir.parent();
    }
    false
}

/// Tests real directory write access by creating and immediately removing a probe file.
fn is_dir_writable(dir: &Path) -> bool {
    if !dir.is_dir() {
        return false;
    }
    let probe_name = format!(
        ".madedit-write-probe-{}-{}",
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    let probe = dir.join(probe_name);
    match OpenOptions::new().write(true).create_new(true).open(&probe) {
        Ok(file) => {
            drop(file);
            let _ = fs::remove_file(&probe);
            true
        }
        Err(_) => false,
    }
}

/// Typed updater error translated at paint time by the UI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UpdateError {
    Network(String),
    InvalidResponse(String),
    InvalidUrl(String),
    NoMatchingAsset(String),
    MissingChecksum(String),
    ChecksumMismatch { expected: String, actual: String },
    Cancelled,
    Io(String),
    Extract(String),
    Verify(String),
}

/// Downloadable release asset paired with its `.sha256` companion file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseAsset {
    pub name: String,
    pub download_url: String,
    pub sha256_url: Option<String>,
    pub size: u64,
}

/// Parsed GitHub release metadata presented in the update dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub prerelease: bool,
    pub notes: String,
    pub html_url: String,
    pub asset: Option<ReleaseAsset>,
    pub expected_asset_name: Option<String>,
}

/// Live progress reported by the background download/prepare worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DownloadProgress {
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Preparing,
}

/// Handoff parameters for applying an already-staged in-place update on exit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InPlaceApply {
    pub tag: String,
    pub kind: ApplyKind,
    pub staged_src: PathBuf,
    pub staging_root: PathBuf,
    pub helper_exe: PathBuf,
    pub install_dst: PathBuf,
}

/// Result produced by the background download & staging worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PreparedUpdate {
    InPlace(InPlaceApply),
    Downloaded { tag: String, file_path: PathBuf },
}

/// Persistent job specification passed to the standalone `--run-updater` GUI process.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateJob {
    pub current_version: String,
    pub version: String,
    pub tag: String,
    pub asset_name: String,
    pub download_url: String,
    pub sha256_url: String,
    pub asset_size: u64,
    pub kind: ApplyKind,
    pub install_dst: PathBuf,
    pub parent_pid: u32,
    /// When true (Windows), the updater waits for `parent_pid` to exit before replacing files and
    /// relaunches MadEdit automatically on completion. When false (macOS/Linux), the updater
    /// overwrites disk files atomically while MadEdit stays open.
    pub wait_for_parent: bool,
    pub config_dir: Option<PathBuf>,
    pub status_file: PathBuf,
    pub job_file: PathBuf,
    /// Temporary directory holding the copied updater executable on Windows, cleaned up after the
    /// updated app starts.
    pub self_cleanup_dir: Option<PathBuf>,
}

/// Live phase reported by the standalone updater process via its status file and UI channel.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum UpdaterStatus {
    Starting,
    WaitingForParent,
    Downloading { downloaded: u64, total: Option<u64> },
    Verifying,
    Extracting,
    Installing,
    Installed { tag: String },
    Failed { message: String },
    Cancelled,
}

/// Action handed from `App` to `main.rs` right after `eframe::run_native` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExitHandoff {
    /// Launch the standalone updater GUI process after MadEdit closes (Windows).
    LaunchUpdater(UpdateJob),
    /// Relaunch the already-updated binary after live overwrite on macOS/Linux.
    RestartInstalled {
        kind: ApplyKind,
        install_dst: PathBuf,
        cleanup_paths: Vec<PathBuf>,
    },
    /// Legacy in-place apply handoff kept for existing tests and compatibility.
    LegacyApply(InPlaceApply),
}

/// Exclusive lock preventing two standalone updater processes from writing at once.
pub struct UpdaterLock {
    _file: File,
}

impl UpdaterLock {
    pub fn try_acquire() -> Result<Self, String> {
        let root = update_cache_root().map_err(|e| format!("{e:?}"))?;
        let lock_path = root.join(UPDATER_LOCK_FILE);
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| e.to_string())?;
        file.try_lock()
            .map_err(|_| "another MadEdit updater is already running".to_string())?;
        Ok(Self { _file: file })
    }
}

/// Builds a fresh `UpdateJob` for an `InstallTarget::InPlace` release.
pub fn build_update_job(
    release: &ReleaseInfo,
    kind: ApplyKind,
    install_dst: PathBuf,
    config_dir: Option<PathBuf>,
) -> Result<UpdateJob, UpdateError> {
    let asset = release.asset.as_ref().ok_or_else(|| {
        UpdateError::NoMatchingAsset(
            release
                .expected_asset_name
                .clone()
                .unwrap_or_else(|| release.tag.clone()),
        )
    })?;
    let sha256_url = asset
        .sha256_url
        .clone()
        .ok_or_else(|| UpdateError::MissingChecksum(format!("{}.sha256", asset.name)))?;
    validate_download_url(&asset.download_url)?;
    validate_download_url(&sha256_url)?;

    let cache_root = update_cache_root()?;
    let stamp = unique_stamp();
    let job_file = cache_root.join(format!("{JOB_FILE_PREFIX}{stamp}.json"));
    let status_file = cache_root.join(format!("{STATUS_FILE_PREFIX}{stamp}.json"));
    let wait_for_parent = matches!(kind, ApplyKind::WinDir);

    Ok(UpdateJob {
        current_version: env!("CARGO_PKG_VERSION").to_string(),
        version: release.version.clone(),
        tag: release.tag.clone(),
        asset_name: asset.name.clone(),
        download_url: asset.download_url.clone(),
        sha256_url,
        asset_size: asset.size,
        kind,
        install_dst,
        parent_pid: std::process::id(),
        wait_for_parent,
        config_dir,
        status_file,
        job_file,
        self_cleanup_dir: None,
    })
}

fn unique_stamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    format!("{secs}-{}", std::process::id())
}

pub fn write_update_job(job: &UpdateJob) -> io::Result<()> {
    create_parent(&job.job_file)?;
    let data = serde_json::to_vec_pretty(job).map_err(io::Error::other)?;
    fs::write(&job.job_file, data)
}

pub fn read_update_job(path: &Path) -> Result<UpdateJob, String> {
    let data = fs::read(path).map_err(|e| format!("read update job: {e}"))?;
    serde_json::from_slice(&data).map_err(|e| format!("parse update job: {e}"))
}

pub fn write_updater_status(path: &Path, status: &UpdaterStatus) {
    let _ = create_parent(path);
    let Ok(data) = serde_json::to_vec(status) else {
        return;
    };
    let tmp = path.with_extension("tmp");
    if fs::write(&tmp, &data).is_ok() && fs::rename(&tmp, path).is_err() {
        let _ = fs::write(path, &data);
        let _ = fs::remove_file(&tmp);
    }
}

pub fn read_updater_status(path: &Path) -> Option<UpdaterStatus> {
    let data = fs::read(path).ok()?;
    serde_json::from_slice(&data).ok()
}

/// Spawns the standalone `--run-updater` GUI process.
///
/// On Windows, copies the running executable into a temporary cache directory first so the
/// updater itself does not hold a file lock on `install_dst\MadEdit.exe`.
/// On macOS and Linux, spawns `current_exe()` directly because atomic `rename` overwrites files
/// cleanly while the running binary stays open.
pub fn spawn_updater_process(job: &UpdateJob) -> io::Result<std::process::Child> {
    let mut job = job.clone();
    let current_exe = std::env::current_exe()?;
    let launch_exe = if cfg!(windows) {
        let cache_root = update_cache_root().map_err(|e| io::Error::other(format!("{e:?}")))?;
        let dir = cache_root.join(format!("{UPDATER_DIR_PREFIX}{}", unique_stamp()));
        fs::create_dir_all(&dir)?;
        let copied = dir.join("MadEdit-updater.exe");
        fs::copy(&current_exe, &copied)?;
        job.self_cleanup_dir = Some(dir);
        copied
    } else {
        current_exe
    };

    write_update_job(&job)?;
    write_updater_status(&job.status_file, &UpdaterStatus::Starting);

    let mut cmd = Command::new(&launch_exe);
    cmd.arg("--run-updater").arg(&job.job_file);
    cmd.spawn()
}

/// Executes a standalone updater job: optionally waits for the parent process (Windows), downloads
/// and SHA-256 verifies the package, extracts/verifies it, atomically replaces the installation
/// with rollback, writes notices/cleanup records, and returns paths eligible for cleanup.
pub fn execute_updater_job(
    job: &UpdateJob,
    cancel: Arc<AtomicBool>,
    mut on_status: impl FnMut(UpdaterStatus),
) -> Result<Vec<PathBuf>, UpdateError> {
    fn emit(status_file: &Path, on_status: &mut dyn FnMut(UpdaterStatus), status: UpdaterStatus) {
        write_updater_status(status_file, &status);
        on_status(status);
    }

    validate_download_url(&job.download_url)?;
    validate_download_url(&job.sha256_url)?;

    if job.wait_for_parent {
        emit(
            &job.status_file,
            &mut on_status,
            UpdaterStatus::WaitingForParent,
        );
        if !wait_for_process_exit_cancellable(job.parent_pid, Duration::from_secs(30), &cancel) {
            return Err(UpdateError::Cancelled);
        }
        if is_process_alive(job.parent_pid) {
            return Err(UpdateError::Io(
                "MadEdit is still running; please close all MadEdit windows and retry.".into(),
            ));
        }
        if let Some(dir) = &job.config_dir {
            wait_for_instance_lock_release(dir, Duration::from_secs(5));
        }
    }

    if cancel.load(Ordering::Relaxed) {
        return Err(UpdateError::Cancelled);
    }

    let cache_root = update_cache_root()?;
    let staging_root = cache_root.join(format!(
        "{STAGING_PREFIX}{}-{}",
        sanitize_segment(&job.version),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    ));
    if staging_root.exists() {
        let _ = fs::remove_dir_all(&staging_root);
    }
    fs::create_dir_all(&staging_root).map_err(|e| UpdateError::Io(e.to_string()))?;

    let result = (|| -> Result<Vec<PathBuf>, UpdateError> {
        let agent = download_agent();
        let total_hint = (job.asset_size > 0).then_some(job.asset_size);
        emit(
            &job.status_file,
            &mut on_status,
            UpdaterStatus::Downloading {
                downloaded: 0,
                total: total_hint,
            },
        );
        let expected_sha = fetch_expected_sha256(&agent, &job.sha256_url, &job.asset_name)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }

        let archive_path = staging_root.join(&job.asset_name);
        let mut last_status_write = Instant::now() - Duration::from_secs(1);
        let actual_sha = download_and_hash(
            &agent,
            &job.download_url,
            &archive_path,
            Some(job.asset_size),
            &cancel,
            &mut |progress| {
                if let DownloadProgress::Downloading { downloaded, total } = progress {
                    let st = UpdaterStatus::Downloading { downloaded, total };
                    if last_status_write.elapsed() >= Duration::from_millis(200) {
                        write_updater_status(&job.status_file, &st);
                        last_status_write = Instant::now();
                    }
                    on_status(st);
                }
            },
        )?;

        emit(&job.status_file, &mut on_status, UpdaterStatus::Verifying);
        if actual_sha != expected_sha {
            return Err(UpdateError::ChecksumMismatch {
                expected: expected_sha,
                actual: actual_sha,
            });
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }

        emit(&job.status_file, &mut on_status, UpdaterStatus::Extracting);
        let (staged_src, _helper_exe) = stage_package(job.kind, &archive_path, &staging_root)?;
        if job.kind != ApplyKind::LinuxAppImage {
            let _ = fs::remove_file(&archive_path);
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }

        emit(&job.status_file, &mut on_status, UpdaterStatus::Installing);
        let mut cleanup_paths = vec![staging_root.clone(), job.job_file.clone()];
        if let Some(self_dir) = &job.self_cleanup_dir {
            cleanup_paths.push(self_dir.clone());
        }
        let apply_result = match job.kind {
            ApplyKind::MacApp => {
                apply_macos_bundle(&staged_src, &job.install_dst, &mut cleanup_paths)
            }
            ApplyKind::WinDir | ApplyKind::LinuxDir => {
                apply_directory_install(&staged_src, &job.install_dst, &mut cleanup_paths)
            }
            ApplyKind::LinuxAppImage => apply_linux_appimage(&staged_src, &job.install_dst),
        };
        if let Err(err) = apply_result {
            return Err(UpdateError::Io(err));
        }

        // Remove the staging folder immediately on Unix live-overwrite (keep only backup dir
        // until the running parent exits).
        if !job.wait_for_parent {
            let _ = remove_path_if_exists(&staging_root);
            let _ = remove_path_if_exists(&job.job_file);
            let mut deferred = cleanup_paths
                .iter()
                .filter(|p| *p != &staging_root && *p != &job.job_file)
                .cloned()
                .collect::<Vec<_>>();
            deferred.push(job.status_file.clone());
            record_pending_cleanup(job.parent_pid, &deferred);
            cleanup_paths = deferred;
        } else {
            cleanup_paths.push(job.status_file.clone());
            if let Some(dir) = &job.config_dir {
                write_update_notice(
                    dir,
                    &UpdateNotice::Updated {
                        version: job.tag.clone(),
                    },
                );
            }
        }

        emit(
            &job.status_file,
            &mut on_status,
            UpdaterStatus::Installed {
                tag: job.tag.clone(),
            },
        );
        Ok(cleanup_paths)
    })();

    if let Err(ref err) = result {
        remove_staging(&staging_root);
        let st = match err {
            UpdateError::Cancelled => UpdaterStatus::Cancelled,
            other => UpdaterStatus::Failed {
                message: format!("{other:?}"),
            },
        };
        write_updater_status(&job.status_file, &st);
    }
    result
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct PendingCleanupEntry {
    pid: u32,
    paths: Vec<PathBuf>,
}

fn record_pending_cleanup(pid: u32, paths: &[PathBuf]) {
    if paths.is_empty() {
        return;
    }
    let Ok(root) = update_cache_root() else {
        return;
    };
    record_pending_cleanup_in(&root, pid, paths);
}

fn record_pending_cleanup_in(root: &Path, pid: u32, paths: &[PathBuf]) {
    let manifest = root.join(PENDING_CLEANUP_FILE);
    let mut entries: Vec<PendingCleanupEntry> = fs::read(&manifest)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    entries.push(PendingCleanupEntry {
        pid,
        paths: paths.to_vec(),
    });
    if let Ok(json) = serde_json::to_vec(&entries) {
        let _ = fs::write(&manifest, json);
    }
}

fn sweep_pending_cleanup_in(root: &Path) {
    let manifest = root.join(PENDING_CLEANUP_FILE);
    let Ok(data) = fs::read(&manifest) else {
        return;
    };
    let Ok(entries) = serde_json::from_slice::<Vec<PendingCleanupEntry>>(&data) else {
        let _ = fs::remove_file(&manifest);
        return;
    };
    let mut keep = Vec::new();
    for entry in entries {
        if entry.pid != 0 && is_process_alive(entry.pid) {
            keep.push(entry);
            continue;
        }
        for path in &entry.paths {
            if is_safe_cleanup_path(path, root) {
                let _ = remove_path_if_exists(path);
            }
        }
    }
    if keep.is_empty() {
        let _ = fs::remove_file(&manifest);
    } else if let Ok(json) = serde_json::to_vec(&keep) {
        let _ = fs::write(&manifest, json);
    }
}

/// Startup notice persisted across an update restart.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum UpdateNotice {
    Updated { version: String },
    Failed { detail: String },
}

pub fn write_update_notice(config_dir: &Path, notice: &UpdateNotice) {
    let _ = fs::create_dir_all(config_dir);
    if let Ok(json) = serde_json::to_vec(notice) {
        let _ = fs::write(config_dir.join(UPDATE_NOTICE_FILE), json);
    }
}

pub fn take_update_notice(config_dir: &Path) -> Option<UpdateNotice> {
    let path = config_dir.join(UPDATE_NOTICE_FILE);
    let data = fs::read(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_slice(&data).ok()
}

#[derive(Debug, Deserialize)]
struct ApiRelease {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    html_url: Option<String>,
    #[serde(default)]
    assets: Vec<ApiAsset>,
}

#[derive(Debug, Deserialize)]
struct ApiAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    size: u64,
}

/// Validates that a download URL uses HTTPS on GitHub's official release hosts.
pub fn validate_download_url(url: &str) -> Result<(), UpdateError> {
    let rest = url
        .strip_prefix("https://")
        .ok_or_else(|| UpdateError::InvalidUrl(url.to_string()))?;
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty()
        || authority.contains('@')
        || authority.contains(':')
        || authority.contains('?')
        || authority.contains('#')
        || authority.chars().any(char::is_whitespace)
    {
        return Err(UpdateError::InvalidUrl(url.to_string()));
    }
    let host = authority.to_ascii_lowercase();
    let valid_chars = host
        .bytes()
        .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-');
    let allowed_host = host == "github.com"
        || (host.ends_with(".githubusercontent.com")
            && host.len() > ".githubusercontent.com".len()
            && !host.starts_with('.'));
    if !valid_chars || !allowed_host {
        return Err(UpdateError::InvalidUrl(url.to_string()));
    }
    Ok(())
}

/// Parses a `.sha256` file generated by `shasum -a 256`, `sha256sum`, or PowerShell `Get-FileHash`.
pub fn parse_sha256_file(text: &str, expected_filename: &str) -> Result<String, UpdateError> {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .ok_or_else(|| UpdateError::InvalidResponse("empty sha256 file".into()))?;
    let mut parts = line.split_whitespace();
    let hash = parts
        .next()
        .ok_or_else(|| UpdateError::InvalidResponse("missing hash".into()))?;
    if hash.len() != 64 || !hash.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(UpdateError::InvalidResponse(format!(
            "invalid sha256 digest: {hash}"
        )));
    }
    if let Some(raw_name) = parts.next() {
        let name = raw_name.trim_start_matches('*');
        let base = Path::new(name)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(name);
        if base != expected_filename {
            return Err(UpdateError::InvalidResponse(format!(
                "sha256 filename mismatch: expected {expected_filename}, got {base}"
            )));
        }
    }
    Ok(hash.to_ascii_lowercase())
}

fn select_release(
    releases: Vec<ApiRelease>,
    current: &str,
    channel: UpdateChannel,
    target: Option<PlatformTarget>,
) -> Result<Option<ReleaseInfo>, UpdateError> {
    let local =
        semver::Version::parse(current).map_err(|e| UpdateError::InvalidResponse(e.to_string()))?;
    let mut best: Option<(semver::Version, ApiRelease)> = None;
    for rel in releases {
        if rel.draft {
            continue;
        }
        let raw_ver = rel.tag_name.strip_prefix('v').unwrap_or(&rel.tag_name);
        let Ok(remote) = semver::Version::parse(raw_ver) else {
            continue;
        };
        if channel == UpdateChannel::Stable && (rel.prerelease || !remote.pre.is_empty()) {
            continue;
        }
        if remote <= local {
            continue;
        }
        if best.as_ref().is_none_or(|(v, _)| &remote > v) {
            best = Some((remote, rel));
        }
    }
    Ok(best.map(|(ver, rel)| build_release_info(rel, &ver.to_string(), target)))
}

fn build_release_info(
    rel: ApiRelease,
    version: &str,
    target: Option<PlatformTarget>,
) -> ReleaseInfo {
    let expected = target.map(|t| t.expected_asset_name(version));
    let asset = expected.as_deref().and_then(|expected_name| {
        let primary = rel.assets.iter().find(|a| a.name == expected_name)?;
        let sha_name = format!("{expected_name}.sha256");
        let sha256_url = rel
            .assets
            .iter()
            .find(|a| a.name == sha_name)
            .map(|a| a.browser_download_url.clone());
        Some(ReleaseAsset {
            name: primary.name.clone(),
            download_url: primary.browser_download_url.clone(),
            sha256_url,
            size: primary.size,
        })
    });
    let notes = rel
        .body
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .trim()
        .to_string();
    let html_url = rel
        .html_url
        .filter(|u| validate_download_url(u).is_ok())
        .unwrap_or_else(|| RELEASES_URL.to_string());
    ReleaseInfo {
        tag: rel.tag_name,
        version: version.to_string(),
        prerelease: rel.prerelease,
        notes,
        html_url,
        asset,
        expected_asset_name: expected,
    }
}

/// Checks GitHub Releases for an update matching `channel` and the current platform.
pub fn fetch_latest_release(channel: UpdateChannel) -> Result<Option<ReleaseInfo>, UpdateError> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .timeout_global(Some(Duration::from_secs(15)))
        .build()
        .into();
    let url = match channel {
        UpdateChannel::Stable => LATEST_RELEASE_API,
        UpdateChannel::Prerelease => RELEASES_LIST_API,
    };
    let body = agent
        .get(url)
        .header("User-Agent", USER_AGENT)
        .header("Accept", "application/vnd.github+json")
        .call()
        .map_err(|e| UpdateError::Network(e.to_string()))?
        .body_mut()
        .read_to_string()
        .map_err(|e| UpdateError::Network(e.to_string()))?;

    let releases: Vec<ApiRelease> = match channel {
        UpdateChannel::Stable => {
            let single: ApiRelease = serde_json::from_str(&body)
                .map_err(|e| UpdateError::InvalidResponse(e.to_string()))?;
            vec![single]
        }
        UpdateChannel::Prerelease => {
            serde_json::from_str(&body).map_err(|e| UpdateError::InvalidResponse(e.to_string()))?
        }
    };
    select_release(
        releases,
        env!("CARGO_PKG_VERSION"),
        channel,
        PlatformTarget::current(),
    )
}

/// Performs an HTTPS GET while validating every redirect hop against `validate_download_url`.
fn validated_get(
    agent: &ureq::Agent,
    initial_url: &str,
) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
    let mut url = initial_url.to_string();
    for _ in 0..=MAX_REDIRECTS {
        validate_download_url(&url)?;
        let resp = agent
            .get(&url)
            .header("User-Agent", USER_AGENT)
            .call()
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        let status = resp.status().as_u16();
        if matches!(status, 301 | 302 | 303 | 307 | 308) {
            let location = resp
                .headers()
                .get("location")
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| UpdateError::Network(format!("HTTP {status} without Location")))?;
            url = location.to_string();
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(UpdateError::Network(format!("HTTP {status}")));
        }
        return Ok(resp);
    }
    Err(UpdateError::Network("too many redirects".into()))
}

fn download_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        // Detects a stalled connection. `timeout_recv_body` would cap the whole download.
        .timeout_per_read(Some(DOWNLOAD_STALL_TIMEOUT))
        .build()
        .into()
}

fn fetch_expected_sha256(
    agent: &ureq::Agent,
    sha256_url: &str,
    asset_name: &str,
) -> Result<String, UpdateError> {
    let mut resp = validated_get(agent, sha256_url)?;
    let mut buf = Vec::new();
    resp.body_mut()
        .as_reader()
        .take(MAX_CHECKSUM_FILE_BYTES)
        .read_to_end(&mut buf)
        .map_err(|e| UpdateError::Network(e.to_string()))?;
    let text = String::from_utf8(buf).map_err(|e| UpdateError::InvalidResponse(e.to_string()))?;
    parse_sha256_file(&text, asset_name)
}

fn download_and_hash(
    agent: &ureq::Agent,
    url: &str,
    dest: &Path,
    known_size: Option<u64>,
    cancel: &AtomicBool,
    on_progress: &mut dyn FnMut(DownloadProgress),
) -> Result<String, UpdateError> {
    let mut resp = validated_get(agent, url)?;
    let header_len = resp
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse::<u64>().ok());
    let total = header_len.or(known_size.filter(|&n| n > 0));
    let mut file = File::create(dest).map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut reader = resp.body_mut().as_reader();
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; DOWNLOAD_CHUNK_SIZE];
    let mut downloaded = 0u64;
    let mut last_report = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(dest);
            return Err(UpdateError::Cancelled);
        }
        let n = reader
            .read(&mut buf)
            .map_err(|e| UpdateError::Network(e.to_string()))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| UpdateError::Io(e.to_string()))?;
        hasher.update(&buf[..n]);
        downloaded += n as u64;
        if last_report.elapsed() >= Duration::from_millis(80) {
            on_progress(DownloadProgress::Downloading { downloaded, total });
            last_report = Instant::now();
        }
    }
    file.flush().map_err(|e| UpdateError::Io(e.to_string()))?;
    on_progress(DownloadProgress::Downloading { downloaded, total });
    Ok(format!("{:x}", hasher.finalize()))
}

fn updates_cache_path() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(std::env::temp_dir)
        .join("MadEdit")
        .join("updates")
}

/// Creation time encoded in a staging folder name (`madedit-update-<version>-<unix seconds>`).
fn staging_stamp(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?.strip_prefix(STAGING_PREFIX)?;
    name.rsplit_once('-')?.1.parse().ok()
}

/// Creation time encoded in a standalone updater temp folder (`madedit-updater-<secs>-<pid>`)
/// or job/status file (`job-<secs>-<pid>.json` / `status-<secs>-<pid>.json`).
fn updater_artifact_stamp(path: &Path) -> Option<u64> {
    let name = path.file_name()?.to_str()?;
    let body = if let Some(rest) = name.strip_prefix(UPDATER_DIR_PREFIX) {
        rest
    } else if let Some(rest) = name
        .strip_prefix(JOB_FILE_PREFIX)
        .or_else(|| name.strip_prefix(STATUS_FILE_PREFIX))
    {
        rest.strip_suffix(".json")?
    } else {
        return None;
    };
    let (secs, pid) = body.split_once('-')?;
    if !pid.is_empty() && pid.bytes().all(|b| b.is_ascii_digit()) {
        secs.parse().ok()
    } else {
        None
    }
}

fn remove_staging(path: &Path) {
    if staging_stamp(path).is_none() {
        return;
    }
    // Quitting while a DMG was being unpacked can leave it mounted inside the folder.
    #[cfg(target_os = "macos")]
    {
        let mount = path.join("dmg-mount");
        if mount.is_dir() {
            drop(DmgMountGuard(mount));
        }
    }
    let _ = fs::remove_dir_all(path);
}

/// Deletes the staged files of an update that will not be applied. A verified package saved to
/// the user's Downloads folder is theirs and stays.
pub fn discard_prepared(prepared: &PreparedUpdate) {
    if let PreparedUpdate::InPlace(apply) = prepared {
        remove_staging(&apply.staging_root);
    }
}

/// Removes staging folders and deferred backups abandoned by earlier runs.
pub fn sweep_stale_staging() {
    let root = updates_cache_path();
    sweep_pending_cleanup_in(&root);
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    sweep_stale_staging_in(&root, now);
}

fn sweep_stale_staging_in(root: &Path, now: u64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for path in entries.filter_map(Result::ok).map(|e| e.path()) {
        if staging_stamp(&path).is_some_and(|t| now.saturating_sub(t) > STALE_STAGING_SECS) {
            remove_staging(&path);
        } else if updater_artifact_stamp(&path)
            .is_some_and(|t| now.saturating_sub(t) > STALE_STAGING_SECS)
        {
            let _ = remove_path_if_exists(&path);
        }
    }
}

fn update_cache_root() -> Result<PathBuf, UpdateError> {
    let base = updates_cache_path();
    fs::create_dir_all(&base).map_err(|e| UpdateError::Io(e.to_string()))?;
    Ok(base)
}

fn user_download_dir() -> PathBuf {
    dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// Downloads, SHA-256 verifies, and stages an update package.
///
/// For `InstallTarget::InPlace`, extracts/verifies the package into a staging directory and
/// returns `PreparedUpdate::InPlace`. For `InstallTarget::DownloadOnly`, moves the verified
/// archive into the user's Downloads folder and returns `PreparedUpdate::Downloaded`.
pub fn download_and_prepare(
    release: &ReleaseInfo,
    install_target: &InstallTarget,
    cancel: Arc<AtomicBool>,
    mut on_progress: impl FnMut(DownloadProgress),
) -> Result<PreparedUpdate, UpdateError> {
    let asset = release.asset.as_ref().ok_or_else(|| {
        UpdateError::NoMatchingAsset(
            release
                .expected_asset_name
                .clone()
                .unwrap_or_else(|| release.tag.clone()),
        )
    })?;
    let sha256_url = asset
        .sha256_url
        .as_deref()
        .ok_or_else(|| UpdateError::MissingChecksum(format!("{}.sha256", asset.name)))?;

    let cache_root = update_cache_root()?;
    let staging_root = cache_root.join(format!(
        "{STAGING_PREFIX}{}-{}",
        sanitize_segment(&release.version),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs()
    ));
    if staging_root.exists() {
        let _ = fs::remove_dir_all(&staging_root);
    }
    fs::create_dir_all(&staging_root).map_err(|e| UpdateError::Io(e.to_string()))?;

    let result = (|| {
        let agent = download_agent();
        on_progress(DownloadProgress::Downloading {
            downloaded: 0,
            total: (asset.size > 0).then_some(asset.size),
        });
        let expected_sha = fetch_expected_sha256(&agent, sha256_url, &asset.name)?;
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }

        let archive_path = staging_root.join(&asset.name);
        let actual_sha = download_and_hash(
            &agent,
            &asset.download_url,
            &archive_path,
            Some(asset.size),
            &cancel,
            &mut on_progress,
        )?;
        on_progress(DownloadProgress::Verifying);
        if actual_sha != expected_sha {
            return Err(UpdateError::ChecksumMismatch {
                expected: expected_sha,
                actual: actual_sha,
            });
        }
        if cancel.load(Ordering::Relaxed) {
            return Err(UpdateError::Cancelled);
        }

        on_progress(DownloadProgress::Preparing);
        match install_target {
            InstallTarget::DownloadOnly { .. } => {
                let downloads = user_download_dir();
                fs::create_dir_all(&downloads).map_err(|e| UpdateError::Io(e.to_string()))?;
                let dest = unique_download_path(&downloads, &asset.name);
                move_file_across_fs(&archive_path, &dest)
                    .map_err(|e| UpdateError::Io(e.to_string()))?;
                let _ = fs::remove_dir_all(&staging_root);
                Ok(PreparedUpdate::Downloaded {
                    tag: release.tag.clone(),
                    file_path: dest,
                })
            }
            InstallTarget::InPlace { kind, target } => {
                let (staged_src, helper_exe) = stage_package(*kind, &archive_path, &staging_root)?;
                if cancel.load(Ordering::Relaxed) {
                    return Err(UpdateError::Cancelled);
                }
                // Remove the downloaded archive once extracted (except AppImage where the file is
                // the staged payload itself).
                if *kind != ApplyKind::LinuxAppImage {
                    let _ = fs::remove_file(&archive_path);
                }
                Ok(PreparedUpdate::InPlace(InPlaceApply {
                    tag: release.tag.clone(),
                    kind: *kind,
                    staged_src,
                    staging_root: staging_root.clone(),
                    helper_exe,
                    install_dst: target.clone(),
                }))
            }
        }
    })();

    if result.is_err() {
        let _ = fs::remove_dir_all(&staging_root);
    }
    result
}

fn sanitize_segment(s: &str) -> String {
    s.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .collect()
}

fn unique_download_path(dir: &Path, filename: &str) -> PathBuf {
    let candidate = dir.join(filename);
    if !candidate.exists() {
        return candidate;
    }
    let stem = Path::new(filename)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(filename);
    let ext = Path::new(filename)
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    for i in 1..=999 {
        let p = dir.join(format!("{stem} ({i}){ext}"));
        if !p.exists() {
            return p;
        }
    }
    candidate
}

/// Validates an archive member relative path to prevent zip-slip / path traversal.
#[cfg_attr(target_os = "macos", allow(dead_code))]
pub fn safe_archive_rel_path(path: &Path) -> Option<PathBuf> {
    let mut clean = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::Normal(part) => clean.push(part),
            Component::CurDir => {}
            Component::ParentDir | Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    (!clean.as_os_str().is_empty()).then_some(clean)
}

fn stage_package(
    kind: ApplyKind,
    archive: &Path,
    staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    match kind {
        ApplyKind::MacApp => stage_macos_dmg(archive, staging_root),
        ApplyKind::WinDir => stage_windows_zip(archive, staging_root),
        ApplyKind::LinuxDir => stage_linux_tar_gz(archive, staging_root),
        ApplyKind::LinuxAppImage => stage_linux_appimage(archive, staging_root),
    }
}

#[cfg(target_os = "macos")]
struct DmgMountGuard(PathBuf);

#[cfg(target_os = "macos")]
impl Drop for DmgMountGuard {
    fn drop(&mut self) {
        let _ = Command::new("hdiutil")
            .args(["detach", "-quiet", "-force"])
            .arg(&self.0)
            .status();
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[cfg(target_os = "macos")]
fn stage_macos_dmg(archive: &Path, staging_root: &Path) -> Result<(PathBuf, PathBuf), UpdateError> {
    let mount_dir = staging_root.join("dmg-mount");
    fs::create_dir_all(&mount_dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let attach = Command::new("hdiutil")
        .args([
            "attach",
            "-nobrowse",
            "-readonly",
            "-noautoopen",
            "-mountpoint",
        ])
        .arg(&mount_dir)
        .arg(archive)
        .output()
        .map_err(|e| UpdateError::Extract(format!("hdiutil attach: {e}")))?;
    if !attach.status.success() {
        let _ = fs::remove_dir_all(&mount_dir);
        let stderr = String::from_utf8_lossy(&attach.stderr).trim().to_string();
        return Err(UpdateError::Extract(format!(
            "hdiutil attach failed: {stderr}"
        )));
    }
    let _guard = DmgMountGuard(mount_dir.clone());

    let mounted_app = mount_dir.join("MadEdit.app");
    if !mounted_app.is_dir() || mounted_app.is_symlink() {
        return Err(UpdateError::Verify(
            "DMG does not contain MadEdit.app".into(),
        ));
    }
    verify_macos_bundle_id(&mounted_app)?;

    let staged_app = staging_root.join("MadEdit.app");
    let copy = Command::new("ditto")
        .arg("--noqtn")
        .arg(&mounted_app)
        .arg(&staged_app)
        .output()
        .map_err(|e| UpdateError::Extract(format!("ditto: {e}")))?;
    if !copy.status.success() {
        let stderr = String::from_utf8_lossy(&copy.stderr).trim().to_string();
        return Err(UpdateError::Extract(format!("ditto failed: {stderr}")));
    }

    let verify = Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(&staged_app)
        .output()
        .map_err(|e| UpdateError::Verify(format!("codesign: {e}")))?;
    if !verify.status.success() {
        let stderr = String::from_utf8_lossy(&verify.stderr).trim().to_string();
        return Err(UpdateError::Verify(format!(
            "codesign verification failed: {stderr}"
        )));
    }
    let helper_exe = staged_app.join("Contents/MacOS/MadEdit");
    if !helper_exe.is_file() {
        return Err(UpdateError::Verify(
            "staged bundle missing Contents/MacOS/MadEdit".into(),
        ));
    }
    Ok((staged_app, helper_exe))
}

#[cfg(not(target_os = "macos"))]
fn stage_macos_dmg(
    _archive: &Path,
    _staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    Err(UpdateError::Extract(
        "macOS DMG staging is only supported on macOS".into(),
    ))
}

#[cfg(target_os = "macos")]
fn verify_macos_bundle_id(bundle: &Path) -> Result<(), UpdateError> {
    let plist = bundle.join("Contents/Info.plist");
    let out = Command::new("plutil")
        .args(["-extract", "CFBundleIdentifier", "raw", "-o", "-"])
        .arg(&plist)
        .output()
        .map_err(|e| UpdateError::Verify(format!("plutil: {e}")))?;
    if !out.status.success() {
        return Err(UpdateError::Verify(
            "missing CFBundleIdentifier in Info.plist".into(),
        ));
    }
    let id = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if id != MACOS_BUNDLE_ID {
        return Err(UpdateError::Verify(format!(
            "unexpected bundle identifier: {id}"
        )));
    }
    Ok(())
}

#[cfg(windows)]
fn stage_windows_zip(
    archive: &Path,
    staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    let extract_dir = staging_root.join("payload");
    fs::create_dir_all(&extract_dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let file = File::open(archive).map_err(|e| UpdateError::Io(e.to_string()))?;
    let mut zip = zip::ZipArchive::new(file).map_err(|e| UpdateError::Extract(e.to_string()))?;
    let mut total_written = 0u64;

    for i in 0..zip.len() {
        let entry = zip
            .by_index(i)
            .map_err(|e| UpdateError::Extract(e.to_string()))?;
        if entry.is_symlink() {
            return Err(UpdateError::Verify(
                "refusing symlink inside update zip".into(),
            ));
        }
        let Some(rel) = entry
            .enclosed_name()
            .and_then(|p| safe_archive_rel_path(p.as_path()))
        else {
            return Err(UpdateError::Verify("unsafe path inside update zip".into()));
        };
        let out_path = extract_dir.join(&rel);
        if entry.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| UpdateError::Io(e.to_string()))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| UpdateError::Io(e.to_string()))?;
            }
            let mut out = File::create(&out_path).map_err(|e| UpdateError::Io(e.to_string()))?;
            let mut limited = entry.take(MAX_ARCHIVE_BYTES.saturating_sub(total_written) + 1);
            let n = io::copy(&mut limited, &mut out)
                .map_err(|e| UpdateError::Extract(e.to_string()))?;
            total_written = total_written.saturating_add(n);
            if total_written > MAX_ARCHIVE_BYTES {
                return Err(UpdateError::Verify(
                    "update archive exceeds size limit".into(),
                ));
            }
        }
    }

    let root = unwrap_single_subdir(&extract_dir, "MadEdit.exe")
        .ok_or_else(|| UpdateError::Verify("zip does not contain MadEdit.exe".into()))?;
    let helper_exe = root.join("MadEdit.exe");
    Ok((root, helper_exe))
}

#[cfg(not(windows))]
fn stage_windows_zip(
    _archive: &Path,
    _staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    Err(UpdateError::Extract(
        "Windows ZIP staging is only supported on Windows".into(),
    ))
}

#[cfg(target_os = "linux")]
fn stage_linux_tar_gz(
    archive: &Path,
    staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    use std::os::unix::fs::PermissionsExt;

    let extract_dir = staging_root.join("payload");
    fs::create_dir_all(&extract_dir).map_err(|e| UpdateError::Io(e.to_string()))?;
    let file = File::open(archive).map_err(|e| UpdateError::Io(e.to_string()))?;
    let gz = flate2::read::GzDecoder::new(file);
    let mut tar = tar::Archive::new(gz);
    let mut total_written = 0u64;

    for entry in tar
        .entries()
        .map_err(|e| UpdateError::Extract(e.to_string()))?
    {
        let entry = entry.map_err(|e| UpdateError::Extract(e.to_string()))?;
        let entry_type = entry.header().entry_type();
        let path = entry
            .path()
            .map_err(|e| UpdateError::Extract(e.to_string()))?;
        let Some(rel) = safe_archive_rel_path(path.as_ref()) else {
            return Err(UpdateError::Verify(
                "unsafe path inside update archive".into(),
            ));
        };
        let out_path = extract_dir.join(&rel);
        if entry_type.is_dir() {
            fs::create_dir_all(&out_path).map_err(|e| UpdateError::Io(e.to_string()))?;
        } else if entry_type.is_file() {
            let mode = entry.header().mode().unwrap_or(0o644) & 0o777;
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent).map_err(|e| UpdateError::Io(e.to_string()))?;
            }
            let mut out = File::create(&out_path).map_err(|e| UpdateError::Io(e.to_string()))?;
            let mut limited = entry.take(MAX_ARCHIVE_BYTES.saturating_sub(total_written) + 1);
            let n = io::copy(&mut limited, &mut out)
                .map_err(|e| UpdateError::Extract(e.to_string()))?;
            total_written = total_written.saturating_add(n);
            if total_written > MAX_ARCHIVE_BYTES {
                return Err(UpdateError::Verify(
                    "update archive exceeds size limit".into(),
                ));
            }
            let _ = fs::set_permissions(&out_path, fs::Permissions::from_mode(mode));
        } else {
            return Err(UpdateError::Verify(
                "refusing special entry inside update archive".into(),
            ));
        }
    }

    let root = unwrap_single_subdir(&extract_dir, "MadEdit")
        .ok_or_else(|| UpdateError::Verify("archive does not contain MadEdit".into()))?;
    let helper_exe = root.join("MadEdit");
    let _ = fs::set_permissions(&helper_exe, fs::Permissions::from_mode(0o755));
    Ok((root, helper_exe))
}

#[cfg(not(target_os = "linux"))]
fn stage_linux_tar_gz(
    _archive: &Path,
    _staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    Err(UpdateError::Extract(
        "Linux tar.gz staging is only supported on Linux".into(),
    ))
}

#[cfg(target_os = "linux")]
fn stage_linux_appimage(
    archive: &Path,
    _staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(archive, fs::Permissions::from_mode(0o755))
        .map_err(|e| UpdateError::Io(e.to_string()))?;
    Ok((archive.to_path_buf(), archive.to_path_buf()))
}

#[cfg(not(target_os = "linux"))]
fn stage_linux_appimage(
    _archive: &Path,
    _staging_root: &Path,
) -> Result<(PathBuf, PathBuf), UpdateError> {
    Err(UpdateError::Extract(
        "AppImage staging is only supported on Linux".into(),
    ))
}

/// Finds the extracted root containing `exe_name`, either directly in `dir` or inside a single
/// top-level versioned folder (such as `MadEdit-0.6.16-linux-x86_64/`).
#[cfg_attr(target_os = "macos", allow(dead_code))]
fn unwrap_single_subdir(dir: &Path, exe_name: &str) -> Option<PathBuf> {
    if dir.join(exe_name).is_file() {
        return Some(dir.to_path_buf());
    }
    let mut dirs = fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.is_dir());
    let first = dirs.next()?;
    if dirs.next().is_none() && first.join(exe_name).is_file() {
        return Some(first);
    }
    None
}

/// CLI payload for the `--apply-update` internal handoff subcommand.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApplyArgs {
    pub pid: u32,
    pub kind: ApplyKind,
    pub src: PathBuf,
    pub dst: PathBuf,
    pub staging_root: PathBuf,
    pub tag: String,
    pub config_dir: Option<PathBuf>,
}

/// Internal startup action parsed from command-line arguments before GUI/single-instance init.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupUpdateCmd {
    RunUpdater(PathBuf),
    Apply(ApplyArgs),
    Cleanup(Vec<PathBuf>),
}

/// Parses internal update arguments (`--run-updater`, `--apply-update`, or `--cleanup-update`)
/// and strips any `--cleanup-update` arguments so normal file-opening arguments remain intact.
pub fn parse_startup_args(
    args: &[std::ffi::OsString],
) -> (Option<StartupUpdateCmd>, Vec<std::ffi::OsString>) {
    if args.first().and_then(|a| a.to_str()) == Some("--run-updater") {
        if let Some(job_path) = args.get(1) {
            return (
                Some(StartupUpdateCmd::RunUpdater(PathBuf::from(job_path))),
                Vec::new(),
            );
        }
        return (None, Vec::new());
    }
    if args.first().and_then(|a| a.to_str()) == Some("--apply-update") {
        let mut pid = None;
        let mut kind = None;
        let mut src = None;
        let mut dst = None;
        let mut staging_root = None;
        let mut tag = None;
        let mut config_dir = None;
        let mut i = 1;
        while i + 1 < args.len() {
            let key = args[i].to_str().unwrap_or("");
            let val = &args[i + 1];
            match key {
                "--pid" => pid = val.to_str().and_then(|s| s.parse::<u32>().ok()),
                "--kind" => kind = val.to_str().and_then(ApplyKind::parse),
                "--src" => src = Some(PathBuf::from(val)),
                "--dst" => dst = Some(PathBuf::from(val)),
                "--staging-root" => staging_root = Some(PathBuf::from(val)),
                "--tag" => tag = val.to_str().map(str::to_string),
                "--config-dir" => config_dir = Some(PathBuf::from(val)),
                _ => {}
            }
            i += 2;
        }
        if let (Some(pid), Some(kind), Some(src), Some(dst), Some(staging_root), Some(tag)) =
            (pid, kind, src, dst, staging_root, tag)
        {
            return (
                Some(StartupUpdateCmd::Apply(ApplyArgs {
                    pid,
                    kind,
                    src,
                    dst,
                    staging_root,
                    tag,
                    config_dir,
                })),
                Vec::new(),
            );
        }
        return (None, Vec::new());
    }

    let mut cleanup = Vec::new();
    let mut rest = Vec::with_capacity(args.len());
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--cleanup-update" {
            if let Some(path) = args.get(i + 1) {
                cleanup.push(PathBuf::from(path));
                i += 2;
                continue;
            }
        }
        rest.push(args[i].clone());
        i += 1;
    }
    let cmd = (!cleanup.is_empty()).then_some(StartupUpdateCmd::Cleanup(cleanup));
    (cmd, rest)
}

/// Spawns the staged new binary with `--apply-update` right as the current process exits.
pub fn spawn_apply_update(apply: &InPlaceApply, config_dir: Option<&Path>) -> io::Result<()> {
    let mut cmd = Command::new(&apply.helper_exe);
    cmd.arg("--apply-update")
        .arg("--pid")
        .arg(std::process::id().to_string())
        .arg("--kind")
        .arg(apply.kind.as_str())
        .arg("--src")
        .arg(&apply.staged_src)
        .arg("--dst")
        .arg(&apply.install_dst)
        .arg("--staging-root")
        .arg(&apply.staging_root)
        .arg("--tag")
        .arg(&apply.tag);
    if let Some(dir) = config_dir {
        cmd.arg("--config-dir").arg(dir);
    }
    cmd.spawn()?;
    Ok(())
}

/// Executes the `--apply-update` handoff: waits for the old instance to exit, atomically swaps
/// the installation with rollback on failure, writes a startup notice, and launches the updated
/// MadEdit (or restarts the old one if replacement failed).
pub fn run_apply_update(args: &ApplyArgs) -> Result<(), String> {
    wait_for_process_exit(args.pid, Duration::from_secs(30));
    if let Some(dir) = &args.config_dir {
        wait_for_instance_lock_release(dir, Duration::from_secs(5));
    }

    let mut cleanup_paths = vec![args.staging_root.clone()];
    let apply_result = match args.kind {
        ApplyKind::MacApp => apply_macos_bundle(&args.src, &args.dst, &mut cleanup_paths),
        ApplyKind::WinDir | ApplyKind::LinuxDir => {
            apply_directory_install(&args.src, &args.dst, &mut cleanup_paths)
        }
        ApplyKind::LinuxAppImage => apply_linux_appimage(&args.src, &args.dst),
    };

    match apply_result {
        Ok(()) => {
            if let Some(dir) = &args.config_dir {
                write_update_notice(
                    dir,
                    &UpdateNotice::Updated {
                        version: args.tag.clone(),
                    },
                );
            }
            let _ = launch_restarted_app(args.kind, &args.dst, &cleanup_paths);
            Ok(())
        }
        Err(err) => {
            if let Some(dir) = &args.config_dir {
                write_update_notice(
                    dir,
                    &UpdateNotice::Failed {
                        detail: err.clone(),
                    },
                );
            }
            let _ = launch_restarted_app(args.kind, &args.dst, &[args.staging_root.clone()]);
            Err(err)
        }
    }
}

/// Safely removes temporary staging/backup directories passed via `--cleanup-update`.
/// Refuses any path that does not clearly belong to MadEdit's updater. On Windows, a just-exited
/// updater executable can hold a brief lock, so failed removals are retried in the background.
pub fn run_cleanup_paths(paths: &[PathBuf]) {
    let cache_root = updates_cache_path();
    let mut retry = Vec::new();
    for path in paths {
        if is_safe_cleanup_path(path, &cache_root) && remove_path_if_exists(path).is_err() {
            retry.push(path.clone());
        }
    }
    if !retry.is_empty() {
        std::thread::spawn(move || {
            for _ in 0..25 {
                std::thread::sleep(Duration::from_millis(200));
                retry.retain(|p| remove_path_if_exists(p).is_err());
                if retry.is_empty() {
                    break;
                }
            }
        });
    }
}

pub fn is_safe_cleanup_path(path: &Path, cache_updates_root: &Path) -> bool {
    // `..` would let a path that looks like ours resolve to any other folder.
    if !path.is_absolute() || path.components().any(|c| c == Component::ParentDir) {
        return false;
    }
    if path.parent() == Some(cache_updates_root) {
        return staging_stamp(path).is_some() || updater_artifact_stamp(path).is_some();
    }
    // Leftovers beside the installation: `.madedit-update-(old|new)-<unix seconds>[.app]`.
    path.file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| {
            n.strip_prefix(".madedit-update-old-")
                .or_else(|| n.strip_prefix(".madedit-update-new-"))
        })
        .map(|n| n.strip_suffix(".app").unwrap_or(n))
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

pub fn launch_restarted_app(kind: ApplyKind, dst: &Path, cleanup: &[PathBuf]) -> io::Result<()> {
    match kind {
        ApplyKind::MacApp => {
            let mut cmd = Command::new("open");
            cmd.arg("-n").arg(dst);
            if !cleanup.is_empty() {
                cmd.arg("--args");
                for p in cleanup {
                    cmd.arg("--cleanup-update").arg(p);
                }
            }
            cmd.spawn()?;
            Ok(())
        }
        ApplyKind::WinDir => {
            let mut cmd = Command::new(dst.join("MadEdit.exe"));
            for p in cleanup {
                cmd.arg("--cleanup-update").arg(p);
            }
            cmd.spawn()?;
            Ok(())
        }
        ApplyKind::LinuxDir => {
            let mut cmd = Command::new(dst.join("MadEdit"));
            for p in cleanup {
                cmd.arg("--cleanup-update").arg(p);
            }
            cmd.spawn()?;
            Ok(())
        }
        ApplyKind::LinuxAppImage => {
            let mut cmd = Command::new(dst);
            for p in cleanup {
                cmd.arg("--cleanup-update").arg(p);
            }
            cmd.spawn()?;
            Ok(())
        }
    }
}

fn apply_macos_bundle(
    src_app: &Path,
    dst_app: &Path,
    cleanup_paths: &mut Vec<PathBuf>,
) -> Result<(), String> {
    if dst_app.is_symlink() {
        return Err("refusing to replace symlink app bundle".into());
    }
    #[cfg(target_os = "macos")]
    verify_macos_bundle_id(dst_app).map_err(|e| format!("{e:?}"))?;

    let parent = dst_app
        .parent()
        .ok_or_else(|| "missing app bundle parent directory".to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let incoming = parent.join(format!(".madedit-update-new-{stamp}.app"));
    let backup = parent.join(format!(".madedit-update-old-{stamp}.app"));
    let _ = remove_path_if_exists(&incoming);
    let _ = remove_path_if_exists(&backup);

    // Move or copy into the destination parent first so the final swap is an atomic same-FS rename.
    if fs::rename(src_app, &incoming).is_err()
        && let Err(e) = copy_dir_recursive(src_app, &incoming)
    {
        let _ = remove_path_if_exists(&incoming);
        return Err(format!("stage copy failed: {e}"));
    }

    if let Err(e) = rename_with_retry(dst_app, &backup) {
        let _ = remove_path_if_exists(&incoming);
        return Err(format!("backup move failed: {e}"));
    }
    if let Err(e) = rename_with_retry(&incoming, dst_app) {
        let restored = rename_with_retry(&backup, dst_app);
        let _ = remove_path_if_exists(&incoming);
        return Err(match restored {
            Ok(()) => format!("swap move failed: {e}"),
            Err(restore) => format!(
                "swap move failed: {e}; restore failed: {restore}; the previous version is in {}",
                backup.display()
            ),
        });
    }
    cleanup_paths.push(backup);
    Ok(())
}

/// Lists every file below `root` as a path relative to it.
fn collect_files(root: &Path, rel: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    for entry in fs::read_dir(root.join(rel))? {
        let entry = entry?;
        let path = rel.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            collect_files(root, &path, out)?;
        } else {
            out.push(path);
        }
    }
    Ok(())
}

/// Replaces only the individual files the release owns, so user files stay in place even inside
/// release folders such as `dictionaries/`. Rolls back on error; if a file cannot be restored,
/// the backup folder is kept and named in the error.
pub fn apply_directory_install(
    src_dir: &Path,
    dst_dir: &Path,
    cleanup_paths: &mut Vec<PathBuf>,
) -> Result<(), String> {
    let mut files = Vec::new();
    collect_files(src_dir, Path::new(""), &mut files)
        .map_err(|e| format!("read staging dir: {e}"))?;
    if files.is_empty() {
        return Err("staging directory is empty".into());
    }

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let incoming_dir = dst_dir.join(format!(".madedit-update-new-{stamp}"));
    let backup_dir = dst_dir.join(format!(".madedit-update-old-{stamp}"));

    // Copy everything next to its destination first: a full disk then fails before the
    // installation is touched, and the swap itself is only same-filesystem renames. Copying
    // also keeps the running helper executable out of the installation on Windows.
    if let Err(e) = copy_dir_recursive(src_dir, &incoming_dir) {
        let _ = remove_path_if_exists(&incoming_dir);
        return Err(format!("stage copy failed: {e}"));
    }

    let mut backed_up: Vec<&PathBuf> = Vec::new();
    let mut installed: Vec<&PathBuf> = Vec::new();
    let res: Result<(), String> = (|| {
        for rel in &files {
            let dst = dst_dir.join(rel);
            let fail = |step: &str, e: io::Error| format!("{step} {}: {e}", rel.display());
            match fs::symlink_metadata(&dst) {
                Ok(meta) if meta.is_dir() => {
                    return Err(format!("{} is a folder", dst.display()));
                }
                Ok(_) => {
                    let backup = backup_dir.join(rel);
                    create_parent(&backup).map_err(|e| fail("backup", e))?;
                    rename_with_retry(&dst, &backup).map_err(|e| fail("backup", e))?;
                    backed_up.push(rel);
                }
                Err(_) => create_parent(&dst).map_err(|e| fail("install", e))?,
            }
            rename_with_retry(&incoming_dir.join(rel), &dst).map_err(|e| fail("install", e))?;
            installed.push(rel);
        }
        Ok(())
    })();
    let _ = remove_path_if_exists(&incoming_dir);

    if let Err(err) = res {
        for rel in &installed {
            let _ = remove_path_if_exists(&dst_dir.join(rel));
        }
        return Err(match restore_backup(&backup_dir, dst_dir, &backed_up) {
            Ok(()) => err,
            Err(restore) => format!(
                "{err}; {restore}; the previous files are in {}",
                backup_dir.display()
            ),
        });
    }

    if !backed_up.is_empty() {
        cleanup_paths.push(backup_dir);
    }
    Ok(())
}

fn create_parent(path: &Path) -> io::Result<()> {
    path.parent().map_or(Ok(()), fs::create_dir_all)
}

/// Moves `files` back from `backup_dir`, and deletes it only once every file is restored.
fn restore_backup(backup_dir: &Path, dst_dir: &Path, files: &[&PathBuf]) -> Result<(), String> {
    let mut failure = None;
    for rel in files {
        if let Err(e) = rename_with_retry(&backup_dir.join(rel), &dst_dir.join(rel)) {
            failure.get_or_insert(format!("restore {}: {e}", rel.display()));
        }
    }
    match failure {
        Some(failure) => Err(failure),
        None => {
            let _ = remove_path_if_exists(backup_dir);
            Ok(())
        }
    }
}

fn apply_linux_appimage(src: &Path, dst: &Path) -> Result<(), String> {
    if dst.is_symlink() {
        return Err("refusing to replace symlink AppImage".into());
    }
    let parent = dst
        .parent()
        .ok_or_else(|| "missing AppImage parent directory".to_string())?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let tmp = parent.join(format!(".madedit-update-new-{stamp}.AppImage"));
    let _ = fs::remove_file(&tmp);
    move_file_across_fs(src, &tmp).map_err(|e| format!("stage AppImage: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Err(e) = fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("chmod AppImage: {e}"));
        }
    }
    if let Err(e) = rename_with_retry(&tmp, dst) {
        let _ = fs::remove_file(&tmp);
        return Err(format!("replace AppImage: {e}"));
    }
    Ok(())
}

fn rename_with_retry(src: &Path, dst: &Path) -> io::Result<()> {
    let mut last_err = None;
    for attempt in 0..20 {
        match fs::rename(src, dst) {
            Ok(()) => return Ok(()),
            Err(e) => {
                last_err = Some(e);
                if attempt + 1 < 20 {
                    std::thread::sleep(Duration::from_millis(150));
                }
            }
        }
    }
    Err(last_err.unwrap_or_else(|| io::Error::other("rename failed")))
}

fn move_file_across_fs(src: &Path, dst: &Path) -> io::Result<()> {
    if fs::rename(src, dst).is_ok() {
        return Ok(());
    }
    if let Err(e) = fs::copy(src, dst) {
        // Do not leave a truncated file at the destination.
        let _ = fs::remove_file(dst);
        return Err(e);
    }
    let _ = fs::remove_file(src);
    Ok(())
}

fn copy_dir_recursive(src: &Path, dst: &Path) -> io::Result<()> {
    fs::create_dir_all(dst)?;
    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let ty = entry.file_type()?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&from, &to)?;
        } else if ty.is_symlink() {
            #[cfg(unix)]
            {
                let link_target = fs::read_link(&from)?;
                std::os::unix::fs::symlink(link_target, &to)?;
            }
            #[cfg(not(unix))]
            {
                fs::copy(&from, &to)?;
            }
        } else {
            fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

fn remove_path_if_exists(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_dir() => fs::remove_dir_all(path),
        Ok(_) => fs::remove_file(path),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e),
    }
}

fn wait_for_instance_lock_release(config_dir: &Path, timeout: Duration) {
    let lock_path = config_dir.join("instance.lock");
    let Ok(file) = OpenOptions::new().read(true).write(true).open(&lock_path) else {
        return;
    };
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if file.try_lock().is_ok() {
            let _ = file.unlock();
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Returns whether the process with `pid` is currently alive.
#[cfg(unix)]
pub fn is_process_alive(pid: u32) -> bool {
    unsafe extern "C" {
        fn kill(pid: i32, sig: i32) -> i32;
    }
    const ESRCH: i32 = 3;
    let Ok(pid_i32) = i32::try_from(pid) else {
        return false;
    };
    if pid_i32 <= 0 {
        return false;
    }
    // SAFETY: `kill(pid, 0)` only queries process existence without sending a signal.
    let rc = unsafe { kill(pid_i32, 0) };
    !(rc == -1 && io::Error::last_os_error().raw_os_error() == Some(ESRCH))
}

/// Returns whether the process with `pid` is currently alive.
#[cfg(windows)]
pub fn is_process_alive(pid: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, WAIT_TIMEOUT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    if pid == 0 {
        return false;
    }
    // SAFETY: Standard Win32 non-blocking wait on the process handle, closed immediately.
    unsafe {
        match OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            Ok(handle) => {
                let alive = WaitForSingleObject(handle, 0) == WAIT_TIMEOUT;
                let _ = CloseHandle(handle);
                alive
            }
            Err(_) => false,
        }
    }
}

#[cfg(not(any(unix, windows)))]
pub fn is_process_alive(_pid: u32) -> bool {
    false
}

/// Waits up to `timeout` for `pid` to exit, checking `cancel` periodically. Returns `false` if
/// cancelled before the process exited.
fn wait_for_process_exit_cancellable(pid: u32, timeout: Duration, cancel: &AtomicBool) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if cancel.load(Ordering::Relaxed) {
            return false;
        }
        if !is_process_alive(pid) {
            return true;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    !cancel.load(Ordering::Relaxed)
}

#[cfg(unix)]
fn wait_for_process_exit(pid: u32, timeout: Duration) {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if !is_process_alive(pid) {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[cfg(windows)]
fn wait_for_process_exit(pid: u32, timeout: Duration) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    let ms = timeout.as_millis().min(u32::MAX as u128) as u32;
    // SAFETY: Standard Win32 synchronization wait on the parent process handle, closed immediately.
    unsafe {
        if let Ok(handle) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(handle, ms);
            let _ = CloseHandle(handle);
        }
    }
}

#[cfg(not(any(unix, windows)))]
fn wait_for_process_exit(_pid: u32, _timeout: Duration) {}

#[cfg(test)]
mod tests {
    use super::*;

    fn api_release(tag: &str, prerelease: bool, assets: &[&str]) -> ApiRelease {
        ApiRelease {
            tag_name: tag.into(),
            draft: false,
            prerelease,
            body: Some(format!("Notes for {tag}\r\n- item")),
            html_url: Some(format!(
                "https://github.com/tenyi/MadEdit/releases/tag/{tag}"
            )),
            assets: assets
                .iter()
                .map(|name| ApiAsset {
                    name: (*name).into(),
                    browser_download_url: format!(
                        "https://github.com/tenyi/MadEdit/releases/download/{tag}/{name}"
                    ),
                    size: 1024,
                })
                .collect(),
        }
    }

    #[test]
    fn channel_selection_respects_stable_and_prerelease() {
        let releases = vec![
            api_release("v0.7.0-rc.1", true, &[]),
            api_release("v0.6.16", false, &[]),
            api_release("v0.6.15", false, &[]),
        ];
        let stable = select_release(
            vec![
                api_release("v0.7.0-rc.1", true, &[]),
                api_release("v0.6.16", false, &[]),
            ],
            "0.6.15",
            UpdateChannel::Stable,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(stable.tag, "v0.6.16");

        let pre = select_release(releases, "0.6.15", UpdateChannel::Prerelease, None)
            .unwrap()
            .unwrap();
        assert_eq!(pre.tag, "v0.7.0-rc.1");
        assert!(pre.prerelease);
        assert_eq!(pre.notes, "Notes for v0.7.0-rc.1\n- item");

        // Stable release 0.7.0 beats prerelease 0.7.0-rc.1 even on Prerelease channel.
        let promoted = select_release(
            vec![
                api_release("v0.7.0-rc.1", true, &[]),
                api_release("v0.7.0", false, &[]),
            ],
            "0.7.0-rc.1",
            UpdateChannel::Prerelease,
            None,
        )
        .unwrap()
        .unwrap();
        assert_eq!(promoted.tag, "v0.7.0");
    }

    #[test]
    fn asset_matching_covers_all_platforms_and_dprint_variants() {
        let cases = [
            (
                PlatformTarget::from_env("macos", "aarch64", false, false).unwrap(),
                "MadEdit-0.7.0-macOS-arm64.dmg",
            ),
            (
                PlatformTarget::from_env("macos", "x86_64", true, false).unwrap(),
                "MadEdit-0.7.0-macOS-x86_64-dprint.dmg",
            ),
            (
                PlatformTarget::from_env("windows", "x86_64", false, false).unwrap(),
                "MadEdit-0.7.0-windows-x86_64.zip",
            ),
            (
                PlatformTarget::from_env("windows", "aarch64", true, false).unwrap(),
                "MadEdit-0.7.0-windows-aarch64-dprint.zip",
            ),
            (
                PlatformTarget::from_env("linux", "x86_64", false, true).unwrap(),
                "MadEdit-0.7.0-linux-x86_64.AppImage",
            ),
            (
                PlatformTarget::from_env("linux", "aarch64", true, false).unwrap(),
                "MadEdit-0.7.0-linux-aarch64-dprint.tar.gz",
            ),
        ];
        for (target, expected) in cases {
            assert_eq!(target.expected_asset_name("0.7.0"), expected);
            let sha = format!("{expected}.sha256");
            let info = select_release(
                vec![api_release("v0.7.0", false, &[expected, &sha])],
                "0.6.15",
                UpdateChannel::Stable,
                Some(target),
            )
            .unwrap()
            .unwrap();
            let asset = info.asset.expect("matched asset");
            assert_eq!(asset.name, expected);
            assert!(asset.sha256_url.as_deref().unwrap().ends_with(&sha));
        }
    }

    #[test]
    fn url_validation_restricts_to_github_https_hosts() {
        for ok in [
            "https://github.com/tenyi/MadEdit/releases/download/v0.7.0/MadEdit.dmg",
            "https://objects.githubusercontent.com/github-production-release-asset/123",
            "https://release-assets.githubusercontent.com/abc/def",
        ] {
            assert!(validate_download_url(ok).is_ok(), "should allow {ok}");
        }
        for bad in [
            "http://github.com/tenyi/MadEdit",
            "https://evil.com/github.com/MadEdit.dmg",
            "https://github.com.evil.com/MadEdit.dmg",
            "https://github.com@evil.com/MadEdit.dmg",
            "https://github.com:444/MadEdit.dmg",
            "https://.githubusercontent.com/a",
            "https://githubusercontent.com/a",
            "file:///tmp/MadEdit.dmg",
        ] {
            assert!(validate_download_url(bad).is_err(), "should reject {bad}");
        }
    }

    #[test]
    fn parse_sha256_accepts_standard_formats_and_rejects_mismatches() {
        let digest = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(
            parse_sha256_file(
                &format!("{digest}  MadEdit-0.7.0.zip\n"),
                "MadEdit-0.7.0.zip"
            )
            .unwrap(),
            digest
        );
        assert_eq!(
            parse_sha256_file(
                &format!("{} *MadEdit-0.7.0.zip", digest.to_uppercase()),
                "MadEdit-0.7.0.zip"
            )
            .unwrap(),
            digest
        );
        assert_eq!(
            parse_sha256_file(digest, "MadEdit-0.7.0.zip").unwrap(),
            digest
        );
        assert!(parse_sha256_file(&format!("{digest}  other.zip"), "MadEdit-0.7.0.zip").is_err());
        assert!(parse_sha256_file("not-a-hash  MadEdit-0.7.0.zip", "MadEdit-0.7.0.zip").is_err());
    }

    #[test]
    fn safe_archive_rel_path_blocks_traversal() {
        assert_eq!(
            safe_archive_rel_path(Path::new("dictionaries/en_US.aff")),
            Some(PathBuf::from("dictionaries/en_US.aff"))
        );
        assert_eq!(safe_archive_rel_path(Path::new("../evil")), None);
        assert_eq!(safe_archive_rel_path(Path::new("a/../../evil")), None);
        assert_eq!(safe_archive_rel_path(Path::new("/etc/passwd")), None);
        assert_eq!(safe_archive_rel_path(Path::new(".")), None);
    }

    #[test]
    fn directory_replacement_preserves_user_files_and_supports_rollback() {
        let tmp = tempfile::tempdir().unwrap();
        let dst = tmp.path().join("install");
        let src = tmp.path().join("staging");
        fs::create_dir_all(dst.join("dictionaries")).unwrap();
        fs::create_dir_all(src.join("dictionaries")).unwrap();

        fs::write(dst.join("MadEdit"), "old-bin").unwrap();
        fs::write(dst.join("dictionaries/en_US.dic"), "old-dict").unwrap();
        fs::write(dst.join("my-notes.txt"), "keep-me").unwrap();

        fs::write(src.join("MadEdit"), "new-bin").unwrap();
        fs::write(src.join("dictionaries/en_US.dic"), "new-dict").unwrap();
        fs::write(src.join("theme-notices.txt"), "notice").unwrap();

        let mut cleanup = Vec::new();
        apply_directory_install(&src, &dst, &mut cleanup).unwrap();

        assert_eq!(fs::read_to_string(dst.join("MadEdit")).unwrap(), "new-bin");
        assert_eq!(
            fs::read_to_string(dst.join("dictionaries/en_US.dic")).unwrap(),
            "new-dict"
        );
        assert_eq!(
            fs::read_to_string(dst.join("my-notes.txt")).unwrap(),
            "keep-me"
        );
        assert_eq!(cleanup.len(), 1);
        assert!(is_safe_cleanup_path(&cleanup[0], tmp.path()));
    }

    fn write(path: PathBuf, text: &str) {
        create_parent(&path).unwrap();
        fs::write(path, text).unwrap();
    }

    fn names(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    #[test]
    fn directory_replacement_keeps_user_files_inside_release_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let (dst, src) = (tmp.path().join("install"), tmp.path().join("staging"));
        write(dst.join("dictionaries/en_US.dic"), "old");
        write(dst.join("dictionaries/xx_XX.dic"), "user");
        write(src.join("dictionaries/en_US.dic"), "new");
        write(src.join("formatters/plugins/a.wasm"), "wasm");

        let mut cleanup = Vec::new();
        apply_directory_install(&src, &dst, &mut cleanup).unwrap();
        for path in &cleanup {
            fs::remove_dir_all(path).unwrap();
        }

        let read = |p: &str| fs::read_to_string(dst.join(p)).unwrap();
        assert_eq!(read("dictionaries/en_US.dic"), "new");
        assert_eq!(read("dictionaries/xx_XX.dic"), "user");
        assert_eq!(read("formatters/plugins/a.wasm"), "wasm");
        assert_eq!(names(&dst), ["dictionaries", "formatters"]);
    }

    #[test]
    fn failed_directory_replacement_restores_every_old_file() {
        let tmp = tempfile::tempdir().unwrap();
        let (dst, src) = (tmp.path().join("install"), tmp.path().join("staging"));
        for i in 0..5 {
            write(dst.join(format!("formatters/{i}")), "old");
            write(src.join(format!("formatters/{i}")), "new");
        }
        // A user folder where the release has a file stops the install part way.
        write(dst.join("notes/mine.txt"), "user");
        write(src.join("notes"), "new");

        let mut cleanup = Vec::new();
        assert!(apply_directory_install(&src, &dst, &mut cleanup).is_err());

        for i in 0..5 {
            let text = fs::read_to_string(dst.join(format!("formatters/{i}"))).unwrap();
            assert_eq!(text, "old");
        }
        assert_eq!(
            fs::read_to_string(dst.join("notes/mine.txt")).unwrap(),
            "user"
        );
        assert_eq!(names(&dst), ["formatters", "notes"]);
        assert!(cleanup.is_empty());
    }

    #[test]
    fn backup_survives_an_incomplete_restore() {
        let tmp = tempfile::tempdir().unwrap();
        let (dst, backup) = (tmp.path().join("install"), tmp.path().join("backup"));
        write(backup.join("blocked"), "old");
        write(backup.join("fine"), "old");
        // A non-empty folder in the way makes the rename back fail.
        write(dst.join("blocked/file"), "x");

        let files = [PathBuf::from("blocked"), PathBuf::from("fine")];
        let files: Vec<&PathBuf> = files.iter().collect();
        assert!(restore_backup(&backup, &dst, &files).is_err());
        assert_eq!(fs::read_to_string(backup.join("blocked")).unwrap(), "old");
        assert_eq!(fs::read_to_string(dst.join("fine")).unwrap(), "old");
    }

    #[cfg(unix)]
    #[test]
    fn failed_copy_leaves_nothing_beside_the_installation() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let (dst, src) = (tmp.path().join("install"), tmp.path().join("staging"));
        write(dst.join("MadEdit"), "old");
        write(src.join("a"), "new");
        write(src.join("b"), "new");
        fs::set_permissions(src.join("b"), fs::Permissions::from_mode(0o000)).unwrap();
        if File::open(src.join("b")).is_ok() {
            return; // Running as root: permissions do not block the read.
        }
        assert!(apply_directory_install(&src, &dst, &mut Vec::new()).is_err());
        assert_eq!(names(&dst), ["MadEdit"]);

        // Same for a single file.
        assert!(move_file_across_fs(&tmp.path().join("missing"), &dst.join("part")).is_err());
        assert_eq!(names(&dst), ["MadEdit"]);
    }

    #[test]
    fn inherited_appimage_variable_is_ignored() {
        let image = || Some("/home/u/Apps/Terminal.AppImage".into());
        let dir = || Some("/tmp/.mount_TermAbc".into());
        let own = Path::new("/tmp/.mount_TermAbc/usr/bin/MadEdit");
        let other = Path::new("/home/u/MadEdit/MadEdit");
        assert_eq!(
            appimage_for_exe(own, image(), dir()),
            Some(PathBuf::from("/home/u/Apps/Terminal.AppImage"))
        );
        assert_eq!(appimage_for_exe(other, image(), dir()), None);
        assert_eq!(appimage_for_exe(other, image(), None), None);
        assert_eq!(appimage_for_exe(own, None, dir()), None);
    }

    #[test]
    fn only_an_unpacked_release_folder_is_replaced_in_place() {
        let tmp = tempfile::tempdir().unwrap();
        let exe = tmp.path().join("MadEdit");
        write(exe.clone(), "");
        for (os, kind) in [
            (TargetOs::Linux, ApplyKind::LinuxDir),
            (TargetOs::Windows, ApplyKind::WinDir),
        ] {
            assert_eq!(
                InstallTarget::detect_for(os, &exe, None),
                InstallTarget::DownloadOnly {
                    reason: DownloadOnlyReason::NotDedicatedFolder
                }
            );
            fs::create_dir(tmp.path().join("theme-notices")).unwrap();
            assert_eq!(
                InstallTarget::detect_for(os, &exe, None),
                InstallTarget::InPlace {
                    kind,
                    target: tmp.path().to_path_buf()
                }
            );
            fs::remove_dir(tmp.path().join("theme-notices")).unwrap();
        }
    }

    #[test]
    fn download_has_a_stall_timeout_but_no_total_limit() {
        let agent = download_agent();
        let timeouts = agent.config().timeouts();
        assert_eq!(timeouts.recv_body, None);
        assert_eq!(timeouts.global, None);
        assert_eq!(timeouts.per_call, None);
        assert_eq!(
            agent.config().timeout_per_read(),
            Some(DOWNLOAD_STALL_TIMEOUT)
        );
    }

    #[test]
    fn sweep_removes_only_stale_staging_folders() {
        let tmp = tempfile::tempdir().unwrap();
        let now = 100 * 86400;
        let fresh = format!("madedit-update-1.0.0-rc.1-{}", now - 60);
        for name in ["madedit-update-1.0.0-5", &fresh, "other-5"] {
            write(tmp.path().join(name).join("file"), "x");
        }
        sweep_stale_staging_in(tmp.path(), now);
        assert_eq!(names(tmp.path()), [fresh.as_str(), "other-5"]);
    }

    #[test]
    fn detect_install_target_handles_dev_dmg_translocation_and_writable_bundle() {
        let tmp = tempfile::tempdir().unwrap();
        let repo = tmp.path().join("repo");
        let dev_exe = repo.join("target/release/MadEdit");
        fs::create_dir_all(dev_exe.parent().unwrap()).unwrap();
        fs::write(repo.join("Cargo.toml"), "[package]").unwrap();
        fs::write(&dev_exe, "").unwrap();
        assert_eq!(
            InstallTarget::detect_for(TargetOs::MacOs, &dev_exe, None),
            InstallTarget::DownloadOnly {
                reason: DownloadOnlyReason::DevBuild
            }
        );

        assert_eq!(
            InstallTarget::detect_for(
                TargetOs::MacOs,
                Path::new("/Volumes/MadEdit/MadEdit.app/Contents/MacOS/MadEdit"),
                None
            ),
            InstallTarget::DownloadOnly {
                reason: DownloadOnlyReason::MountedDiskImage
            }
        );

        assert_eq!(
            InstallTarget::detect_for(
                TargetOs::MacOs,
                Path::new(
                    "/private/var/folders/xx/AppTranslocation/1234/d/MadEdit.app/Contents/MacOS/MadEdit"
                ),
                None
            ),
            InstallTarget::DownloadOnly {
                reason: DownloadOnlyReason::AppTranslocated
            }
        );

        let bundle = tmp.path().join("Apps/MadEdit.app");
        let exe = bundle.join("Contents/MacOS/MadEdit");
        fs::create_dir_all(exe.parent().unwrap()).unwrap();
        fs::write(&exe, "").unwrap();
        assert_eq!(
            InstallTarget::detect_for(TargetOs::MacOs, &exe, None),
            InstallTarget::InPlace {
                kind: ApplyKind::MacApp,
                target: bundle
            }
        );
    }

    #[test]
    fn startup_args_parse_apply_and_cleanup() {
        let raw: Vec<std::ffi::OsString> = [
            "--apply-update",
            "--pid",
            "42",
            "--kind",
            "mac-app",
            "--src",
            "/tmp/s",
            "--dst",
            "/Applications/MadEdit.app",
            "--staging-root",
            "/tmp/root",
            "--tag",
            "v0.7.0",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        let (cmd, rest) = parse_startup_args(&raw);
        assert!(rest.is_empty());
        assert_eq!(
            cmd,
            Some(StartupUpdateCmd::Apply(ApplyArgs {
                pid: 42,
                kind: ApplyKind::MacApp,
                src: PathBuf::from("/tmp/s"),
                dst: PathBuf::from("/Applications/MadEdit.app"),
                staging_root: PathBuf::from("/tmp/root"),
                tag: "v0.7.0".into(),
                config_dir: None,
            }))
        );

        let mixed: Vec<std::ffi::OsString> = [
            "--cleanup-update",
            "/tmp/.madedit-update-old-1",
            "notes.txt",
        ]
        .into_iter()
        .map(Into::into)
        .collect();
        let (cmd, rest) = parse_startup_args(&mixed);
        assert_eq!(
            cmd,
            Some(StartupUpdateCmd::Cleanup(vec![PathBuf::from(
                "/tmp/.madedit-update-old-1"
            )]))
        );
        assert_eq!(rest, vec![std::ffi::OsString::from("notes.txt")]);
    }

    #[test]
    fn cleanup_safety_rejects_unrelated_paths() {
        // Windows paths are only absolute with a drive prefix.
        let root = if cfg!(windows) { "C:" } else { "" };
        let abs = |path: &str| PathBuf::from(format!("{root}{path}"));
        let cache = &abs("/Users/me/Library/Caches/MadEdit/updates");
        assert!(is_safe_cleanup_path(
            &abs("/Applications/.madedit-update-old-123.app"),
            cache
        ));
        assert!(is_safe_cleanup_path(
            &cache.join("madedit-update-0.7.0-1"),
            cache
        ));
        assert!(!is_safe_cleanup_path(cache, cache));
        assert!(!is_safe_cleanup_path(
            &abs("/Applications/MadEdit.app"),
            cache
        ));
        assert!(!is_safe_cleanup_path(&abs("/Users/me"), cache));
        for path in [
            "/Users/me/Library/Caches/MadEdit/updates/../../../Documents",
            "/Users/me/Library/Caches/MadEdit/updates/x/../madedit-update-1.0.0-1",
            "/Users/me/Library/Caches/MadEdit/updates/other",
            "/Users/me/madedit-update-notes",
            "/Users/me/.madedit-update-old-",
            "/Users/me/.madedit-update-old-notes",
        ] {
            assert!(!is_safe_cleanup_path(&abs(path), cache), "{path}");
        }
        assert!(!is_safe_cleanup_path(
            Path::new(".madedit-update-old-123"),
            cache
        ));
    }

    #[test]
    fn update_notice_roundtrip() {
        let tmp = tempfile::tempdir().unwrap();
        assert_eq!(take_update_notice(tmp.path()), None);
        let notice = UpdateNotice::Updated {
            version: "v0.7.0".into(),
        };
        write_update_notice(tmp.path(), &notice);
        assert_eq!(take_update_notice(tmp.path()), Some(notice));
        assert_eq!(take_update_notice(tmp.path()), None);
    }

    #[test]
    fn dedicated_dir_accepts_named_madedit_and_dictionaries_but_rejects_shared_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        let named = tmp.path().join("Editor/MadEdit");
        let named_exe = named.join("MadEdit.exe");
        write(named_exe.clone(), "");
        assert_eq!(
            InstallTarget::detect_for(TargetOs::Windows, &named_exe, None),
            InstallTarget::InPlace {
                kind: ApplyKind::WinDir,
                target: named.clone(),
            }
        );

        let with_dicts = tmp.path().join("custom");
        let dict_exe = with_dicts.join("MadEdit");
        write(dict_exe.clone(), "");
        fs::create_dir(with_dicts.join("dictionaries")).unwrap();
        assert_eq!(
            InstallTarget::detect_for(TargetOs::Linux, &dict_exe, None),
            InstallTarget::InPlace {
                kind: ApplyKind::LinuxDir,
                target: with_dicts,
            }
        );

        let shared = tmp.path().join("bin");
        let shared_exe = shared.join("MadEdit");
        write(shared_exe.clone(), "");
        assert_eq!(
            InstallTarget::detect_for(TargetOs::Linux, &shared_exe, None),
            InstallTarget::DownloadOnly {
                reason: DownloadOnlyReason::NotDedicatedFolder,
            }
        );
    }

    #[test]
    fn update_job_and_status_roundtrip_and_cli_parsing() {
        let tmp = tempfile::tempdir().unwrap();
        let job_path = tmp.path().join("job-100-42.json");
        let status_path = tmp.path().join("status-100-42.json");
        let job = UpdateJob {
            current_version: "0.6.16".into(),
            version: "0.6.17".into(),
            tag: "v0.6.17".into(),
            asset_name: "MadEdit-0.6.17-windows-x86_64.zip".into(),
            download_url: "https://github.com/tenyi/MadEdit/releases/download/v0.6.17/MadEdit-0.6.17-windows-x86_64.zip".into(),
            sha256_url: "https://github.com/tenyi/MadEdit/releases/download/v0.6.17/MadEdit-0.6.17-windows-x86_64.zip.sha256".into(),
            asset_size: 12345,
            kind: ApplyKind::WinDir,
            install_dst: tmp.path().join("MadEdit"),
            parent_pid: 42,
            wait_for_parent: true,
            config_dir: Some(tmp.path().join("cfg")),
            status_file: status_path.clone(),
            job_file: job_path.clone(),
            self_cleanup_dir: Some(tmp.path().join("madedit-updater-100-42")),
        };
        write_update_job(&job).unwrap();
        assert_eq!(read_update_job(&job_path).unwrap(), job);

        let st = UpdaterStatus::Downloading {
            downloaded: 512,
            total: Some(1024),
        };
        write_updater_status(&status_path, &st);
        assert_eq!(read_updater_status(&status_path), Some(st));

        let raw: Vec<std::ffi::OsString> = ["--run-updater", job_path.to_str().unwrap()]
            .into_iter()
            .map(Into::into)
            .collect();
        let (cmd, rest) = parse_startup_args(&raw);
        assert!(rest.is_empty());
        assert_eq!(cmd, Some(StartupUpdateCmd::RunUpdater(job_path)));
    }

    #[test]
    fn cleanup_safety_and_pending_cleanup_sweep_respect_liveness() {
        let tmp = tempfile::tempdir().unwrap();
        let cache = tmp.path().join("cache");
        fs::create_dir_all(&cache).unwrap();

        let updater_dir = cache.join("madedit-updater-100-42");
        let job_file = cache.join("job-100-42.json");
        let status_file = cache.join("status-100-42.json");
        assert!(is_safe_cleanup_path(&updater_dir, &cache));
        assert!(is_safe_cleanup_path(&job_file, &cache));
        assert!(is_safe_cleanup_path(&status_file, &cache));
        assert!(!is_safe_cleanup_path(&cache.join("job-notes.json"), &cache));

        // Dead PID (0) is swept immediately; current live PID is preserved.
        let dead_backup = tmp.path().join(".madedit-update-old-111");
        let live_backup = tmp.path().join(".madedit-update-old-222");
        write(dead_backup.join("old"), "a");
        write(live_backup.join("old"), "b");

        record_pending_cleanup_in(&cache, 0, std::slice::from_ref(&dead_backup));
        record_pending_cleanup_in(
            &cache,
            std::process::id(),
            std::slice::from_ref(&live_backup),
        );
        sweep_pending_cleanup_in(&cache);

        assert!(!dead_backup.exists(), "dead PID backup should be swept");
        assert!(live_backup.exists(), "live PID backup must remain");
        assert!(cache.join(PENDING_CLEANUP_FILE).exists());
    }
}
