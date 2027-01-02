//! Standalone Multi Commander-style updater window (`MadEdit --run-updater <job.json>`).
//!
//! Runs as an independent process outside `single_instance` and editor session state.
//! - On Windows (`wait_for_parent == true`): waits for MadEdit to exit, downloads, verifies
//!   SHA-256, extracts, overwrites the installation with rollback, and relaunches MadEdit.
//! - On macOS and Linux (`wait_for_parent == false`): performs the full download, verification,
//!   and atomic replacement while MadEdit stays open, then prompts to restart safely.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::time::{Duration, Instant};

use eframe::egui::{self, RichText};

use super::dialogs::primary_button;
use super::fonts::FontManager;
use super::form;
use super::i18n::{self, Lang};
use super::updates::{format_bytes, format_update_error_for_lang};
use crate::core::settings::Settings;
use crate::core::update::{
    RELEASES_URL, UpdateError, UpdateJob, UpdaterLock, UpdaterStatus, execute_updater_job,
    is_process_alive, launch_restarted_app, read_update_job,
};

const AUTO_RELAUNCH_DELAY: Duration = Duration::from_millis(1200);

enum WorkerMsg {
    Status(UpdaterStatus),
    Finished(Result<Vec<PathBuf>, UpdateError>),
}

enum UpdaterState {
    StartupError(String),
    Running {
        status: UpdaterStatus,
        rx: Receiver<WorkerMsg>,
        cancel: Arc<AtomicBool>,
    },
    Installed {
        cleanup_paths: Vec<PathBuf>,
        finished_at: Instant,
        parent_alive: bool,
        last_parent_check: Instant,
        relaunch_error: Option<String>,
        auto_relaunch_triggered: bool,
    },
    Failed {
        message: String,
        cancelled: bool,
    },
}

struct UpdaterApp {
    lang: Lang,
    job: Option<UpdateJob>,
    _lock: Option<UpdaterLock>,
    state: UpdaterState,
}

impl UpdaterApp {
    fn new(
        cc: &eframe::CreationContext<'_>,
        settings: &Settings,
        job_result: Result<UpdateJob, String>,
        lock_result: Result<UpdaterLock, String>,
    ) -> Self {
        let lang = i18n::resolve(settings.ui_language);
        let mut fonts = FontManager::new();
        fonts.apply(&cc.egui_ctx, "", &settings.ui_font_family);
        super::apply_settings_style(&cc.egui_ctx, settings);

        match (job_result, lock_result) {
            (Ok(job), Ok(lock)) => {
                let mut app = Self {
                    lang,
                    job: Some(job),
                    _lock: Some(lock),
                    state: UpdaterState::StartupError(String::new()),
                };
                app.start_worker(&cc.egui_ctx);
                app
            }
            (Err(err), _) | (_, Err(err)) => Self {
                lang,
                job: None,
                _lock: None,
                state: UpdaterState::StartupError(err),
            },
        }
    }

    fn t<'a>(&self, key: &str, zh_tw: &'a str) -> &'a str {
        i18n::translate(self.lang, key, zh_tw)
    }

    fn tf(&self, key: &str, zh_tw: &str, n: Option<usize>, q: Option<&str>) -> String {
        i18n::fill(self.t(key, zh_tw), n, q)
    }

    fn start_worker(&mut self, ctx: &egui::Context) {
        let Some(job) = self.job.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let initial = if job.wait_for_parent {
            UpdaterStatus::WaitingForParent
        } else {
            UpdaterStatus::Starting
        };
        self.state = UpdaterState::Running {
            status: initial,
            rx,
            cancel: cancel.clone(),
        };
        let worker_ctx = ctx.clone();
        std::thread::spawn(move || {
            let status_tx = tx.clone();
            let status_ctx = worker_ctx.clone();
            let res = execute_updater_job(&job, cancel, move |st| {
                let _ = status_tx.send(WorkerMsg::Status(st));
                status_ctx.request_repaint();
            });
            let _ = tx.send(WorkerMsg::Finished(res));
            worker_ctx.request_repaint();
        });
    }

    fn poll_worker(&mut self, ctx: &egui::Context) {
        let mut finished: Option<Result<Vec<PathBuf>, UpdateError>> = None;
        if let UpdaterState::Running { status, rx, .. } = &mut self.state {
            loop {
                match rx.try_recv() {
                    Ok(WorkerMsg::Status(st)) => *status = st,
                    Ok(WorkerMsg::Finished(res)) => {
                        finished = Some(res);
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finished = Some(Err(UpdateError::Io("updater worker stopped".into())));
                        break;
                    }
                }
            }
            ctx.request_repaint_after(Duration::from_millis(120));
        }

        if let Some(res) = finished {
            let now = Instant::now();
            match res {
                Ok(cleanup_paths) => {
                    let parent_alive = self
                        .job
                        .as_ref()
                        .is_some_and(|j| !j.wait_for_parent && is_process_alive(j.parent_pid));
                    self.state = UpdaterState::Installed {
                        cleanup_paths,
                        finished_at: now,
                        parent_alive,
                        last_parent_check: now,
                        relaunch_error: None,
                        auto_relaunch_triggered: false,
                    };
                }
                Err(UpdateError::Cancelled) => {
                    self.state = UpdaterState::Failed {
                        message: self.t("updates.cancelled", "已取消下載更新").to_string(),
                        cancelled: true,
                    };
                }
                Err(err) => {
                    let message = format_update_error_for_lang(self.lang, &err);
                    self.state = UpdaterState::Failed {
                        message,
                        cancelled: false,
                    };
                }
            }
        }

        // Handle auto-relaunch on Windows and parent-liveness polling on macOS/Linux.
        let mut do_windows_relaunch = false;
        if let UpdaterState::Installed {
            finished_at,
            parent_alive,
            last_parent_check,
            auto_relaunch_triggered,
            ..
        } = &mut self.state
            && let Some(job) = &self.job
        {
            if job.wait_for_parent {
                if !*auto_relaunch_triggered {
                    if finished_at.elapsed() >= AUTO_RELAUNCH_DELAY {
                        *auto_relaunch_triggered = true;
                        do_windows_relaunch = true;
                    } else {
                        ctx.request_repaint_after(Duration::from_millis(150));
                    }
                }
            } else if *parent_alive && last_parent_check.elapsed() >= Duration::from_millis(500) {
                *parent_alive = is_process_alive(job.parent_pid);
                *last_parent_check = Instant::now();
                ctx.request_repaint_after(Duration::from_millis(500));
            } else if *parent_alive {
                ctx.request_repaint_after(Duration::from_millis(500));
            }
        }

        if do_windows_relaunch {
            self.relaunch_or_signal(ctx);
        }
    }

    fn relaunch_or_signal(&mut self, ctx: &egui::Context) {
        let Some(job) = self.job.clone() else {
            return;
        };
        let cleanup_paths = match &self.state {
            UpdaterState::Installed { cleanup_paths, .. } => cleanup_paths.clone(),
            _ => Vec::new(),
        };

        // On macOS/Linux, if MadEdit is still running, ask it to restart safely through its own
        // unsaved-file confirmation flow instead of launching a duplicate process.
        if !job.wait_for_parent
            && is_process_alive(job.parent_pid)
            && let Some(config_dir) = &job.config_dir
            && crate::single_instance::Instance::request_restart(config_dir).is_ok()
        {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            return;
        }

        match launch_restarted_app(job.kind, &job.install_dst, &cleanup_paths) {
            Ok(()) => ctx.send_viewport_cmd(egui::ViewportCommand::Close),
            Err(err) => {
                if let UpdaterState::Installed { relaunch_error, .. } = &mut self.state {
                    *relaunch_error = Some(err.to_string());
                }
            }
        }
    }

    fn step_index(status: &UpdaterStatus) -> usize {
        match status {
            UpdaterStatus::Starting | UpdaterStatus::WaitingForParent => 0,
            UpdaterStatus::Downloading { .. } => 1,
            UpdaterStatus::Verifying => 2,
            UpdaterStatus::Extracting => 3,
            UpdaterStatus::Installing => 4,
            UpdaterStatus::Installed { .. } => 5,
            UpdaterStatus::Failed { .. } | UpdaterStatus::Cancelled => 0,
        }
    }

    fn render_steps(&self, ui: &mut egui::Ui, wait_for_parent: bool) {
        let steps: &[(usize, &str, &str)] = &[
            (0, "updates.step_wait", "等待 MadEdit 關閉"),
            (1, "updates.step_download", "下載更新檔"),
            (2, "updates.step_verify", "驗證 SHA-256 校驗碼"),
            (3, "updates.step_extract", "解壓縮與驗證套件"),
            (4, "updates.step_install", "覆蓋安裝程式檔案"),
        ];

        let (active_step, all_done, is_failed) = match &self.state {
            UpdaterState::Running { status, .. } => (Self::step_index(status), false, false),
            UpdaterState::Installed { .. } => (5, true, false),
            UpdaterState::Failed { .. } | UpdaterState::StartupError(_) => (0, false, true),
        };

        form::card(ui, egui::Margin::same(10), |ui| {
            for &(idx, key, zh) in steps {
                if idx == 0 && !wait_for_parent {
                    continue;
                }
                let label = self.t(key, zh);
                let (marker, color, strong) = if all_done || (!is_failed && idx < active_step) {
                    ("✓", ui.visuals().hyperlink_color, false)
                } else if !is_failed && idx == active_step {
                    ("●", ui.visuals().strong_text_color(), true)
                } else {
                    ("○", ui.visuals().weak_text_color(), false)
                };
                ui.horizontal(|ui| {
                    ui.label(RichText::new(marker).color(color).strong());
                    let text = RichText::new(label).color(if strong {
                        ui.visuals().strong_text_color()
                    } else if all_done || (!is_failed && idx < active_step) {
                        ui.visuals().text_color()
                    } else {
                        ui.visuals().weak_text_color()
                    });
                    ui.label(if strong { text.strong() } else { text });
                });
            }
        });
    }
}

impl eframe::App for UpdaterApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        self.poll_worker(&ctx);

        let mut retry = false;
        let mut cancel_now = false;
        let mut relaunch_now = false;
        let mut close_now = false;
        let mut open_releases = false;

        egui::CentralPanel::default().show(ui, |ui| {
            ui.vertical(|ui| {
                if let Some(job) = &self.job {
                    ui.label(
                        RichText::new(format!("MadEdit  v{}  →  {}", job.current_version, job.tag))
                            .size(16.0)
                            .strong(),
                    );
                    let size_text = if job.asset_size > 0 {
                        format!(" ({})", format_bytes(job.asset_size))
                    } else {
                        String::new()
                    };
                    ui.label(RichText::new(format!("{}{size_text}", job.asset_name)).weak());
                    ui.add_space(8.0);
                    self.render_steps(ui, job.wait_for_parent);
                } else {
                    ui.label(
                        RichText::new(self.t("updates.updater_title", "MadEdit 更新程式"))
                            .size(16.0)
                            .strong(),
                    );
                }

                ui.add_space(10.0);

                match &self.state {
                    UpdaterState::StartupError(err) => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(err).color(ui.visuals().error_fg_color),
                            )
                            .wrap(),
                        );
                    }
                    UpdaterState::Running { status, .. } => match status {
                        UpdaterStatus::Starting | UpdaterStatus::WaitingForParent => {
                            ui.add(
                                egui::ProgressBar::new(1.0)
                                    .text(self.t("updates.waiting_exit", "正在等待 MadEdit 關閉…"))
                                    .animate(true),
                            );
                        }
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
                                    .text(
                                        self.t("updates.verifying", "正在驗證 SHA-256 校驗碼…"),
                                    )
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
                        UpdaterStatus::Installed { .. }
                        | UpdaterStatus::Failed { .. }
                        | UpdaterStatus::Cancelled => {}
                    },
                    UpdaterState::Installed {
                        parent_alive,
                        relaunch_error,
                        ..
                    } => {
                        let tag = self.job.as_ref().map(|j| j.tag.as_str()).unwrap_or("");
                        let wait_for_parent = self.job.as_ref().is_some_and(|j| j.wait_for_parent);
                        ui.add(
                            egui::ProgressBar::new(1.0)
                                .text(self.tf("updates.applied", "已更新至 {q}", None, Some(tag))),
                        );
                        ui.add_space(6.0);
                        let note = if wait_for_parent {
                            self.t(
                                "updates.relaunching",
                                "更新已完成，正在重新啟動 MadEdit…",
                            )
                        } else if *parent_alive {
                            self.t(
                                "updates.live_installed",
                                "新版本已覆蓋完成。您可以繼續編輯，或立即重新啟動 MadEdit 以套用新版本。",
                            )
                        } else {
                            self.t(
                                "updates.live_installed_closed",
                                "新版本已覆蓋安裝完成，現在可以啟動 MadEdit。",
                            )
                        };
                        ui.add(egui::Label::new(note).wrap());
                        if let Some(err) = relaunch_error {
                            ui.add_space(4.0);
                            ui.add(
                                egui::Label::new(
                                    RichText::new(err).color(ui.visuals().error_fg_color),
                                )
                                .wrap(),
                            );
                        }
                    }
                    UpdaterState::Failed { message, .. } => {
                        ui.add(
                            egui::Label::new(
                                RichText::new(message).color(ui.visuals().error_fg_color),
                            )
                            .wrap(),
                        );
                    }
                }

                ui.add_space(12.0);
                ui.separator();
                ui.add_space(6.0);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    match &self.state {
                        UpdaterState::StartupError(_) => {
                            if primary_button(ui, self.t("btn.close", "關閉")).clicked() {
                                close_now = true;
                            }
                        }
                        UpdaterState::Running { .. } => {
                            if ui
                                .button(self.t("updates.cancel_download", "取消下載"))
                                .clicked()
                            {
                                cancel_now = true;
                            }
                        }
                        UpdaterState::Installed { parent_alive, .. } => {
                            let wait_for_parent =
                                self.job.as_ref().is_some_and(|j| j.wait_for_parent);
                            let primary_label = if wait_for_parent || !*parent_alive {
                                self.t("updates.launch_now", "啟動 MadEdit")
                            } else {
                                self.t("updates.restart_app", "立即重新啟動")
                            };
                            if primary_button(ui, primary_label).clicked() {
                                relaunch_now = true;
                            }
                            if !wait_for_parent
                                && ui.button(self.t("btn.close", "關閉")).clicked()
                            {
                                close_now = true;
                            }
                        }
                        UpdaterState::Failed { cancelled, .. } => {
                            if ui.button(self.t("btn.close", "關閉")).clicked() {
                                close_now = true;
                            }
                            if !cancelled
                                && ui
                                    .button(self.t("updates.open_browser", "瀏覽器開啟"))
                                    .clicked()
                            {
                                open_releases = true;
                            }
                            if primary_button(ui, self.t("updates.retry", "重試")).clicked() {
                                retry = true;
                            }
                        }
                    }
                });
            });
        });

        if cancel_now {
            if let UpdaterState::Running { cancel, .. } = &self.state {
                cancel.store(true, Ordering::Relaxed);
            }
        } else if retry {
            self.start_worker(&ctx);
        } else if relaunch_now {
            self.relaunch_or_signal(&ctx);
        } else if open_releases {
            ctx.open_url(egui::OpenUrl::new_tab(RELEASES_URL));
        } else if close_now {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }

    fn on_exit(&mut self) {
        if let UpdaterState::Running { cancel, .. } = &self.state {
            cancel.store(true, Ordering::Relaxed);
        }
    }
}

/// Runs the standalone updater window for the job manifest at `job_path`.
pub fn run_updater_window(job_path: &Path) -> eframe::Result {
    let settings = Settings::load();
    let lang = i18n::resolve(settings.ui_language);
    let title = i18n::translate(lang, "updates.updater_title", "MadEdit 更新程式").to_string();

    let job_result = read_update_job(job_path);
    let lock_result = UpdaterLock::try_acquire();

    let mut viewport = egui::ViewportBuilder::default()
        .with_title(title)
        .with_inner_size([480.0, 300.0])
        .with_min_inner_size([420.0, 250.0])
        .with_resizable(false)
        .with_decorations(true);

    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(super::icons::app_icon_bytes(settings.app_icon_theme))
    {
        viewport = viewport.with_icon(icon);
    }

    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends =
            crate::graphics::backends_for(settings.graphics_backend);
        setup.power_preference = crate::graphics::power_preference_for(settings.gpu_preference);
        setup.native_adapter_selector =
            crate::graphics::software_adapter_selector(settings.graphics_software_fallback);
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| {
            let mut desc = base(adapter);
            desc.required_limits = desc.required_limits.or_worse_values_from(&adapter.limits());
            desc
        });
    }

    eframe::run_native(
        "MadEditUpdater",
        options,
        Box::new(move |cc| {
            Ok(Box::new(UpdaterApp::new(
                cc,
                &settings,
                job_result,
                lock_result,
            )))
        }),
    )
}
