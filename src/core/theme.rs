//! KDE Plasma palette roles read from the current session.

use super::settings::ThemeColors;
use std::collections::BTreeMap;
use std::io::Read;
use std::path::PathBuf;

const MAX_BYTES: u64 = 1024 * 1024;
type Rgb = [u8; 3];

pub fn plasma_config() -> Option<PathBuf> {
    if !cfg!(target_os = "linux") || cfg!(test) {
        return None;
    }
    let config = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| dirs::home_dir().map(|home| home.join(".config")))?;
    Some(config.join("kdeglobals"))
}

pub fn read_plasma() -> Option<(bool, ThemeColors)> {
    let path = plasma_config()?;
    if !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .ok()?
        .take(MAX_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if text.len() as u64 > MAX_BYTES {
        return None;
    }
    plasma(text.strip_prefix('\u{feff}').unwrap_or(&text))
}

fn rgb(value: &str) -> Option<Rgb> {
    let mut parts = value.split(',').map(|part| part.trim().parse::<u8>());
    let color = [
        parts.next()?.ok()?,
        parts.next()?.ok()?,
        parts.next()?.ok()?,
    ];
    if let Some(alpha) = parts.next() {
        alpha.ok()?;
    }
    parts.next().is_none().then_some(color)
}

fn mix(a: Rgb, b: Rgb, amount: f32) -> Rgb {
    std::array::from_fn(|i| {
        (f32::from(a[i]) * (1.0 - amount) + f32::from(b[i]) * amount).round() as u8
    })
}

fn luminance(rgb: Rgb) -> f32 {
    let [r, g, b] = rgb.map(|channel| {
        let c = f32::from(channel) / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    r * 0.2126 + g * 0.7152 + b * 0.0722
}

fn contrast_ratio(foreground: Rgb, background: Rgb) -> f32 {
    let a = luminance(foreground);
    let b = luminance(background);
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

fn has_contrast(foreground: Rgb, background: Rgb) -> bool {
    contrast_ratio(foreground, background) >= 4.5
}

fn surface_text(foreground: Option<Rgb>, background: Option<Rgb>, fallback: Rgb) -> Option<Rgb> {
    let background = background?;
    let foreground = foreground.unwrap_or(fallback);
    if has_contrast(foreground, background) {
        Some(foreground)
    } else if has_contrast(fallback, background) {
        Some(fallback)
    } else if contrast_ratio([0; 3], background) >= contrast_ratio([255; 3], background) {
        Some([0; 3])
    } else {
        Some([255; 3])
    }
}

fn plasma(text: &str) -> Option<(bool, ThemeColors)> {
    let mut group = "";
    let mut entries = BTreeMap::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('[') {
            group = line;
            continue;
        }
        if let Some((key, value)) = line.split_once('=') {
            entries.insert((group, key.trim()), value.trim());
        }
    }
    let value = |group, key| entries.get(&(group, key)).copied();
    let get = |group, key| value(group, key).and_then(rgb);
    let window = get("[Colors:Window]", "BackgroundNormal")?;
    let text = get("[Colors:Window]", "ForegroundNormal")?;
    let view = |key| get("[Colors:View]", key);
    let button = |key| get("[Colors:Button]", key);
    let focus = view("DecorationFocus").or(button("DecorationFocus"));
    let hover = button("DecorationHover")
        .or(view("DecorationHover"))
        .or(focus);
    let view_background = view("BackgroundNormal");
    let control = button("BackgroundNormal");
    let control_text = surface_text(button("ForegroundNormal"), control, text);
    // A hover tint should preserve the contrast of the normal label on the button.
    let control_state = |amount| {
        control.zip(hover).map(|(background, hover)| {
            let tinted = mix(background, hover, amount);
            if control_text.is_some_and(|text| has_contrast(text, tinted)) {
                tinted
            } else {
                background
            }
        })
    };
    let selection = get("[Colors:Selection]", "BackgroundNormal");
    let contrast = value("[KDE]", "frameContrast")
        .and_then(|s| s.parse::<f32>().ok())
        .filter(|v| v.is_finite())
        .map_or(0.2, |v| v.clamp(0.0, 1.0));
    let panel = get("[Colors:Header]", "BackgroundNormal")
        .filter(|&header| has_contrast(text, header))
        .unwrap_or(window);
    Some((
        luminance(window) < 0.25,
        ThemeColors {
            panel: Some(panel),
            window: Some(window),
            text: Some(text),
            selection,
            border: Some(mix(window, text, contrast)),
            view_background,
            view_background_alt: view("BackgroundAlternate"),
            view_text: surface_text(view("ForegroundNormal"), view_background, text),
            control,
            control_hover: control_state(0.15),
            control_pressed: control_state(0.30),
            control_text,
            focus_outline: focus,
            hover_outline: hover,
            text_selected: get("[Colors:Selection]", "ForegroundNormal")
                .filter(|&fg| selection.is_some_and(|bg| has_contrast(fg, bg))),
            text_dim: get("[Colors:Window]", "ForegroundInactive"),
            link: get("[Colors:Window]", "ForegroundLink").or(view("ForegroundLink")),
            warning: get("[Colors:Window]", "ForegroundNeutral")
                .or(view("ForegroundNeutral"))
                .filter(|&fg| has_contrast(fg, window) && has_contrast(fg, panel)),
            danger: get("[Colors:Window]", "ForegroundNegative")
                .or(view("ForegroundNegative"))
                .filter(|&fg| has_contrast(fg, window) && has_contrast(fg, panel)),
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bundled_kde_roles_are_readable_on_their_surfaces() {
        use super::super::settings::theme_preset;
        for name in ["Breeze", "Breeze Classic", "Oxygen", "Oxygen Cold", "Zion"] {
            let preset = theme_preset(name).unwrap();
            for (is_dark, p) in [(false, preset.light), (true, preset.dark)] {
                let panel = p.panel.unwrap();
                let window = p.window.unwrap();
                let view = p.view_background.unwrap();
                let pressed = p.control_pressed.unwrap();
                for (role, color, backgrounds, minimum) in [
                    (
                        "secondary text",
                        p.text_dim,
                        &[panel, window, p.view_background_alt.unwrap()][..],
                        4.5,
                    ),
                    ("warning", p.warning, &[panel, window][..], 4.5),
                    ("error", p.danger, &[panel, window][..], 4.5),
                    (
                        "focus",
                        p.focus_outline,
                        &[panel, window, view, pressed][..],
                        3.0,
                    ),
                    (
                        "hover",
                        p.hover_outline,
                        &[p.control_hover.unwrap()][..],
                        3.0,
                    ),
                    (
                        "pressed button text",
                        p.control_text.or(p.text),
                        &[pressed][..],
                        4.5,
                    ),
                ] {
                    for &background in backgrounds {
                        let ratio = contrast_ratio(color.unwrap(), background);
                        assert!(
                            ratio >= minimum,
                            "{name} dark={is_dark}, {role}: {ratio:.2}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn plasma_maps_surface_and_control_roles() {
        let (dark, colors) = plasma(
            "[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=252,252,252\n\
             ForegroundInactive=161,169,177\n[Colors:Header]\nBackgroundNormal=41,44,48\n\
             [Colors:Header][Inactive]\nBackgroundNormal=1,2,3\n\
             [Colors:View]\nBackgroundNormal=20,22,24\nBackgroundAlternate=29,31,34\n\
             DecorationFocus=61,174,233\n[Colors:Button]\nBackgroundNormal=41,44,48\n\
             DecorationHover=90,120,180\n[Colors:Selection]\nBackgroundNormal=20,40,80\n\
             ForegroundNormal=252,252,252\n[KDE]\nframeContrast=0.2",
        )
        .unwrap();
        assert!(dark);
        assert_eq!(colors.panel, Some([41, 44, 48]));
        assert_eq!(colors.window, Some([32, 35, 38]));
        assert_eq!(colors.view_background, Some([20, 22, 24]));
        assert_eq!(colors.view_background_alt, Some([29, 31, 34]));
        assert_eq!(colors.control, Some([41, 44, 48]));
        assert_eq!(colors.control_hover, Some([48, 55, 68]));
        assert_eq!(colors.control_pressed, Some([56, 67, 88]));
        assert_eq!(colors.focus_outline, Some([61, 174, 233]));
        assert_eq!(colors.hover_outline, Some([90, 120, 180]));
        assert_eq!(colors.text_selected, Some([252, 252, 252]));
        assert_eq!(colors.border, Some([76, 78, 81]));
    }

    #[test]
    fn plasma_uses_surface_foregrounds_even_when_window_has_opposite_polarity() {
        let (_, colors) = plasma(concat!(
            "[Colors:Window]\nBackgroundNormal=32,35,38\nForegroundNormal=252,252,252\n",
            "[Colors:View]\nBackgroundNormal=255,255,255\nForegroundNormal=27,30,33\n",
            "[Colors:Button]\nBackgroundNormal=230,230,230\nForegroundNormal=55,58,62\n",
            "DecorationHover=0,0,0"
        ))
        .unwrap();
        assert_eq!(colors.text, Some([252, 252, 252]));
        assert_eq!(colors.view_text, Some([27, 30, 33]));
        assert_eq!(colors.control_text, Some([55, 58, 62]));
        assert_eq!(colors.control_hover, Some([196; 3]));
        assert_eq!(colors.control_pressed, colors.control);
        assert_eq!(surface_text(None, Some([250; 3]), [255; 3]), Some([0; 3]));
    }

    #[test]
    fn plasma_rejects_missing_and_invalid_window_colors_and_falls_back_for_optional_roles() {
        assert!(plasma("[General]\nColorScheme=BreezeDark").is_none());
        assert!(
            plasma("[Colors:Window]\nBackgroundNormal=256,255,255\nForegroundNormal=0,0,0")
                .is_none()
        );
        let (dark, colors) = plasma(
            "[Colors:Window]\nBackgroundNormal=255,255,255\nForegroundNormal=0,0,0\n\
             [Colors:Header]\nBackgroundNormal=0,0,0\n\
             [Colors:Selection]\nBackgroundNormal=255,255,255\nForegroundNormal=255,255,255\n\
             [KDE]\nframeContrast=NaN",
        )
        .unwrap();
        assert!(!dark);
        assert_eq!(colors.panel, colors.window);
        assert_eq!(colors.border, Some([204, 204, 204]));
        assert_eq!(colors.text_selected, None);
        assert_eq!(colors.control, None);
    }
}
