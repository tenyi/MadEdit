//! Graphics backend selection, Windows software fallback, and the startup-failure notice.

use std::sync::Arc;

use crate::core::settings::{GpuPreference, GraphicsBackend};
use eframe::egui_wgpu::NativeAdapterSelectorMethod;
use eframe::egui_wgpu::wgpu::{self, Backend, Backends, DeviceType, PowerPreference};

/// The backend set wgpu uses when no choice is made outside Windows: the platform's primary
/// backends plus OpenGL.
pub fn default_backends() -> Backends {
    Backends::PRIMARY | Backends::GL
}

/// Pure backend mapping: `env` (wgpu's `WGPU_BACKEND` set) wins so it stays available as an
/// escape hatch. On Windows, `Auto` selects DX12 with OpenGL as a fallback (omitting Vulkan,
/// which can hit `DEVICE_LOST` on some hybrid-GPU laptops); elsewhere it maps to the platform
/// default set.
fn resolve_backends(backend: GraphicsBackend, windows: bool, env: Option<Backends>) -> Backends {
    env.unwrap_or(match backend {
        GraphicsBackend::Auto if windows => Backends::DX12 | Backends::GL,
        GraphicsBackend::Auto => default_backends(),
        GraphicsBackend::Vulkan => Backends::VULKAN,
        GraphicsBackend::OpenGL => Backends::GL,
    })
}

/// Backend set for the chosen backend, as passed to the wgpu instance.
pub fn backends_for(backend: GraphicsBackend) -> Backends {
    resolve_backends(backend, cfg!(windows), Backends::from_env())
}

/// Pure mapping of the GPU preference. `env` (wgpu's `WGPU_POWER_PREF`) still wins so it
/// stays available as an escape hatch; "System" asks wgpu for the OS default adapter.
fn resolve_power_preference(pref: GpuPreference, env: Option<PowerPreference>) -> PowerPreference {
    env.unwrap_or(match pref {
        GpuPreference::System => PowerPreference::None,
        GpuPreference::PowerSaving => PowerPreference::LowPower,
        GpuPreference::HighPerformance => PowerPreference::HighPerformance,
    })
}

/// GPU preference passed to the wgpu adapter request.
pub fn power_preference_for(pref: GpuPreference) -> PowerPreference {
    resolve_power_preference(pref, PowerPreference::from_env())
}

/// Pure selection over adapter summaries `(device_type, backend, surface_supported)`: picks
/// a surface-compatible CPU/software adapter, preferring DirectX 12 (WARP on Windows) over
/// other backends.
fn pick_software_adapter_index(candidates: &[(DeviceType, Backend, bool)]) -> Option<usize> {
    candidates
        .iter()
        .enumerate()
        .filter(|(_, (kind, _, supported))| *supported && *kind == DeviceType::Cpu)
        .min_by_key(|(_, (_, backend, _))| match backend {
            Backend::Dx12 => 0,
            Backend::Vulkan => 1,
            Backend::Gl => 2,
            _ => 3,
        })
        .map(|(index, _)| index)
}

/// Native adapter selector that forces a surface-compatible software (CPU) adapter, such as
/// Microsoft Basic Render Driver (WARP) on Windows.
fn select_software_adapter(
    adapters: &[wgpu::Adapter],
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, String> {
    let candidates: Vec<(DeviceType, Backend, bool)> = adapters
        .iter()
        .map(|adapter| {
            let info = adapter.get_info();
            let supported = surface.is_none_or(|s| adapter.is_surface_supported(s));
            (info.device_type, info.backend, supported)
        })
        .collect();
    let Some(index) = pick_software_adapter_index(&candidates) else {
        return Err("no compatible software (CPU) graphics adapter found".to_owned());
    };
    Ok(adapters[index].clone())
}

/// Returns a software-rendering adapter selector when enabled on Windows; always `None` on
/// other platforms so a shared `settings.json` cannot break macOS or Linux.
fn resolve_software_adapter_selector(
    enabled: bool,
    windows: bool,
) -> Option<NativeAdapterSelectorMethod> {
    if windows && enabled {
        Some(Arc::new(select_software_adapter))
    } else {
        None
    }
}

/// Software-rendering adapter selector for `WgpuSetupCreateNew::native_adapter_selector`.
pub fn software_adapter_selector(enabled: bool) -> Option<NativeAdapterSelectorMethod> {
    resolve_software_adapter_selector(enabled, cfg!(windows))
}

impl GraphicsBackend {
    /// ASCII display name used in startup fallback notices.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Vulkan => "Vulkan",
            Self::OpenGL => "OpenGL",
        }
    }
}

/// When startup fails with a wgpu error, returns the display label of the non-default
/// graphics override that should be reset to defaults, or `None` when the failure should not
/// be blamed on settings (default settings, or `WGPU_BACKEND` overriding the backend).
pub fn failed_override_name(
    backend: GraphicsBackend,
    software_fallback: bool,
    windows: bool,
    has_backend_env: bool,
) -> Option<String> {
    if has_backend_env {
        return None;
    }
    let software = windows && software_fallback;
    match (backend, software) {
        (GraphicsBackend::Auto, false) => None,
        (GraphicsBackend::Auto, true) => Some("Software".to_owned()),
        (other, false) => Some(other.display_name().to_owned()),
        (other, true) => Some(format!("{} + Software", other.display_name())),
    }
}

/// Friendly backend name for the Options > Graphics GPU line (wgpu's Debug names like
/// `Dx12` are cryptic); `None` for adapters without a single friendly name, where the
/// caller falls back to wgpu's Debug formatting.
pub fn backend_label(backend: Backend) -> Option<&'static str> {
    match backend {
        Backend::Dx12 => Some("DirectX 12"),
        Backend::Vulkan => Some("Vulkan"),
        Backend::Gl => Some("OpenGL"),
        Backend::Metal => Some("Metal"),
        Backend::BrowserWebGpu | Backend::Noop => None,
    }
}

pub const NOTICE_FILE: &str = "graphics-backend-notice.txt";

/// Called when a start with a non-default graphics setting failed: remember what failed so
/// the next start can tell the user. Best-effort; errors are ignored.
pub fn write_startup_notice_name(dir: &std::path::Path, name: &str) {
    let _ = std::fs::write(dir.join(NOTICE_FILE), name);
}

/// Returns and removes the pending notice, if any.
pub fn take_startup_notice(dir: &std::path::Path) -> Option<String> {
    let path = dir.join(NOTICE_FILE);
    let text = std::fs::read_to_string(&path).ok()?;
    let _ = std::fs::remove_file(&path);
    let trimmed = text.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolve_backends_maps_each_choice_exactly() {
        let no_env = None;
        assert_eq!(
            resolve_backends(GraphicsBackend::Auto, true, no_env),
            Backends::DX12 | Backends::GL
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::Vulkan, true, no_env),
            Backends::VULKAN
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::OpenGL, true, no_env),
            Backends::GL
        );
        // Outside Windows, Auto maps to the platform default set.
        assert_eq!(
            resolve_backends(GraphicsBackend::Auto, false, no_env),
            default_backends()
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::Vulkan, false, no_env),
            Backends::VULKAN
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::OpenGL, false, no_env),
            Backends::GL
        );
    }

    #[test]
    fn resolve_backends_prefers_the_wgpu_env_var() {
        assert_eq!(
            resolve_backends(
                GraphicsBackend::Auto,
                true,
                Some(Backends::VULKAN | Backends::GL)
            ),
            Backends::VULKAN | Backends::GL
        );
    }

    #[test]
    fn resolve_power_preference_maps_each_choice_exactly() {
        let no_env = None;
        assert_eq!(
            resolve_power_preference(GpuPreference::System, no_env),
            PowerPreference::None
        );
        assert_eq!(
            resolve_power_preference(GpuPreference::PowerSaving, no_env),
            PowerPreference::LowPower
        );
        assert_eq!(
            resolve_power_preference(GpuPreference::HighPerformance, no_env),
            PowerPreference::HighPerformance
        );
    }

    #[test]
    fn resolve_power_preference_prefers_the_wgpu_env_var() {
        assert_eq!(
            resolve_power_preference(
                GpuPreference::System,
                Some(PowerPreference::HighPerformance)
            ),
            PowerPreference::HighPerformance
        );
    }

    #[test]
    fn pick_software_adapter_prefers_compatible_dx12_cpu() {
        let adapters = [
            (DeviceType::DiscreteGpu, Backend::Dx12, true),
            (DeviceType::Cpu, Backend::Gl, true),
            (DeviceType::Cpu, Backend::Dx12, false),
            (DeviceType::Cpu, Backend::Dx12, true),
        ];
        assert_eq!(pick_software_adapter_index(&adapters), Some(3));
        let hardware_only = [
            (DeviceType::IntegratedGpu, Backend::Dx12, true),
            (DeviceType::DiscreteGpu, Backend::Vulkan, true),
        ];
        assert_eq!(pick_software_adapter_index(&hardware_only), None);
    }

    #[test]
    fn software_selector_is_windows_only() {
        assert!(resolve_software_adapter_selector(false, true).is_none());
        assert!(resolve_software_adapter_selector(true, true).is_some());
        assert!(resolve_software_adapter_selector(true, false).is_none());
    }

    #[test]
    fn failed_override_name_covers_backend_and_software_fallback() {
        assert_eq!(
            failed_override_name(GraphicsBackend::Auto, false, true, false),
            None
        );
        assert_eq!(
            failed_override_name(GraphicsBackend::Auto, true, true, false).as_deref(),
            Some("Software")
        );
        // Software fallback is Windows-only, so it is ignored outside Windows.
        assert_eq!(
            failed_override_name(GraphicsBackend::Auto, true, false, false),
            None
        );
        assert_eq!(
            failed_override_name(GraphicsBackend::Vulkan, false, true, false).as_deref(),
            Some("Vulkan")
        );
        assert_eq!(
            failed_override_name(GraphicsBackend::OpenGL, true, true, false).as_deref(),
            Some("OpenGL + Software")
        );
        // WGPU_BACKEND overrides settings and is never blamed on the saved choice.
        assert_eq!(
            failed_override_name(GraphicsBackend::Vulkan, true, true, true),
            None
        );
    }

    #[test]
    fn default_backends_is_primary_plus_gl() {
        assert_eq!(default_backends(), Backends::PRIMARY | Backends::GL);
    }

    #[test]
    fn display_names_are_stable() {
        assert_eq!(GraphicsBackend::Auto.display_name(), "Automatic");
        assert_eq!(GraphicsBackend::Vulkan.display_name(), "Vulkan");
        assert_eq!(GraphicsBackend::OpenGL.display_name(), "OpenGL");
    }

    #[test]
    fn backend_label_names_adapters() {
        assert_eq!(backend_label(Backend::Dx12), Some("DirectX 12"));
        assert_eq!(backend_label(Backend::Vulkan), Some("Vulkan"));
        assert_eq!(backend_label(Backend::Gl), Some("OpenGL"));
        assert_eq!(backend_label(Backend::Metal), Some("Metal"));
        assert_eq!(backend_label(Backend::Noop), None);
    }

    #[test]
    fn startup_notice_roundtrip() {
        let dir = crate::test_support::TempDir::new("graphics");
        assert_eq!(take_startup_notice(dir.path()), None);
        write_startup_notice_name(dir.path(), GraphicsBackend::Vulkan.display_name());
        assert_eq!(take_startup_notice(dir.path()).as_deref(), Some("Vulkan"));
        // Reading consumed the notice: the next start stays silent.
        assert_eq!(take_startup_notice(dir.path()), None);
        // An empty notice file is treated as no notice.
        std::fs::write(dir.path().join(NOTICE_FILE), "").unwrap();
        assert_eq!(take_startup_notice(dir.path()), None);
    }
}
