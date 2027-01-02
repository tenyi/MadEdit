// Windows 發行版不顯示主控台視窗
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod app;
mod core;
mod graphics;
#[cfg(target_os = "linux")]
mod linux_menu;
#[cfg(target_os = "macos")]
mod macos;
mod single_instance;
#[cfg(test)]
mod test_support;

use std::path::PathBuf;
use std::sync::Arc;

use eframe::egui;

fn main() -> eframe::Result {
    // Internal updater handoff subcommands run before GUI/macOS/single-instance setup.
    let raw_args: Vec<std::ffi::OsString> = std::env::args_os().skip(1).collect();
    let (update_cmd, remaining_args) = core::update::parse_startup_args(&raw_args);
    match update_cmd {
        Some(core::update::StartupUpdateCmd::RunUpdater(job_path)) => {
            return app::updater_ui::run_updater_window(&job_path);
        }
        Some(core::update::StartupUpdateCmd::Apply(apply_args)) => {
            if let Err(err) = core::update::run_apply_update(&apply_args) {
                eprintln!("MadEdit update apply failed: {err}");
            }
            return Ok(());
        }
        Some(core::update::StartupUpdateCmd::Cleanup(paths)) => {
            core::update::run_cleanup_paths(&paths);
        }
        None => {}
    }
    std::thread::spawn(core::update::sweep_stale_staging);

    #[cfg(target_os = "macos")]
    macos::install();
    // 命令列：MadEdit [檔案...] [--screenshot <輸出.png>]（截圖供自動化測試使用）
    let mut files = Vec::new();
    let mut screenshot = None;
    let mut args = remaining_args.into_iter();
    while let Some(a) = args.next() {
        if a == "--screenshot" {
            screenshot = args.next().map(PathBuf::from);
        } else {
            files.push(PathBuf::from(a));
        }
    }

    // 截圖測試獨立執行，避免把測試檔案送進使用者正在編輯的視窗。
    let instance = if screenshot.is_none() {
        let directory = core::settings::Settings::path()
            .and_then(|p| p.parent().map(PathBuf::from))
            .ok_or_else(|| {
                eframe::Error::AppCreation(Box::new(std::io::Error::other(
                    "找不到 MadEdit 設定目錄",
                )))
            })?;
        match single_instance::Instance::start(&directory, files.clone())
            .map_err(|e| eframe::Error::AppCreation(Box::new(e)))?
        {
            Some(instance) => Some(instance),
            None => return Ok(()),
        }
    } else {
        None
    };

    let settings = core::settings::Settings::load();
    let size = settings.window_size.unwrap_or((1200.0, 780.0));
    let backend = settings.graphics_backend;
    let gpu_pref = settings.gpu_preference;
    let software_fallback = settings.graphics_software_fallback;
    let is_screenshot = screenshot.is_some();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("MadEdit")
        .with_inner_size([size.0.max(400.0), size.1.max(300.0)])
        .with_min_inner_size([400.0, 300.0])
        .with_drag_and_drop(true);
    // Windows：去掉系統標題欄，由 egui 繪製（圖示 + 選單列 + 視窗按鈕），
    // 縮放邊框與拖動由 window_subclass（src/app/titlebar.rs）以 WM_NCHITTEST 補回。
    #[cfg(windows)]
    {
        viewport = viewport.with_decorations(false);
    }
    if let Ok(icon) =
        eframe::icon_data::from_png_bytes(app::icons::app_icon_bytes(settings.app_icon_theme))
    {
        viewport = viewport.with_icon(icon);
    }
    let mut options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // egui 預設向顯示卡要求固定的資源上限（OpenGL 後端用 WebGL2 標準值），
    // 舊版 Mesa 軟體繪製（如 Ubuntu 20.04 的 llvmpipe）達不到時會直接啟動失敗。
    // 這裡把要求值壓到顯示卡實際支援的範圍內；編輯器只畫 2D 介面，用不到那麼多。
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends = graphics::backends_for(backend);
        setup.power_preference = graphics::power_preference_for(gpu_pref);
        setup.native_adapter_selector = graphics::software_adapter_selector(software_fallback);
        let base = setup.device_descriptor.clone();
        setup.device_descriptor = Arc::new(move |adapter| {
            let mut desc = base(adapter);
            desc.required_limits = desc.required_limits.or_worse_values_from(&adapter.limits());
            desc
        });
    }
    let update_handoff: Arc<std::sync::Mutex<Option<core::update::ExitHandoff>>> =
        Arc::new(std::sync::Mutex::new(None));
    let app_handoff = update_handoff.clone();
    let result = eframe::run_native(
        "MadEdit",
        options,
        Box::new(move |cc| {
            let mut app = app::App::new(cc, files, screenshot);
            if let Some(instance) = instance {
                instance.attach_context(&cc.egui_ctx);
                app.instance = Some(instance);
            }
            app.update_handoff = Some(app_handoff);
            Ok(Box::new(app))
        }),
    );
    // Execute the pending update handoff only after `eframe::run_native` returns and drops `App`
    // (releasing `single_instance`'s lock file and GUI resources cleanly).
    if let Some(handoff) = update_handoff.lock().ok().and_then(|mut g| g.take()) {
        let config_dir =
            core::settings::Settings::path().and_then(|p| p.parent().map(PathBuf::from));
        match handoff {
            core::update::ExitHandoff::LaunchUpdater(job) => {
                if let Err(err) = core::update::spawn_updater_process(&job) {
                    eprintln!("MadEdit failed to launch standalone updater: {err}");
                    if let Some(dir) = config_dir.as_deref() {
                        core::update::write_update_notice(
                            dir,
                            &core::update::UpdateNotice::Failed {
                                detail: err.to_string(),
                            },
                        );
                    }
                }
            }
            core::update::ExitHandoff::RestartInstalled {
                kind,
                install_dst,
                cleanup_paths,
            } => {
                if let Err(err) =
                    core::update::launch_restarted_app(kind, &install_dst, &cleanup_paths)
                {
                    eprintln!("MadEdit failed to relaunch updated app: {err}");
                }
            }
            core::update::ExitHandoff::LegacyApply(apply) => {
                if let Err(err) = core::update::spawn_apply_update(&apply, config_dir.as_deref()) {
                    eprintln!("MadEdit failed to launch update helper: {err}");
                    core::update::discard_prepared(&core::update::PreparedUpdate::InPlace(apply));
                    if let Some(dir) = config_dir.as_deref() {
                        core::update::write_update_notice(
                            dir,
                            &core::update::UpdateNotice::Failed {
                                detail: err.to_string(),
                            },
                        );
                    }
                }
            }
        }
    }
    // A non-default graphics setting that cannot start must not brick the program: restore
    // defaults and tell the user on the next start. `WGPU_BACKEND` overriding the setting,
    // screenshot captures, or the default itself failing are not blamed on the setting.
    if !is_screenshot
        && let Err(err) = &result
        && matches!(err, eframe::Error::Wgpu(_))
        && let Some(failed_name) = graphics::failed_override_name(
            backend,
            software_fallback,
            cfg!(windows),
            eframe::egui_wgpu::wgpu::Backends::from_env().is_some(),
        )
    {
        if let Some(dir) =
            core::settings::Settings::path().and_then(|p| p.parent().map(PathBuf::from))
        {
            // Reload instead of reusing the startup snapshot: `on_exit` may have already
            // saved this session's windows, history and geometry — saving the snapshot
            // would roll them back. When startup fails while building the window,
            // `on_exit` never runs, so reloading also keeps any session the user saved
            // in an earlier run. Only the graphics override fields are reset; `save()`
            // creates the settings directory when needed, so the notice has somewhere to go.
            let mut fixed = core::settings::Settings::load();
            fixed.graphics_backend = core::settings::GraphicsBackend::Auto;
            fixed.graphics_software_fallback = false;
            let _ = fixed.save();
            graphics::write_startup_notice_name(&dir, &failed_name);
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use crate::app::icons;
    use crate::core::settings::AppIconTheme;

    /// All embedded application icon variants must decode for eframe's viewport icon.
    #[test]
    fn test_window_icon_decodes() {
        for theme in AppIconTheme::ALL {
            let icon = eframe::icon_data::from_png_bytes(icons::app_icon_bytes(theme)).unwrap();
            assert!(icon.width >= 48 && icon.height >= 48);
        }
        let default_icon =
            eframe::icon_data::from_png_bytes(include_bytes!("../assets/madedit-icon.png"))
                .unwrap();
        assert_eq!((default_icon.width, default_icon.height), (512, 512));
    }
}
