# MadEdit theme presets

MadEdit bundles all 26 palettes from the [OxideMerge theme collection](https://github.com/kuopinghsu/OxideMerge/tree/main/assets/themes).
Open **View → Theme → Edit Theme Colors…** and choose a preset to load its light
and dark interface and syntax palettes into the Options draft. Changes
preview immediately in the main window, while the sample can show either
appearance. **Restore Default
Colors** selects MadEdit Default and clears both appearances' interface color
overrides. Choose Apply or OK to save, or Cancel to discard unapplied changes.

Each JSON file has a display `name`, a `light` palette, and a `dark` palette.
The files reference the [JSON Schema](../../docs/theme.schema.json), which
validates the required fields, token names, and RGB channel ranges.
Colors are three-byte sRGB arrays. The core interface keys are
`panel_background`, `window_background`, `text`, `selection_background`,
and `border`. Saved settings can still use the earlier names `panel`,
`window`, and `selection`.

## KDE Plasma color scheme

On Linux with a `kdeglobals` file, enable **Use the KDE Plasma color scheme**
in the Theme Editor. MadEdit checks `$XDG_CONFIG_HOME/kdeglobals` or
`~/.config/kdeglobals` every two seconds while the option is on. The window
background determines the light or dark appearance. A missing or unreadable
palette falls back to MadEdit's normal appearance. Turning the option off
restores the saved interface appearance and palette. The selected preset
supplies the syntax colors for the active appearance.

| MadEdit key | KDE group and role |
| --- | --- |
| `panel_background` | `Header.BackgroundNormal` when window text is readable on it, otherwise `Window.BackgroundNormal` |
| `window_background`, `text`, `text_dim` | `Window.BackgroundNormal`, `ForegroundNormal`, `ForegroundInactive` |
| `view_background`, `view_background_alt` | `View.BackgroundNormal`, `BackgroundAlternate` |
| `view_text` | `View.ForegroundNormal` for text fields and hex views |
| `control`, `control_text` | `Button.BackgroundNormal`, `ForegroundNormal` |
| `control_hover`, `control_pressed` | Button background blended with the hover color |
| `focus_outline` | `View.DecorationFocus`, with `Button.DecorationFocus` as a fallback |
| `hover_outline` | `Button.DecorationHover`, with `View.DecorationHover` or the focus color as a fallback |
| `selection_background`, `text_selected` | `Selection.BackgroundNormal`, `ForegroundNormal` when readable on the selection. `text_selected` applies to interface controls. Document selections retain syntax or hex text colors. |
| `link`, `warning`, `danger` | `Window.ForegroundLink`, `ForegroundNeutral`, `ForegroundNegative`, with `View` roles as fallbacks. Warning and error colors must be readable on the window and panel. |
| `border` | Window background blended toward its text by `[KDE] frameContrast` |

## Syntax palettes

Every theme has a `syntax` object with `light` and `dark` appearances. Each
contains an editor `foreground`, `background`, and `tokens` map. MadEdit
translates the token roles to TextMate scopes. Catppuccin Mocha, Dracula,
GitHub, Gruvbox, Nord, One, Solarized, and Tokyo Night retain their original
syntax palettes. The other 18 use MadEdit palettes derived from the respective
OxideMerge editor or window background, text, and accent colors. Each new token
color has at least 4.5:1 contrast against its editor background. The selected
preset follows the active interface appearance, including when it follows the
system. The light and dark controls in the Theme Editor choose the interface
colors to edit and preview.

In `settings.json`, `theme_preset` selects the paired preset and
`theme_colors_light` / `theme_colors_dark` store interface color overrides.
MadEdit Default uses `InspiredGitHub` in Light and `base16-ocean.dark` in Dark.
To replace a syntax palette, place a matching `.tmTheme` file beside the
settings under `themes/`. For example, `Ocean (Light).tmTheme` replaces the
light syntax palette of Ocean.

## Attribution and licenses

Release packages include this README and the theme licenses in `theme-notices/`.

- Paper, Slate, Ocean, Lavender, Blue & Orange, and Teal & Rose come from
  OxideMerge, copyright Kuoping Hsu, under the [MIT license](LICENSE). The last
  two are interface adaptations of OxideMerge's color-vision palettes.
- Dracula, GitHub, Gruvbox, and One use the published palettes of those
  projects. Catppuccin Mocha, Nord, Solarized, and Tokyo Night also use source
  syntax colors. See [popular theme notices](LICENSE-popular-themes.txt).
- The Catppuccin, Eldritch, Nord, Solarized, Tokyo Night, and YInkie interface
  palettes were adapted by OxideMerge from
  [SourceGit themes](https://github.com/sourcegit-org/sourcegit-theme).
  See the [SourceGit MIT notice](LICENSE-sourcegit-theme.txt).
- Breeze and Breeze Classic were adapted from [KDE Breeze](https://github.com/KDE/breeze/tree/master/colors),
  by Andrew Lake, Marco Martin, Nate Graham, Noah Davis, Neal Gompa, David
  Redondo, and Thomas Duckworth, under [LGPL-2.0-or-later](LICENSE-LGPL-2.0-or-later.txt).
- Oxygen, Oxygen Cold, and Zion were adapted from
  [KDE Oxygen](https://github.com/KDE/oxygen/tree/master/color-schemes), by the KDE
  Community. OxideMerge attributes these schemes to the GPL-licensed Oxygen
  project. See [GPL-2.0-or-later](LICENSE-GPL-2.0-or-later.txt).
