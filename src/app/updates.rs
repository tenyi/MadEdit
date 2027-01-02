//! Online update orchestration and UI: background release check, verified download with
//! progress/cancel, update dialog, top notice banner, and clean exit-to-apply handoff.

use std::path::{Path, PathBuf};
use std::process::Child;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use eframe::egui::{self, RichText};

use super::App;
use super::dialogs::{
    Dialog, begin_dialog, dialog_body, dialog_width, dialog_window, enter_pressed, footer,
    primary_button,
};
use super::form;
use super::i18n::{self, Lang};
use crate::core::settings::Settings;
use crate::core::update::{
    ApplyKind, DownloadOnlyReason, DownloadProgress, ExitHandoff, InstallTarget, PreparedUpdate,
    RELEASES_URL, ReleaseInfo, UpdateError, UpdaterStatus, build_update_job, discard_prepared,
    download_and_prepare, fetch_latest_release, read_updater_status, spawn_updater_process,
};

enum DownloadMsg {
    Progress(DownloadProgress),
    Done(Result<PreparedUpdate, UpdateError>),
}

struct DownloadJob {
    tag: String,
    progress: DownloadProgress,
    rx: Receiver<DownloadMsg>,
    cancel: Arc<AtomicBool>,
}

/// Tracks a standalone updater process running alongside MadEdit on macOS/Linux.
struct ExternalUpdater {
    tag: String,
    kind: ApplyKind,
    install_dst: PathBuf,
    status_file: PathBuf,
    child: Option<Child>,
    status: UpdaterStatus,
    last_poll: Instant,
}

/// An update already overwritten on disk while MadEdit remained open (macOS/Linux).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LiveInstalledUpdate {
    pub(super) tag: String,
    pub(super) kind: ApplyKind,
    pub(super) install_dst: PathBuf,
}

#[derive(Default)]
pub(super) struct UpdateState {
    check_rx: Option<Receiver<Result<Option<ReleaseInfo>, UpdateError>>>,
    check_manual: bool,
    pub(super) available: Option<ReleaseInfo>,
    /// "Remind me later": hides the banner until the next check or download, while `available`
    /// stays reachable through Help > Check for Updates.
    banner_hidden: bool,
    /// Set after a manual check confirms the current version is already the latest,
    /// so `Dialog::Update` can show an explicit up-to-date message instead of staying silent.
    up_to_date: bool,
    /// The update dialog should open once the dialog the user is working in closes.
    dialog_pending: bool,
    install_target: Option<InstallTarget>,
    job: Option<DownloadJob>,
    external_updater: Option<ExternalUpdater>,
    pub(super) installed_live: Option<LiveInstalledUpdate>,
    pub(super) prepared: Option<PreparedUpdate>,
    last_error: Option<UpdateError>,
    /// Pending exit handoff waiting for `request_close` (unsaved-file / running-script
    /// confirmation) to finish before `main.rs` executes it.
    pub(super) exit_handoff: Option<ExitHandoff>,
}

impl UpdateState {
    pub(super) fn busy(&self) -> bool {
        self.check_rx.is_some() || self.job.is_some() || self.external_updater.is_some()
    }

    pub(super) fn is_checking(&self) -> bool {
        self.check_rx.is_some()
    }

    /// Forgets the prepared update and deletes its staged files.
    pub(super) fn discard_prepared(&mut self) {
        if let Some(prepared) = self.prepared.take() {
            discard_prepared(&prepared);
        }
    }

    /// Forgets the offered release along with anything downloaded for it.
    fn clear_offer(&mut self) {
        self.available = None;
        self.up_to_date = false;
        self.dialog_pending = false;
        self.last_error = None;
        self.installed_live = None;
        self.discard_prepared();
    }

    /// Cancels a running download and gives its worker a moment to delete its staged files.
    /// Anything it cannot finish in time is swept on a later start.
    pub(super) fn stop_download(&mut self) {
        self.cancel_download();
        let Some(job) = self.job.take() else {
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(2);
        while let Ok(msg) = job
            .rx
            .recv_timeout(deadline.saturating_duration_since(Instant::now()))
        {
            if let DownloadMsg::Done(result) = msg {
                if let Ok(prepared) = result {
                    discard_prepared(&prepared);
                }
                break;
            }
        }
    }

    pub(super) fn cancel_download(&mut self) {
        if let Some(job) = &self.job {
            job.cancel.store(true, Ordering::Relaxed);
        }
    }

    pub(super) fn take_exit_handoff(&mut self) -> Option<ExitHandoff> {
        self.exit_handoff.take()
    }

    pub(super) fn install_target(&mut self) -> &InstallTarget {
        self.install_target
            .get_or_insert_with(InstallTarget::detect_current)
    }

    /// Reverts a pending exit handoff if the user cancelled quitting.
    pub(super) fn restore_cancelled_handoff(&mut self) {
        match self.exit_handoff.take() {
            Some(ExitHandoff::LegacyApply(apply)) => {
                self.prepared = Some(PreparedUpdate::InPlace(apply));
            }
            Some(ExitHandoff::RestartInstalled {
                kind, install_dst, ..
            }) => {
                let tag = self
                    .available
                    .as_ref()
                    .map(|r| r.tag.clone())
                    .unwrap_or_default();
                self.installed_live = Some(LiveInstalledUpdate {
                    tag,
                    kind,
                    install_dst,
                });
            }
            Some(ExitHandoff::LaunchUpdater(_)) | None => {}
        }
    }

    pub(super) fn clear_for_channel_change(&mut self) {
        // Results still on their way belong to the old channel. A cancelled worker deletes its
        // own staged files.
        self.check_rx = None;
        self.cancel_download();
        self.job = None;
        self.clear_offer();
    }

    #[cfg(test)]
    pub(super) fn set_test_live_installed(&mut self, tag: &str, kind: ApplyKind, dst: PathBuf) {
        self.installed_live = Some(LiveInstalledUpdate {
            tag: tag.to_string(),
            kind,
            install_dst: dst,
        });
        self.banner_hidden = false;
    }

    #[cfg(test)]
    pub(super) fn set_test_external_updater(
        &mut self,
        tag: &str,
        kind: ApplyKind,
        dst: PathBuf,
        status_file: PathBuf,
    ) {
        self.external_updater = Some(ExternalUpdater {
            tag: tag.to_string(),
            kind,
            install_dst: dst,
            status_file,
            child: None,
            status: UpdaterStatus::Starting,
            last_poll: Instant::now() - Duration::from_secs(1),
        });
        self.banner_hidden = false;
    }

    /// Replaces the background check with a finished result, as if the user had started it.
    #[cfg(test)]
    pub(super) fn set_test_check_result(&mut self, release: ReleaseInfo) {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(Some(release))).unwrap();
        self.check_rx = Some(rx);
        self.check_manual = true;
    }

    /// Replaces the background check with an up-to-date (`Ok(None)`) result.
    #[cfg(test)]
    pub(super) fn set_test_check_up_to_date(&mut self, manual: bool) {
        let (tx, rx) = mpsc::channel();
        tx.send(Ok(None)).unwrap();
        self.check_rx = Some(rx);
        self.check_manual = manual;
    }

    /// Starts a fake download whose worker already finished; returns its cancel flag.
    #[cfg(test)]
    pub(super) fn set_test_job(&mut self, prepared: PreparedUpdate) -> Arc<AtomicBool> {
        let (tx, rx) = mpsc::channel();
        tx.send(DownloadMsg::Done(Ok(prepared))).unwrap();
        let cancel = Arc::new(AtomicBool::new(false));
        self.job = Some(DownloadJob {
            tag: "v9.9.9".into(),
            progress: DownloadProgress::Preparing,
            rx,
            cancel: cancel.clone(),
        });
        cancel
    }

    #[cfg(test)]
    pub(super) fn set_test_state(
        &mut self,
        release: ReleaseInfo,
        target: InstallTarget,
        prepared: Option<PreparedUpdate>,
    ) {
        self.available = Some(release);
        self.up_to_date = false;
        self.install_target = Some(target);
        self.prepared = prepared;
        self.last_error = None;
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

fn due(last: u64, now: u64) -> bool {
    last == 0 || now < last || now - last >= 86400
}

pub(super) fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    if bytes as f64 >= MIB {
        format!("{:.1} MB", bytes as f64 / MIB)
    } else if bytes as f64 >= KIB {
        format!("{:.0} KB", bytes as f64 / KIB)
    } else {
        format!("{bytes} B")
    }
}

fn reveal_path_in_file_manager(path: &Path) {
    let path = crate::core::favorites::clean_path(path.to_path_buf());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("explorer")
            .arg(format!("/select,{}", path.display()))
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let dir = path
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| path.clone());
        let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
    }
}

impl App {
    /// Shows the update dialog, or queues it while the user works in another dialog: replacing
    /// that one would throw away unsaved input such as an Options draft.
    fn open_update_dialog(&mut self) {
        self.updates.dialog_pending = self.dialog.is_some() || self.confirm.is_some();
        if !self.updates.dialog_pending {
            self.dialog = Some(Dialog::Update);
        }
    }

    pub(super) fn start_update_check(&mut self, ctx: &egui::Context, manual: bool) {
        let ready = (self.updates.prepared.is_some() || self.updates.installed_live.is_some())
            && self.updates.available.is_some();
        if self.updates.job.is_some()
            || self.updates.external_updater.is_some()
            || (manual && ready)
        {
            if manual {
                self.open_update_dialog();
            }
            return;
        }
        if self.updates.check_rx.is_some() {
            return;
        }
        self.settings.last_update_check = now();
        self.save_settings();
        let (tx, rx) = mpsc::channel();
        self.updates.check_rx = Some(rx);
        self.updates.check_manual = manual;
        self.updates.up_to_date = false;
        if manual {
            self.set_status(self.t("updates.checking", "正在檢查更新…"));
        }
        let channel = self.settings.update_channel;
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let _ = tx.send(fetch_latest_release(channel));
            ctx.request_repaint();
        });
    }

    pub(super) fn start_update_download(&mut self, ctx: &egui::Context) {
        if self.updates.job.is_some() || self.updates.external_updater.is_some() {
            return;
        }
        let Some(release) = self.updates.available.clone() else {
            return;
        };
        let target = self.updates.install_target().clone();

        // In-place installations use the standalone updater GUI process:
        // - Windows: confirm unsaved tabs, exit MadEdit, then spawn the copied updater window.
        // - macOS / Linux: spawn the updater window immediately while MadEdit stays open.
        if let InstallTarget::InPlace { kind, target: dst } = target {
            let config_dir = Settings::path().and_then(|p| p.parent().map(PathBuf::from));
            let job = match build_update_job(&release, kind, dst.clone(), config_dir) {
                Ok(job) => job,
                Err(err) => {
                    let msg = self.format_update_error(&err);
                    self.updates.last_error = Some(err);
                    self.set_status(format!(
                        "{}：{msg}",
                        self.t("updates.download_failed", "下載更新失敗")
                    ));
                    return;
                }
            };
            self.updates.last_error = None;
            self.updates.discard_prepared();
            self.updates.installed_live = None;
            self.updates.banner_hidden = false;

            if job.wait_for_parent {
                self.updates.exit_handoff = Some(ExitHandoff::LaunchUpdater(job));
                self.dialog = None;
                let ids = self.tabs.iter().map(|t| t.doc.id).collect();
                self.request_close(ids, true);
                return;
            }

            match spawn_updater_process(&job) {
                Ok(child) => {
                    self.updates.external_updater = Some(ExternalUpdater {
                        tag: release.tag,
                        kind,
                        install_dst: dst,
                        status_file: job.status_file,
                        child: Some(child),
                        status: UpdaterStatus::Starting,
                        last_poll: Instant::now() - Duration::from_secs(1),
                    });
                    self.dialog = None;
                    self.set_status(self.t("updates.updater_launched", "已啟動獨立更新程式"));
                }
                Err(err) => {
                    let upd_err = UpdateError::Io(err.to_string());
                    let msg = self.format_update_error(&upd_err);
                    self.updates.last_error = Some(upd_err);
                    self.set_status(format!(
                        "{}：{msg}",
                        self.t("updates.download_failed", "下載更新失敗")
                    ));
                }
            }
            return;
        }

        let total = release
            .asset
            .as_ref()
            .and_then(|a| (a.size > 0).then_some(a.size));
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        self.updates.last_error = None;
        self.updates.discard_prepared();
        self.updates.banner_hidden = false;
        self.updates.job = Some(DownloadJob {
            tag: release.tag.clone(),
            progress: DownloadProgress::Downloading {
                downloaded: 0,
                total,
            },
            rx,
            cancel: cancel.clone(),
        });
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let progress_ctx = ctx.clone();
            let result = download_and_prepare(&release, &target, cancel, move |p| {
                let _ = progress_tx.send(DownloadMsg::Progress(p));
                progress_ctx.request_repaint();
            });
            // Nobody is waiting any more: the update channel changed or the program is closing.
            if let Err(mpsc::SendError(DownloadMsg::Done(Ok(prepared)))) =
                tx.send(DownloadMsg::Done(result))
            {
                discard_prepared(&prepared);
            }
            ctx.request_repaint();
        });
    }

    pub(super) fn trigger_update_restart(&mut self) {
        if let Some(live) = self.updates.installed_live.take() {
            self.updates.exit_handoff = Some(ExitHandoff::RestartInstalled {
                kind: live.kind,
                install_dst: live.install_dst,
                cleanup_paths: Vec::new(),
            });
            self.dialog = None;
            let ids = self.tabs.iter().map(|t| t.doc.id).collect();
            self.request_close(ids, true);
            return;
        }
        let Some(PreparedUpdate::InPlace(apply)) = self.updates.prepared.take() else {
            return;
        };
        self.updates.exit_handoff = Some(ExitHandoff::LegacyApply(apply));
        self.dialog = None;
        let ids = self.tabs.iter().map(|t| t.doc.id).collect();
        self.request_close(ids, true);
    }

    /// Invoked when the standalone updater asks this running MadEdit instance (via
    /// `single_instance` IPC) to restart safely into the newly overwritten version.
    pub(super) fn trigger_installed_update_restart(&mut self, ctx: &egui::Context) {
        ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if self.updates.installed_live.is_some() {
            self.trigger_update_restart();
            return;
        }
        if let Some(ext) = self.updates.external_updater.take() {
            self.updates.installed_live = Some(LiveInstalledUpdate {
                tag: ext.tag,
                kind: ext.kind,
                install_dst: ext.install_dst,
            });
            self.trigger_update_restart();
            return;
        }
        if let InstallTarget::InPlace { kind, target } = self.updates.install_target().clone() {
            self.updates.exit_handoff = Some(ExitHandoff::RestartInstalled {
                kind,
                install_dst: target,
                cleanup_paths: Vec::new(),
            });
            self.dialog = None;
            let ids = self.tabs.iter().map(|t| t.doc.id).collect();
            self.request_close(ids, true);
        }
    }

    pub(super) fn poll_updates(&mut self, ctx: &egui::Context) {
        // If a restart/update confirmation was cancelled by the user, clear the pending handoff
        // rather than leaving a stale trigger for an unrelated future window close.
        if !self.allow_close && self.confirm.is_none() && self.updates.exit_handoff.is_some() {
            self.updates.restore_cancelled_handoff();
        }

        if self.updates.dialog_pending && self.dialog.is_none() && self.confirm.is_none() {
            self.open_update_dialog();
        }

        // Poll standalone updater status on macOS/Linux.
        enum ExtOutcome {
            KeepRunning,
            Installed(LiveInstalledUpdate),
            Failed(String),
            Cancelled,
        }
        let mut ext_outcome = ExtOutcome::KeepRunning;
        if let Some(ext) = self.updates.external_updater.as_mut() {
            if ext.last_poll.elapsed() >= Duration::from_millis(200) {
                ext.last_poll = Instant::now();
                if let Some(st) = read_updater_status(&ext.status_file) {
                    ext.status = st;
                }
                let child_exited = ext
                    .child
                    .as_mut()
                    .and_then(|c| c.try_wait().ok().flatten())
                    .is_some();
                match &ext.status {
                    UpdaterStatus::Installed { tag } => {
                        ext_outcome = ExtOutcome::Installed(LiveInstalledUpdate {
                            tag: tag.clone(),
                            kind: ext.kind,
                            install_dst: ext.install_dst.clone(),
                        });
                    }
                    UpdaterStatus::Cancelled => {
                        ext_outcome = ExtOutcome::Cancelled;
                    }
                    UpdaterStatus::Failed { message } if child_exited => {
                        ext_outcome = ExtOutcome::Failed(message.clone());
                    }
                    _ if child_exited => {
                        ext_outcome = ExtOutcome::Cancelled;
                    }
                    _ => {}
                }
            }
            ctx.request_repaint_after(Duration::from_millis(250));
        }
        match ext_outcome {
            ExtOutcome::KeepRunning => {}
            ExtOutcome::Installed(live) => {
                let tag = live.tag.clone();
                self.updates.external_updater = None;
                self.updates.installed_live = Some(live);
                self.updates.banner_hidden = false;
                self.updates.last_error = None;
                self.set_status(self.tf(
                    "updates.live_ready_status",
                    "已覆蓋更新至 {q}，重新啟動後套用",
                    None,
                    Some(&tag),
                ));
            }
            ExtOutcome::Failed(msg) => {
                self.updates.external_updater = None;
                self.updates.last_error = Some(UpdateError::Io(msg.clone()));
                self.set_status(format!(
                    "{}：{msg}",
                    self.t("updates.download_failed", "下載更新失敗")
                ));
            }
            ExtOutcome::Cancelled => {
                self.updates.external_updater = None;
            }
        }

        // Tests and automated screenshots must never access the network.
        if !cfg!(test)
            && self.screenshot.is_none()
            && self.settings.auto_check_updates
            && !self.updates.busy()
            && due(self.settings.last_update_check, now())
        {
            self.start_update_check(ctx, false);
        }

        if let Some(rx) = &self.updates.check_rx {
            match rx.try_recv() {
                Ok(result) => {
                    self.updates.check_rx = None;
                    let manual = self.updates.check_manual;
                    match result {
                        Ok(Some(info)) => {
                            if manual || info.tag != self.settings.skipped_update {
                                if self.updates.prepared.as_ref().is_some_and(|p| match p {
                                    PreparedUpdate::InPlace(a) => a.tag != info.tag,
                                    PreparedUpdate::Downloaded { tag, .. } => tag != &info.tag,
                                }) {
                                    self.updates.discard_prepared();
                                }
                                self.updates.last_error = None;
                                self.updates.up_to_date = false;
                                self.updates.available = Some(info);
                                self.updates.banner_hidden = false;
                                if manual {
                                    self.open_update_dialog();
                                }
                            }
                        }
                        Ok(None) if manual => {
                            self.updates.clear_offer();
                            self.updates.up_to_date = true;
                            self.set_status(self.t("updates.current", "目前已是最新版本"));
                            self.open_update_dialog();
                        }
                        Err(e) if manual => {
                            let detail = self.format_update_error(&e);
                            self.set_status(format!(
                                "{}：{detail}",
                                self.t("updates.failed", "無法檢查更新")
                            ));
                        }
                        _ => (),
                    }
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.updates.check_rx = None;
                    if self.updates.check_manual {
                        self.set_status(self.t("updates.failed", "無法檢查更新"));
                    }
                }
            }
        }

        let mut finished: Option<Result<PreparedUpdate, UpdateError>> = None;
        if let Some(job) = self.updates.job.as_mut() {
            loop {
                match job.rx.try_recv() {
                    Ok(DownloadMsg::Progress(p)) => job.progress = p,
                    Ok(DownloadMsg::Done(res)) => {
                        finished = Some(res);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finished = Some(Err(UpdateError::Io("update worker stopped".into())));
                        break;
                    }
                }
            }
        }
        if let Some(result) = finished {
            self.updates.job = None;
            match result {
                Ok(prepared) => {
                    self.updates.last_error = None;
                    self.updates.prepared = Some(prepared);
                }
                Err(UpdateError::Cancelled) => {
                    self.updates.last_error = None;
                    self.set_status(self.t("updates.cancelled", "已取消下載更新"));
                }
                Err(err) => {
                    let msg = self.format_update_error(&err);
                    self.updates.last_error = Some(err);
                    self.set_status(format!(
                        "{}：{msg}",
                        self.t("updates.download_failed", "下載更新失敗")
                    ));
                }
            }
        }
    }

    pub(super) fn update_banner(&mut self, ui: &mut egui::Ui) {
        if self.updates.banner_hidden || matches!(self.dialog, Some(Dialog::Update)) {
            return;
        }
        let info = self.updates.available.clone();
        if info.is_none()
            && self.updates.external_updater.is_none()
            && self.updates.installed_live.is_none()
        {
            return;
        }
        // These buttons would replace a dialog the user is still working in.
        let idle = self.dialog.is_none() && self.confirm.is_none();
        let mut open_dialog = false;
        let mut restart_now = false;
        let mut skip_version = false;
        let mut dismiss = false;
        egui::Panel::top("update-notice").show(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                if let Some(ext) = &self.updates.external_updater {
                    let label = match &ext.status {
                        UpdaterStatus::Starting | UpdaterStatus::WaitingForParent => {
                            format!("{} {}…", self.t("updates.updating", "正在更新"), ext.tag)
                        }
                        UpdaterStatus::Downloading {
                            downloaded,
                            total: Some(total),
                        } if *total > 0 => {
                            let pct = ((*downloaded as f64 / *total as f64) * 100.0)
                                .clamp(0.0, 100.0) as u32;
                            format!(
                                "{} {} ({pct}%)",
                                self.t("updates.downloading", "正在下載更新"),
                                ext.tag
                            )
                        }
                        UpdaterStatus::Downloading { .. } => format!(
                            "{} {}…",
                            self.t("updates.downloading", "正在下載更新"),
                            ext.tag
                        ),
                        UpdaterStatus::Verifying => self
                            .t("updates.verifying", "正在驗證 SHA-256 校驗碼…")
                            .to_string(),
                        UpdaterStatus::Extracting => self
                            .t("updates.extracting", "正在解壓縮更新套件…")
                            .to_string(),
                        UpdaterStatus::Installing => self
                            .t("updates.installing", "正在覆蓋安裝新版本…")
                            .to_string(),
                        UpdaterStatus::Installed { tag } => self.tf(
                            "updates.live_ready_status",
                            "已覆蓋更新至 {q}，重新啟動後套用",
                            None,
                            Some(tag),
                        ),
                        UpdaterStatus::Failed { .. } | UpdaterStatus::Cancelled => self
                            .t("updates.download_failed", "下載更新失敗")
                            .to_string(),
                    };
                    ui.label(label);
                } else if let Some(live) = &self.updates.installed_live {
                    ui.label(self.tf(
                        "updates.live_ready_status",
                        "已覆蓋更新至 {q}，重新啟動後套用",
                        None,
                        Some(&live.tag),
                    ));
                    let label = self.t("updates.restart_app", "立即重新啟動");
                    if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                        restart_now = true;
                    }
                    if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                        dismiss = true;
                    }
                } else if let Some(job) = &self.updates.job {
                    let label = match &job.progress {
                        DownloadProgress::Downloading {
                            downloaded,
                            total: Some(total),
                        } if *total > 0 => {
                            let pct = ((*downloaded as f64 / *total as f64) * 100.0)
                                .clamp(0.0, 100.0) as u32;
                            format!(
                                "{} {} ({pct}%)",
                                self.t("updates.downloading", "正在下載更新"),
                                job.tag
                            )
                        }
                        DownloadProgress::Downloading { .. } => {
                            format!(
                                "{} {}…",
                                self.t("updates.downloading", "正在下載更新"),
                                job.tag
                            )
                        }
                        DownloadProgress::Verifying => self
                            .t("updates.verifying", "正在驗證 SHA-256 校驗碼…")
                            .to_string(),
                        DownloadProgress::Preparing => {
                            self.t("updates.preparing", "正在準備安裝檔…").to_string()
                        }
                    };
                    ui.label(label);
                    let label = self.t("updates.view_progress", "檢視進度");
                    if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                        open_dialog = true;
                    }
                } else if matches!(self.updates.prepared, Some(PreparedUpdate::InPlace(_))) {
                    let tag = info.as_ref().map(|i| i.tag.as_str()).unwrap_or("");
                    ui.label(format!(
                        "{} {tag}",
                        self.t("updates.ready_short", "更新已就緒"),
                    ));
                    let label = self.t("updates.restart_now", "重新啟動並更新");
                    if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                        restart_now = true;
                    }
                    if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                        dismiss = true;
                    }
                } else if let Some(info) = &info {
                    ui.label(format!(
                        "{} {}",
                        self.t("updates.available", "有新版本"),
                        info.tag
                    ));
                    let label = self.t("updates.view_update", "檢視更新…");
                    if ui.add_enabled(idle, egui::Button::new(label)).clicked() {
                        open_dialog = true;
                    }
                    if ui.button(self.t("updates.skip", "略過此版本")).clicked() {
                        skip_version = true;
                    }
                    if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                        dismiss = true;
                    }
                }
            });
        });
        if open_dialog {
            self.open_update_dialog();
        } else if restart_now {
            self.trigger_update_restart();
        } else if skip_version && let Some(info) = info {
            self.settings.skipped_update = info.tag;
            self.save_settings();
            self.updates.clear_offer();
        } else if dismiss {
            self.updates.banner_hidden = true;
        }
    }

    pub(super) fn update_dialog(
        &mut self,
        ctx: &egui::Context,
        opened: bool,
        ignore_keys: bool,
        open: &mut bool,
        close: &mut bool,
    ) {
        let Some(info) = self.updates.available.clone() else {
            if self.updates.up_to_date {
                let title = self.t("updates.dialog_title", "軟體更新");
                let w = dialog_width(ctx, 360.0);
                dialog_window(ctx, title)
                    .open(open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, w);
                        ui.label(
                            RichText::new(self.t("updates.current", "目前已是最新版本"))
                                .size(15.0)
                                .strong(),
                        );
                        dialog_body(ui, opened, |ui| {
                            ui.label(
                                RichText::new(format!("MadEdit v{}", env!("CARGO_PKG_VERSION")))
                                    .weak(),
                            );
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, self.t("btn.ok", "確定")).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                *close = true;
                            }
                        });
                    });
                if *close || !*open {
                    self.updates.up_to_date = false;
                }
            } else {
                *close = true;
            }
            return;
        };
        let target = self.updates.install_target().clone();
        let can_in_place = target.can_replace_in_place();
        let can_download = info.asset.as_ref().is_some_and(|a| a.sha256_url.is_some());

        let mut start_download = false;
        let mut cancel_download = false;
        let mut restart_now = false;
        let mut reveal_file: Option<std::path::PathBuf> = None;
        let mut open_browser_url: Option<String> = None;
        let mut skip_version = false;

        let title = self.t("updates.dialog_title", "軟體更新");
        let w = dialog_width(ctx, 480.0);

        dialog_window(ctx, title)
            .open(open)
            .resizable(false)
            .show(ctx, |ui| {
                begin_dialog(ui, w);
                let mut version_line = format!(
                    "v{}  →  {}",
                    env!("CARGO_PKG_VERSION"),
                    info.tag
                );
                if info.prerelease {
                    version_line.push_str(&format!(
                        " ({})",
                        self.t("updates.prerelease_badge", "預覽版")
                    ));
                }
                ui.label(RichText::new(version_line).size(15.0).strong());

                dialog_body(ui, opened, |ui| {
                    if let Some(asset) = &info.asset {
                        let size_text = if asset.size > 0 {
                            format!(" ({})", format_bytes(asset.size))
                        } else {
                            String::new()
                        };
                        ui.label(
                            RichText::new(format!("{}{size_text}", asset.name)).weak(),
                        );
                    } else if let Some(expected) = &info.expected_asset_name {
                        ui.add(
                            egui::Label::new(
                                RichText::new(self.tf(
                                    "updates.no_asset",
                                    "此發行未包含符合本平台的安裝檔（{q}），請改至瀏覽器下載。",
                                    None,
                                    Some(expected),
                                ))
                                .color(ui.visuals().warn_fg_color),
                            )
                            .wrap(),
                        );
                    }

                    if let InstallTarget::DownloadOnly { reason } = &target {
                        ui.add_space(4.0);
                        ui.add(
                            egui::Label::new(
                                RichText::new(self.download_only_reason_text(*reason)).weak(),
                            )
                            .wrap(),
                        );
                    }

                    if !info.notes.is_empty() {
                        ui.add_space(6.0);
                        ui.label(
                            RichText::new(self.t("updates.release_notes", "更新說明")).strong(),
                        );
                        form::card(ui, egui::Margin::same(8), |ui| {
                            egui::ScrollArea::vertical()
                                .id_salt("update-release-notes")
                                .auto_shrink([false, false])
                                .min_scrolled_height(110.0)
                                .max_height(180.0)
                                .show(ui, |ui| {
                                    ui.add(egui::Label::new(&info.notes).wrap());
                                });
                        });
                    }

                    if let Some(ext) = &self.updates.external_updater {
                        ui.add_space(8.0);
                        match &ext.status {
                            UpdaterStatus::Downloading { downloaded, total } => {
                                let (frac, text) = match total {
                                    Some(t) if *t > 0 => {
                                        let f = (*downloaded as f32 / *t as f32).clamp(0.0, 1.0);
                                        (
                                            f,
                                            format!(
                                                "{} / {} ({}%)",
                                                format_bytes(*downloaded),
                                                format_bytes(*t),
                                                (f * 100.0) as u32
                                            ),
                                        )
                                    }
                                    _ => (0.0, format_bytes(*downloaded)),
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .text(text)
                                        .animate(total.is_none()),
                                );
                            }
                            UpdaterStatus::Verifying => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(self.t(
                                            "updates.verifying",
                                            "正在驗證 SHA-256 校驗碼…",
                                        ))
                                        .animate(true),
                                );
                            }
                            UpdaterStatus::Extracting => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(self.t("updates.extracting", "正在解壓縮更新套件…"))
                                        .animate(true),
                                );
                            }
                            UpdaterStatus::Installing => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(self.t("updates.installing", "正在覆蓋安裝新版本…"))
                                        .animate(true),
                                );
                            }
                            _ => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(
                                            self.t("updates.updater_launched", "已啟動獨立更新程式"),
                                        )
                                        .animate(true),
                                );
                            }
                        }
                    } else if self.updates.installed_live.is_some() {
                        ui.add_space(8.0);
                        ui.add(
                            egui::Label::new(self.t(
                                "updates.live_installed",
                                "新版本已覆蓋完成。您可以繼續編輯，或立即重新啟動 MadEdit 以套用新版本。",
                            ))
                            .wrap(),
                        );
                    } else if let Some(job) = &self.updates.job {
                        ui.add_space(8.0);
                        match &job.progress {
                            DownloadProgress::Downloading { downloaded, total } => {
                                let (frac, text) = match total {
                                    Some(t) if *t > 0 => {
                                        let f = (*downloaded as f32 / *t as f32).clamp(0.0, 1.0);
                                        (
                                            f,
                                            format!(
                                                "{} / {} ({}%)",
                                                format_bytes(*downloaded),
                                                format_bytes(*t),
                                                (f * 100.0) as u32
                                            ),
                                        )
                                    }
                                    _ => (0.0, format_bytes(*downloaded)),
                                };
                                ui.add(
                                    egui::ProgressBar::new(frac)
                                        .text(text)
                                        .animate(total.is_none()),
                                );
                            }
                            DownloadProgress::Verifying => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(self.t(
                                            "updates.verifying",
                                            "正在驗證 SHA-256 校驗碼…",
                                        ))
                                        .animate(true),
                                );
                            }
                            DownloadProgress::Preparing => {
                                ui.add(
                                    egui::ProgressBar::new(1.0)
                                        .text(self.t("updates.preparing", "正在準備安裝檔…"))
                                        .animate(true),
                                );
                            }
                        }
                    } else if let Some(prepared) = &self.updates.prepared {
                        ui.add_space(8.0);
                        match prepared {
                            PreparedUpdate::InPlace(_) => {
                                ui.add(
                                    egui::Label::new(self.t(
                                        "updates.ready_in_place",
                                        "更新檔已通過 SHA-256 驗證並準備就緒，重新啟動後將自動完成安裝。",
                                    ))
                                    .wrap(),
                                );
                            }
                            PreparedUpdate::Downloaded { file_path, .. } => {
                                let display = crate::core::display_path(file_path);
                                ui.add(
                                    egui::Label::new(self.tf(
                                        "updates.ready_downloaded",
                                        "已下載並驗證完成：{q}",
                                        None,
                                        Some(&display),
                                    ))
                                    .wrap(),
                                );
                            }
                        }
                    } else if let Some(err) = &self.updates.last_error {
                        ui.add_space(8.0);
                        let msg = self.format_update_error(err);
                        ui.add(
                            egui::Label::new(
                                RichText::new(msg).color(ui.visuals().error_fg_color),
                            )
                            .wrap(),
                        );
                    }

                    // Not in the footer: four translated buttons do not fit on its single row.
                    if self.updates.job.is_none()
                        && self.updates.external_updater.is_none()
                        && self.updates.installed_live.is_none()
                        && self.updates.prepared.is_none()
                    {
                        ui.add_space(8.0);
                        ui.horizontal_wrapped(|ui| {
                            if ui.button(self.t("updates.skip", "略過此版本")).clicked() {
                                skip_version = true;
                            }
                            if can_download
                                && ui
                                    .button(self.t("updates.open_browser", "瀏覽器開啟"))
                                    .clicked()
                            {
                                open_browser_url = Some(info.html_url.clone());
                            }
                        });
                    }
                });

                footer(ui, |ui| {
                    if self.updates.external_updater.is_some() {
                        if primary_button(ui, self.t("updates.background", "背景執行")).clicked()
                        {
                            *close = true;
                        }
                    } else if self.updates.installed_live.is_some() {
                        if primary_button(
                            ui,
                            self.t("updates.restart_app", "立即重新啟動"),
                        )
                        .clicked()
                            || enter_pressed(ui, ignore_keys)
                        {
                            restart_now = true;
                        }
                        if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                            *close = true;
                        }
                    } else if self.updates.job.is_some() {
                        if primary_button(ui, self.t("updates.background", "背景執行")).clicked()
                        {
                            *close = true;
                        }
                        if ui
                            .button(self.t("updates.cancel_download", "取消下載"))
                            .clicked()
                        {
                            cancel_download = true;
                        }
                    } else if let Some(prepared) = &self.updates.prepared {
                        match prepared {
                            PreparedUpdate::InPlace(_) => {
                                if primary_button(
                                    ui,
                                    self.t("updates.restart_now", "重新啟動並更新"),
                                )
                                .clicked()
                                    || enter_pressed(ui, ignore_keys)
                                {
                                    restart_now = true;
                                }
                                if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                                    *close = true;
                                }
                            }
                            PreparedUpdate::Downloaded { file_path, .. } => {
                                if primary_button(
                                    ui,
                                    self.t("updates.reveal_file", "顯示檔案位置"),
                                )
                                .clicked()
                                    || enter_pressed(ui, ignore_keys)
                                {
                                    reveal_file = Some(file_path.clone());
                                }
                                if ui.button(self.t("btn.close", "關閉")).clicked() {
                                    *close = true;
                                }
                            }
                        }
                    } else if can_download {
                        let primary_label = if can_in_place {
                            self.t("updates.download_install", "下載並更新")
                        } else {
                            self.t("updates.download_file", "下載更新檔")
                        };
                        if primary_button(ui, primary_label).clicked()
                            || enter_pressed(ui, ignore_keys)
                        {
                            start_download = true;
                        }
                        if ui.button(self.t("updates.later", "稍後提醒")).clicked() {
                            *close = true;
                        }
                    } else {
                        if primary_button(ui, self.t("updates.download", "查看更新／前往下載"))
                            .clicked()
                            || enter_pressed(ui, ignore_keys)
                        {
                            open_browser_url = Some(info.html_url.clone());
                        }
                        if ui.button(self.t("btn.close", "關閉")).clicked() {
                            *close = true;
                        }
                    }
                });
            });

        if start_download {
            self.start_update_download(ctx);
        } else if cancel_download {
            self.updates.cancel_download();
        } else if restart_now {
            self.trigger_update_restart();
        } else if let Some(path) = reveal_file {
            reveal_path_in_file_manager(&path);
        } else if let Some(url) = open_browser_url {
            let target_url = if crate::core::update::validate_download_url(&url).is_ok() {
                url
            } else {
                RELEASES_URL.to_string()
            };
            ctx.open_url(egui::OpenUrl::new_tab(target_url));
        } else if skip_version {
            self.settings.skipped_update = info.tag;
            self.save_settings();
            self.updates.clear_offer();
            *close = true;
        }
    }

    fn download_only_reason_text(&self, reason: DownloadOnlyReason) -> &'static str {
        match reason {
            DownloadOnlyReason::DevBuild => self.t(
                "updates.reason_dev",
                "開發建置不支援自動替換；將下載並驗證檔案供手動安裝。",
            ),
            DownloadOnlyReason::ReadOnlyLocation => self.t(
                "updates.reason_readonly",
                "目前安裝位置無寫入權限；將下載並驗證檔案供手動安裝。",
            ),
            DownloadOnlyReason::MountedDiskImage => self.t(
                "updates.reason_dmg",
                "目前正從磁碟映像（DMG）執行；請先將 MadEdit.app 拖曳至「應用程式」後再自動更新，或先下載更新檔。",
            ),
            DownloadOnlyReason::AppTranslocated => self.t(
                "updates.reason_translocated",
                "macOS 目前以隨機隔離路徑執行此程式；請將 MadEdit.app 移至「應用程式」資料夾後再自動更新。",
            ),
            DownloadOnlyReason::NotDedicatedFolder => self.t(
                "updates.reason_not_dedicated",
                "執行檔位於共用資料夾（非專屬 MadEdit 目錄），為避免覆蓋其他檔案將改為下載供手動安裝。",
            ),
            DownloadOnlyReason::NotAppBundle => self.t(
                "updates.reason_not_bundle",
                "目前未從 MadEdit.app 應用程式套件執行；將下載並驗證檔案供手動安裝。",
            ),
            DownloadOnlyReason::SymlinkTarget => self.t(
                "updates.reason_symlink",
                "目前安裝目標為符號連結，為避免誤改目標將改為下載供手動安裝。",
            ),
            DownloadOnlyReason::UnsupportedPlatform => self.t(
                "updates.reason_manual",
                "目前執行方式不支援自動替換；將下載並驗證檔案供手動安裝。",
            ),
        }
    }

    fn format_update_error(&self, err: &UpdateError) -> String {
        format_update_error_for_lang(i18n::resolve(self.settings.ui_language), err)
    }
}

pub(super) fn format_update_error_for_lang(lang: Lang, err: &UpdateError) -> String {
    match err {
        UpdateError::Network(e) => e.clone(),
        UpdateError::InvalidResponse(e) => e.clone(),
        UpdateError::InvalidUrl(u) => i18n::fill(
            i18n::translate(lang, "updates.err_url", "不受信任的下載網址：{q}"),
            None,
            Some(u),
        ),
        UpdateError::NoMatchingAsset(name) => i18n::fill(
            i18n::translate(lang, "updates.err_no_asset", "找不到符合平台的發行檔：{q}"),
            None,
            Some(name),
        ),
        UpdateError::MissingChecksum(name) => i18n::fill(
            i18n::translate(
                lang,
                "updates.err_no_sha",
                "發行版本缺少 SHA-256 校驗檔：{q}",
            ),
            None,
            Some(name),
        ),
        UpdateError::ChecksumMismatch { .. } => i18n::translate(
            lang,
            "updates.err_sha_mismatch",
            "SHA-256 校驗碼不符，已中止更新以確保安全。",
        )
        .to_string(),
        UpdateError::Cancelled => {
            i18n::translate(lang, "updates.cancelled", "已取消下載更新").to_string()
        }
        UpdateError::Io(e) | UpdateError::Extract(e) | UpdateError::Verify(e) => e.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_throttle_and_clock_rollback() {
        assert!(due(0, 100));
        assert!(!due(100, 86499));
        assert!(due(100, 86500));
        assert!(due(100, 50));
    }

    #[test]
    fn format_bytes_scales_units() {
        assert_eq!(format_bytes(512), "512 B");
        assert_eq!(format_bytes(2048), "2 KB");
        assert_eq!(format_bytes(15 * 1024 * 1024), "15.0 MB");
    }
}
