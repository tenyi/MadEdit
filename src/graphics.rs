//! Graphics backend selection and the startup-failure notice shown after a fallback.

use crate::core::settings::{GpuPreference, GraphicsBackend};
use eframe::egui_wgpu::wgpu::{Backend, Backends, PowerPreference};

/// The backend set wgpu uses when no choice is made: the platform's primary backends plus
/// OpenGL. This is what MadEdit used before the setting existed, and it doubles as the
/// mapping of the DirectX choice outside Windows (DirectX 12 itself is Windows-only; the
/// Windows fallback target after a failed non-default start is DX12).
pub fn default_backends() -> Backends {
    Backends::PRIMARY | Backends::GL
}

/// Pure backend mapping: `env` (wgpu's `WGPU_BACKEND` set) wins so it stays available as an
/// escape hatch; DirectX is Windows-only, elsewhere it maps to the platform default.
fn resolve_backends(backend: GraphicsBackend, windows: bool, env: Option<Backends>) -> Backends {
    env.unwrap_or(match backend {
        GraphicsBackend::DirectX if windows => Backends::DX12,
        GraphicsBackend::DirectX => default_backends(),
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

impl GraphicsBackend {
    /// ASCII display name used in startup fallback notices.
    pub fn display_name(self) -> &'static str {
        match self {
            Self::DirectX => "DirectX 12",
            Self::Vulkan => "Vulkan",
            Self::OpenGL => "OpenGL",
        }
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

/// Called when a start with a non-default backend failed: remember the backend so the next
/// start can tell the user. Best-effort; errors are ignored.
pub fn write_startup_notice(dir: &std::path::Path, backend: GraphicsBackend) {
    let _ = std::fs::write(dir.join(NOTICE_FILE), backend.display_name());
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
            resolve_backends(GraphicsBackend::DirectX, true, no_env),
            Backends::DX12
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::Vulkan, true, no_env),
            Backends::VULKAN
        );
        assert_eq!(
            resolve_backends(GraphicsBackend::OpenGL, true, no_env),
            Backends::GL
        );
        // Outside Windows the DirectX choice means the platform default set.
        assert_eq!(
            resolve_backends(GraphicsBackend::DirectX, false, no_env),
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
                GraphicsBackend::DirectX,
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
    fn default_backends_is_primary_plus_gl() {
        assert_eq!(default_backends(), Backends::PRIMARY | Backends::GL);
    }

    #[test]
    fn display_names_are_stable() {
        assert_eq!(GraphicsBackend::DirectX.display_name(), "DirectX 12");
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
        write_startup_notice(dir.path(), GraphicsBackend::Vulkan);
        assert_eq!(take_startup_notice(dir.path()).as_deref(), Some("Vulkan"));
        // Reading consumed the notice: the next start stays silent.
        assert_eq!(take_startup_notice(dir.path()), None);
        // An empty notice file is treated as no notice.
        std::fs::write(dir.path().join(NOTICE_FILE), "").unwrap();
        assert_eq!(take_startup_notice(dir.path()), None);
    }
}
