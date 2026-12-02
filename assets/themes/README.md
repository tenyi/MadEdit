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
Colors are three-byte sRGB arrays. MadEdit maps OxideMerge's `chrome`,
`surface`, `text`, `accent_soft`, and `border` to panel, window, text, selection,
and border colors.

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
