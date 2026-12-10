//! 語法突顯：syntect 增量解析與逐行快取

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use syntect::highlighting::{
    FontStyle, HighlightIterator, HighlightState, Highlighter, Theme, ThemeSet,
};
use syntect::parsing::{
    ParseState, ScopeStack, ScopeStackOp, SyntaxDefinition, SyntaxReference, SyntaxSet,
};

/// 純文字（不突顯）
pub const PLAIN_TEXT: &str = "Plain Text";

/// 每隔多少行保存一次解析狀態檢查點
const CHECKPOINT_INTERVAL: usize = 32;

/// 行位元組數達此值就在該行後保存檢查點（長行不再等 32 行才存，起算點貼著長行）
const CHECKPOINT_MIN_BYTES: usize = 4096;

/// 檢查點數量上限，超過時只保留整段界線的檢查點
const CHECKPOINT_CAP: usize = 8192;

/// 需要往前補解析的行數超過此值時，改從目標行附近重新起算（避免大檔跳轉時長時間卡住）
const MAX_CATCH_UP_LINES: usize = 20_000;

/// 超長行在要求完整結果（列印）時只解析開頭這麼多位元組，其餘以前景色顯示
const MAX_PARSE_LINE_BYTES: usize = 16 * 1024;

/// 互動突顯時，行位元組數超過此值就只解析「可見視窗」
///
/// syntect 的 `parse_line` 無法從行內中斷處接續，因此整行解析的成本是
/// 行長 × 語法規則數（實測約 3 µs/位元組）。行越長每按一鍵就越慢，唯一的
/// 出路是不要解析整行：畫面看得到的字元數是常數，成本也就變成常數。
const WINDOW_LINE_BYTES: usize = 2 * 1024;

/// 視窗大小（位元組）：涵蓋可見範圍再加上前後留白
const WINDOW_BYTES: usize = 1024;

/// 視窗起點的對齊格（位元組）：水平捲動在同一格內不重新解析
const WINDOW_ALIGN: usize = 256;

/// 視窗前緣留白：可見範圍之前先解析這麼多位元組
const WINDOW_BACKOFF: usize = 256;

/// 在視窗前緣尋找語句邊界（`;` `{` `}`）的最大回溯距離
const WINDOW_SNAP: usize = 64;

/// 單幀解析預算：超過就分時中斷，剩下的行先以前景色顯示、下幀續跑
const PARSE_BUDGET: Duration = Duration::from_millis(8);

/// 單一語法突顯區段
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HighlightSpan {
    /// 本區段之前的字元數（超長行只解析可見視窗時 > 0，其餘為 0）；
    /// 這些字元不屬於任何區段，以前景色繪製
    pub skip_chars: usize,
    pub text: String,
    pub color_rgb: (u8, u8, u8),
    pub bold: bool,
    pub italic: bool,
}

impl HighlightSpan {
    pub fn plain(text: String, color_rgb: (u8, u8, u8)) -> Self {
        Self {
            skip_chars: 0,
            text,
            color_rgb,
            bold: false,
            italic: false,
        }
    }
}

static SYNTAX_SET: OnceLock<SyntaxSet> = OnceLock::new();
static THEME_CATALOG: OnceLock<ThemeCatalog> = OnceLock::new();

fn syntax_set() -> &'static SyntaxSet {
    SYNTAX_SET.get_or_init(|| {
        load_syntaxes(
            super::settings::Settings::path()
                .as_deref()
                .and_then(Path::parent),
        )
    })
}

fn theme_catalog() -> &'static ThemeCatalog {
    THEME_CATALOG.get_or_init(|| {
        ThemeCatalog::new(load_themes(
            super::settings::Settings::path()
                .as_deref()
                .and_then(Path::parent),
        ))
    })
}

/// Stable traversal makes duplicate-name overrides reproducible. Do not follow
/// symlinks: a settings-directory link must not cause a recursive cycle.
fn resource_files(root: &Path, extension: &str) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut folders = vec![root.to_path_buf()];
    while let Some(folder) = folders.pop() {
        let entries = match std::fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) => {
                if e.kind() != std::io::ErrorKind::NotFound {
                    eprintln!("MadEdit: cannot read {}: {e}", folder.display());
                }
                continue;
            }
        };
        for entry in entries {
            match entry.and_then(|e| Ok((e.path(), e.file_type()?))) {
                Ok((path, kind)) if kind.is_dir() => folders.push(path),
                Ok((path, kind))
                    if kind.is_file()
                        && path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case(extension)) =>
                {
                    files.push(path)
                }
                Ok(_) => {}
                Err(e) => eprintln!(
                    "MadEdit: cannot read resource entry in {}: {e}",
                    folder.display()
                ),
            }
        }
    }
    files.sort();
    files
}

/// 內建的 PowerShell 語法（syntect 預設集沒有）。使用者可在 `syntaxes/` 放同名定義覆寫；
/// 授權與來源見 `assets/syntaxes/PowerShell.LICENSE.txt`。
const POWERSHELL_SYNTAX: &str = include_str!("../../assets/syntaxes/PowerShell.sublime-syntax");

/// 內建的 Squirrel（`.nut`）語法。上游只有 TextMate plist 格式，沒有 `.sublime-syntax`；
/// MadEdit 隨附的是自行撰寫的等效 YAML 定義，內容對應上游規則，來源見
/// `assets/syntaxes/Squirrel.README.txt`。
const SQUIRREL_SYNTAX: &str = include_str!("../../assets/syntaxes/Squirrel.sublime-syntax");

/// 內建的 INI 語法（Apache-2.0，jwortmann/ini-syntax）；授權全文見 `assets/syntaxes/INI.LICENSE.txt`。
const INI_SYNTAX: &str = include_str!("../../assets/syntaxes/INI.sublime-syntax");

/// 內建的 Git Ignore（`.gitignore`／`.ignore`／`.dockerignore`）語法。syntect 預設集沒有；
/// MadEdit 隨附的是自行撰寫的等效 YAML 定義，內容對應 gitignore 模式語意，見
/// `assets/syntaxes/GitIgnore.sublime-syntax` 檔頭說明。
const GITIGNORE_SYNTAX: &str = include_str!("../../assets/syntaxes/GitIgnore.sublime-syntax");

fn load_syntaxes(config_dir: Option<&Path>) -> SyntaxSet {
    let defaults = SyntaxSet::load_defaults_newlines();
    let mut builder = defaults.into_builder();
    for (name, text) in [
        ("PowerShell", POWERSHELL_SYNTAX),
        ("Squirrel", SQUIRREL_SYNTAX),
        ("INI", INI_SYNTAX),
        ("Git Ignore", GITIGNORE_SYNTAX),
    ] {
        match SyntaxDefinition::load_from_str(text, true, Some(name)) {
            Ok(definition) => builder.add(definition),
            Err(e) => eprintln!("MadEdit: cannot load bundled {name} syntax: {e}"),
        }
    }
    let Some(dir) = config_dir else {
        return builder.build();
    };
    let files = resource_files(&dir.join("syntaxes"), "sublime-syntax");
    if files.is_empty() {
        return builder.build();
    }
    for path in files {
        let loaded = std::fs::read_to_string(&path)
            .map_err(|e| e.to_string())
            .and_then(|text| {
                SyntaxDefinition::load_from_str(
                    &text,
                    true,
                    path.file_stem().and_then(|s| s.to_str()),
                )
                .map_err(|e| e.to_string())
            });
        match loaded {
            Ok(definition) => builder.add(definition),
            Err(e) => eprintln!("MadEdit: cannot load syntax {}: {e}", path.display()),
        }
    }
    builder.build()
}

fn load_themes(config_dir: Option<&Path>) -> ThemeSet {
    let mut themes = ThemeSet::load_defaults();
    if let Some(dir) = config_dir {
        for path in resource_files(&dir.join("themes"), "tmTheme") {
            match ThemeSet::get_theme(&path) {
                Ok(theme) => {
                    if let Some(name) = path.file_stem().and_then(|s| s.to_str()) {
                        themes.themes.insert(name.to_owned(), theme);
                    }
                }
                Err(e) => eprintln!("MadEdit: cannot load theme {}: {e}", path.display()),
            }
        }
    }
    for theme in themes.themes.values_mut() {
        patch_ini_colors(theme);
        patch_squirrel_colors(theme);
    }
    // Presets already map INI and Squirrel scopes to their own palette, so they skip the
    // fixed-color patches above. A user file with a preset's name still replaces it.
    for preset in super::settings::theme_presets() {
        for (dark, colors) in [(false, &preset.syntax.light), (true, &preset.syntax.dark)] {
            themes
                .themes
                .entry(preset.syntax_name(dark))
                .or_insert_with(|| preset_syntax_theme(colors));
        }
    }
    themes
}

/// Translate OxideMerge's token roles into TextMate selectors used by syntect.
fn preset_syntax_theme(colors: &super::settings::PresetSyntax) -> Theme {
    use syntect::highlighting::{Color, StyleModifier, ThemeItem};
    let rgb = |[r, g, b]: [u8; 3]| Color { r, g, b, a: 255 };
    let mut theme = Theme::default();
    theme.settings.foreground = Some(rgb(colors.foreground));
    theme.settings.background = Some(rgb(colors.background));
    for (role, selectors) in [
        ("attribute", "entity.other.attribute-name, meta.attribute"),
        ("boolean", "constant.language.boolean"),
        ("comment", "comment, punctuation.definition.comment"),
        ("constant", "constant, variable.other.constant"),
        ("emphasis", "markup.italic"),
        ("emphasis.strong", "markup.bold"),
        (
            "function",
            "entity.name.function, support.function, variable.function",
        ),
        ("keyword", "keyword, storage"),
        ("link_uri", "markup.underline.link"),
        ("number", "constant.numeric"),
        ("operator", "keyword.operator"),
        (
            "property",
            "variable.other.member, support.type.property-name, meta.mapping.key.ini",
        ),
        ("punctuation", "punctuation"),
        ("string", "string"),
        ("string.escape", "constant.character.escape"),
        ("string.regex", "string.regexp"),
        ("string.special", "constant.character, string.special"),
        ("tag", "entity.name.tag"),
        ("title", "markup.heading, entity.name.section"),
        (
            "type",
            "entity.name.type, entity.name.class, support.type, support.class",
        ),
        ("variable", "variable"),
    ] {
        if let Some(&color) = colors.tokens.get(role) {
            theme.scopes.push(ThemeItem {
                scope: selectors.parse().expect("valid bundled syntax selector"),
                style: StyleModifier {
                    foreground: Some(rgb(color)),
                    ..Default::default()
                },
            });
        }
    }
    for (selectors, font_style) in [
        ("markup.heading, markup.bold", FontStyle::BOLD),
        ("markup.italic", FontStyle::ITALIC),
        (
            "markup.bold markup.italic, markup.italic markup.bold, markup.heading markup.italic",
            FontStyle::BOLD | FontStyle::ITALIC,
        ),
    ] {
        theme.scopes.push(ThemeItem {
            scope: selectors.parse().expect("valid bundled syntax selector"),
            style: StyleModifier {
                font_style: Some(font_style),
                ..Default::default()
            },
        });
    }
    theme
}

/// Squirrel 擴充關鍵字（ADO / Win32 / MFC）在內建主題缺少對應 scope 時補上顏色，
/// 淺色與深色各一組：型別、函式、常數與全域變數分開。
fn patch_squirrel_colors(theme: &mut Theme) {
    use syntect::highlighting::{Color, FontStyle, StyleModifier, ThemeItem};
    let dark = theme
        .settings
        .background
        .map(|c| (c.r as u16 + c.g as u16 + c.b as u16) < 384)
        .unwrap_or(true);
    let (class, function, constant, global) = if dark {
        (
            Color {
                r: 0xb4,
                g: 0x8e,
                b: 0xad,
                a: 255,
            }, // 型別：紫
            Color {
                r: 0xeb,
                g: 0xcb,
                b: 0x8b,
                a: 255,
            }, // 函式：黃
            Color {
                r: 0xd0,
                g: 0x87,
                b: 0x70,
                a: 255,
            }, // 常數：橙
            Color {
                r: 0x96,
                g: 0xb5,
                b: 0xb4,
                a: 255,
            }, // 全域變數：青
        )
    } else {
        (
            Color {
                r: 0x7b,
                g: 0x2f,
                b: 0xbe,
                a: 255,
            }, // 型別：紫
            Color {
                r: 0x79,
                g: 0x5e,
                b: 0x26,
                a: 255,
            }, // 函式：棕黃
            Color {
                r: 0x09,
                g: 0x86,
                b: 0x58,
                a: 255,
            }, // 常數：綠
            Color {
                r: 0x00,
                g: 0x10,
                b: 0x80,
                a: 255,
            }, // 全域變數：藍
        )
    };
    let mut rule = |scope: &str, color: Color, style: FontStyle| {
        if let Ok(selectors) = scope.parse() {
            theme.scopes.push(ThemeItem {
                scope: selectors,
                style: StyleModifier {
                    foreground: Some(color),
                    background: None,
                    font_style: Some(style),
                },
            });
        }
    };
    rule("source.nut support.class.squirrel", class, FontStyle::BOLD);
    rule(
        "source.nut support.function.squirrel",
        function,
        FontStyle::empty(),
    );
    rule(
        "source.nut constant.other.squirrel",
        constant,
        FontStyle::empty(),
    );
    rule(
        "source.nut variable.language.squirrel",
        global,
        FontStyle::empty(),
    );
}

/// INI 檔案的區段、鍵、等號與值套用不同顏色（接近 VSCode 的觀感），淺色與深色各一組。
/// 內建主題原本只把整個檔案當普通文字，鍵與值幾乎同色。
fn patch_ini_colors(theme: &mut Theme) {
    use syntect::highlighting::{Color, FontStyle, StyleModifier, ThemeItem};
    let dark = theme
        .settings
        .background
        .map(|c| (c.r as u16 + c.g as u16 + c.b as u16) < 384)
        .unwrap_or(true);
    let (section, brackets, key, separator, value, comment) = if dark {
        (
            Color {
                r: 0x6f,
                g: 0xb6,
                b: 0xfb,
                a: 255,
            }, // 節區名：亮藍
            Color {
                r: 0x8a,
                g: 0x9a,
                b: 0xaf,
                a: 255,
            }, // 方括號：灰藍
            Color {
                r: 0x8a,
                g: 0xc7,
                b: 0xd8,
                a: 255,
            }, // 鍵：淺藍綠
            Color {
                r: 0x9d,
                g: 0x9d,
                b: 0x9d,
                a: 255,
            }, // 等號：灰
            Color {
                r: 0xd8,
                g: 0xde,
                b: 0xe6,
                a: 255,
            }, // 值：接近前景的白
            Color {
                r: 0x6a,
                g: 0x99,
                b: 0x55,
                a: 255,
            }, // 註解：綠
        )
    } else {
        (
            Color {
                r: 0x05,
                g: 0x50,
                b: 0x8d,
                a: 255,
            }, // 節區名：深藍
            Color {
                r: 0x66,
                g: 0x66,
                b: 0x66,
                a: 255,
            }, // 方括號：灰
            Color {
                r: 0x0f,
                g: 0x4c,
                b: 0x81,
                a: 255,
            }, // 鍵：深藍
            Color {
                r: 0x66,
                g: 0x66,
                b: 0x66,
                a: 255,
            }, // 等號：灰
            Color {
                r: 0x1f,
                g: 0x1f,
                b: 0x1f,
                a: 255,
            }, // 值：接近前景的黑
            Color {
                r: 0x00,
                g: 0x80,
                b: 0x00,
                a: 255,
            }, // 註解：綠
        )
    };
    let mut rule = |scope: &str, color: Color, style: FontStyle| {
        if let Ok(selectors) = scope.parse() {
            theme.scopes.push(ThemeItem {
                scope: selectors,
                style: StyleModifier {
                    foreground: Some(color),
                    background: None,
                    font_style: Some(style),
                },
            });
        }
    };
    // 以「source.ini 前綴 + 完整範圍」的複合選擇器提高匹配分數，確保蓋過主題原有的泛用規則。
    rule(
        "source.ini meta.section.ini entity.name.section.ini",
        section,
        FontStyle::BOLD,
    );
    rule(
        "source.ini punctuation.definition.section.ini",
        brackets,
        FontStyle::empty(),
    );
    rule("source.ini meta.mapping.key.ini", key, FontStyle::empty());
    rule(
        "source.ini punctuation.separator.key-value.ini",
        separator,
        FontStyle::empty(),
    );
    rule(
        "source.ini meta.mapping.value.ini",
        value,
        FontStyle::empty(),
    );
    rule(
        "source.ini comment.line.semicolon.ini",
        comment,
        FontStyle::empty(),
    );
    rule(
        "source.ini comment.line.number-sign.ini",
        comment,
        FontStyle::empty(),
    );
    rule(
        "source.ini punctuation.definition.comment.ini",
        comment,
        FontStyle::empty(),
    );
}

/// 所有可選語法名稱（純文字在最前，其餘依字母排序）
pub fn syntax_names() -> Vec<String> {
    let mut names: Vec<String> = syntax_set()
        .syntaxes()
        .iter()
        .filter(|s| !s.hidden && s.name != PLAIN_TEXT)
        .map(|s| s.name.clone())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.dedup();
    names.insert(0, PLAIN_TEXT.to_string());
    names
}

fn split_theme_variant(name: &str) -> (&str, Option<bool>) {
    for (suffix, dark) in [
        (" (Light)", false),
        (" (Dark)", true),
        (" (light)", false),
        (" (dark)", true),
        (".light", false),
        (".dark", true),
    ] {
        if let Some(family) = name
            .strip_suffix(suffix)
            .filter(|family| !family.is_empty())
        {
            return (family, Some(dark));
        }
    }
    (name, None)
}

pub(super) fn theme_family(name: &str) -> &str {
    split_theme_variant(name).0
}

struct ThemeCatalog {
    themes: ThemeSet,
    families: BTreeMap<String, [Option<String>; 2]>,
}

impl ThemeCatalog {
    fn new(themes: ThemeSet) -> Self {
        let mut families: BTreeMap<String, [Option<String>; 2]> = BTreeMap::new();
        // Preferred spellings like "Solarized (Dark)" sort before older ones like
        // "Solarized (dark)". Insert in reverse so the preferred variant wins.
        for (name, theme) in themes.themes.iter().rev() {
            let (family, variant) = split_theme_variant(name);
            let dark = variant.unwrap_or_else(|| {
                theme.settings.background.is_some_and(|c| {
                    (u32::from(c.r) * 299 + u32::from(c.g) * 587 + u32::from(c.b) * 114) < 128_000
                })
            });
            let slot = &mut families.entry(family.into()).or_default()[usize::from(dark)];
            if variant.is_some() || slot.is_none() {
                *slot = Some(name.clone());
            }
        }
        Self { themes, families }
    }

    fn resolve(&self, name: &str, dark: bool) -> &Theme {
        let variant = self
            .families
            .get(theme_family(name))
            .and_then(|pair| pair[usize::from(dark)].as_deref())
            .unwrap_or_else(|| default_theme_name(dark));
        &self.themes.themes[variant]
    }
}

/// 依名稱取得主題；找不到時依深淺色回退到內建預設
fn theme_by_name(name: &str, is_dark: bool) -> &'static Theme {
    theme_catalog().resolve(name, is_dark)
}

/// 主題的編輯區配色
pub struct ThemeColors {
    pub foreground: (u8, u8, u8),
    pub background: (u8, u8, u8),
    pub selection: Option<(u8, u8, u8)>,
    pub line_highlight: Option<(u8, u8, u8)>,
}

/// 取得主題的前景、背景、選取與目前行顏色（主題未定義時依深淺色給預設值）
pub fn theme_colors(name: &str, is_dark: bool) -> ThemeColors {
    let s = &theme_by_name(name, is_dark).settings;
    let rgb = |c: Option<syntect::highlighting::Color>| c.map(|c| (c.r, c.g, c.b));
    ThemeColors {
        foreground: rgb(s.foreground).unwrap_or(if is_dark {
            (216, 222, 233)
        } else {
            (34, 34, 34)
        }),
        background: rgb(s.background).unwrap_or(if is_dark {
            (43, 48, 59)
        } else {
            (255, 255, 255)
        }),
        selection: rgb(s.selection),
        line_highlight: rgb(s.line_highlight),
    }
}

/// 深色與淺色的預設主題
pub fn default_theme_name(is_dark: bool) -> &'static str {
    if is_dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    }
}

/// `*.ztrtoml` 是 ztr 壓縮工具的配置檔（`ztr --ztrtoml <檔名>`）；F5 與語法檢測據此識別，
/// 狀態欄腳本／語法類型顯示為 `ztr`，高亮沿用 TOML（YAML）語法。
pub fn is_ztr_config_name(name: &str) -> bool {
    name.to_ascii_lowercase().ends_with(".ztrtoml")
}

/// 依名稱找語法，並處理 syntect 預設集沒有的語言（以相近語法代替）
fn find_syntax(name: &str) -> Option<&'static SyntaxReference> {
    let ps = syntax_set();
    if name == PLAIN_TEXT {
        return None;
    }
    ps.find_syntax_by_name(name).or_else(|| match name {
        "TypeScript" => ps.find_syntax_by_name("JavaScript"),
        "TOML" => ps.find_syntax_by_name("YAML"),
        "Shell" => ps.find_syntax_by_extension("sh"),
        // ztr 配置檔沿用 TOML 的語法高亮；nut 顯示沿用 Squirrel 的語法高亮
        "ztr" => ps.find_syntax_by_name("YAML"),
        "nut" => ps.find_syntax_by_name("Squirrel"),
        _ => ps.find_syntax_by_token(name),
    })
}

/// 依檔案路徑偵測語法名稱（副檔名 → 檔名 → 第一行，例如 shebang）
pub fn detect_syntax(path: &Path, first_line: &str) -> String {
    detect_syntax_in(syntax_set(), path, first_line)
}

fn detect_syntax_in(ps: &SyntaxSet, path: &Path, first_line: &str) -> String {
    // ztr 配置檔（*.ztrtoml）顯示為專屬類型 ztr（高亮沿用 YAML，見 find_syntax）；
    // Squirrel 腳本（*.nut）顯示為 nut（高亮沿用 Squirrel）。
    if path
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(is_ztr_config_name)
    {
        return "ztr".to_string();
    }
    if path
        .extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("nut"))
    {
        return "nut".to_string();
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    if let Some(syntax) = ps
        .find_syntax_by_extension(file_name)
        .or_else(|| ps.find_syntax_by_extension(&ext))
    {
        return syntax.name.clone();
    }
    // syntect 預設集缺少或命名不同的副檔名
    let mapped = match ext.as_str() {
        "ts" | "mts" | "cts" | "tsx" => Some("JavaScript"),
        "toml" => Some("YAML"),
        "zsh" | "bash" => Some("Bourne Again Shell (bash)"),
        "kt" | "kts" => Some("Java"),
        "swift" => Some("Rust"),
        // MSBuild and .NET XML project/resource formats not mapped in syntect's default XML definition
        "csproj" | "vbproj" | "fsproj" | "vcxproj" | "props" | "targets" | "slnx" | "nuspec"
        | "xaml" | "axaml" | "resx" => Some("XML"),
        _ => None,
    };
    if let Some(name) = mapped.filter(|n| ps.find_syntax_by_name(n).is_some()) {
        return name.to_string();
    }
    ps.find_syntax_by_first_line(first_line)
        .map(|s| s.name.clone())
        .or_else(|| sniff_xml(first_line))
        .unwrap_or_else(|| PLAIN_TEXT.to_string())
}

/// Content sniffing for XML: the first line (BOM and leading whitespace
/// stripped) either starts with an `<?xml` declaration or with a well-formed
/// root element open tag, e.g. `.drawio` (`<mxfile host="...">`) or extension-less
/// XML fragments. Runs after every first-line rule so more specific matches
/// (HTML, shebangs, …) keep priority.
fn sniff_xml(first_line: &str) -> Option<String> {
    let line = first_line.trim_start_matches('\u{feff}').trim_start();
    if !line.starts_with('<') {
        return None;
    }
    if line.starts_with("<?xml") {
        return Some("XML".to_string());
    }
    // `<tag-name`, where the name must be followed by whitespace, `>` or `/>`;
    // rejects text like `<List<int>` or `< 5`.
    let rest = &line[1..];
    let mut chars = rest.char_indices();
    match chars.next() {
        Some((_, c)) if c.is_alphabetic() || c == '_' => {}
        _ => return None,
    }
    let mut end = rest.len();
    for (i, c) in chars {
        if !(c.is_alphanumeric() || c == '_' || c == '-' || c == '.' || c == ':') {
            end = i;
            break;
        }
    }
    match rest[end..].chars().next() {
        Some(c) if c.is_whitespace() || c == '>' || c == '/' => {}
        _ => return None,
    }
    Some("XML".to_string())
}

/// 行註解與區塊註解符號（供「註解／取消註解」使用）
pub fn comment_tokens(
    syntax: &str,
) -> (Option<&'static str>, Option<(&'static str, &'static str)>) {
    let line = match syntax {
        "Python"
        | "Ruby"
        | "Perl"
        | "YAML"
        | "TOML"
        | "R"
        | "Makefile"
        | "Shell"
        | "PowerShell"
        | "Bourne Again Shell (bash)"
        | "Tcl"
        | "Ruby on Rails"
        | "Git Ignore"
        | "ztr" => Some("#"),
        "SQL" | "Lua" | "Haskell" | "Literate Haskell" => Some("--"),
        "Lisp" | "Clojure" => Some(";"),
        "LaTeX" | "TeX" | "Erlang" | "MATLAB" => Some("%"),
        "Batch File" => Some("REM "),
        "INI" => Some(";"),
        "HTML" | "XML" | "Markdown" | "CSS" | "Plain Text" => None,
        "Squirrel" | "nut" => Some("//"),
        _ => Some("//"),
    };
    let block = match syntax {
        "HTML" | "XML" | "Markdown" => Some(("<!--", "-->")),
        "PowerShell" => Some(("<#", "#>")),
        "Squirrel" | "nut" | "CSS" | "C" | "C++" | "C#" | "Java" | "JavaScript" | "Rust" | "Go"
        | "Objective-C" | "Scala" | "PHP" | "D" | "Groovy" => Some(("/*", "*/")),
        _ => None,
    };
    (line, block)
}

/// 某一行要求的字元範圍 `(起, 迄)`；沒有視窗資訊（列印）時要求整行
fn view_range(windows: &[(usize, usize, usize)], line: usize) -> (usize, usize) {
    if windows.is_empty() {
        return (0, usize::MAX);
    }
    match windows.binary_search_by_key(&line, |w| w.0) {
        Ok(i) => (windows[i].1, windows[i].2),
        // 未列出的行：只知道行首
        Err(_) => (0, 0),
    }
}

/// 行內兩個字元索引 → 位元組位移（單次掃描；超出範圍時為行尾）
fn char_pair_to_byte(text: &str, a: usize, b: usize) -> (usize, usize) {
    let (a, b) = (a.min(b), a.max(b));
    let (mut ba, mut bb) = (text.len(), text.len());
    for (i, (off, _)) in text.char_indices().enumerate() {
        if i == a {
            ba = off;
        }
        if i >= b {
            bb = off;
            break;
        }
    }
    (ba, bb)
}

/// 對齊到前一個字元邊界（位元組位移可能落在多位元組字元中間）
fn snap_back(text: &str, mut i: usize) -> usize {
    while i > 0 && !text.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// 對齊到後一個字元邊界
fn snap_forward(text: &str, mut i: usize) -> usize {
    while i < text.len() && !text.is_char_boundary(i) {
        i += 1;
    }
    i
}

/// 可見視窗的位元組範圍
///
/// 起點對齊 [`WINDOW_ALIGN`] 格，水平捲動時同一格內不重新解析；再往前找最近的
/// 語句邊界（`;` `{` `}`）當起點，讓語法上下文盡量回到基底狀態——syntect 無法從
/// 行內任意位置接續，這是「只解析一段」唯一能降低誤差的作法。
///
/// 格線與位元組位移都不保證落在字元邊界上（`本` 之類的多位元組字元），
/// 因此兩端都要再對齊，否則切片會 panic。
fn window_range(text: &str, vis: (usize, usize)) -> (usize, usize) {
    let (vb_start, vb_end) = char_pair_to_byte(text, vis.0, vis.1);
    let base = vb_start.saturating_sub(WINDOW_BACKOFF) / WINDOW_ALIGN * WINDOW_ALIGN;
    let limit = vb_start.min(base + WINDOW_SNAP);
    let start = text.as_bytes()[base..limit]
        .iter()
        .rposition(|b| matches!(b, b';' | b'{' | b'}'))
        .map_or(base, |i| base + i + 1);
    // 起點只往前挪到邊界（不可超過可見範圍起點），終點取兩者的較大值
    let start = snap_forward(text, start).min(vb_start);
    let end = snap_back(
        text,
        start
            .saturating_add(WINDOW_BYTES)
            .max(vb_end)
            .min(text.len()),
    )
    .max(start);
    (start, end)
}

/// 由突顯器的輸出建立區段；整段同色時收斂成「整行以前景色顯示」的空區段
fn spans_of(
    hl: &mut HighlightState,
    ops: &[(usize, ScopeStackOp)],
    with_nl: &str,
    highlighter: &Highlighter,
    fg: (u8, u8, u8),
) -> Vec<HighlightSpan> {
    let mut spans = Vec::new();
    let mut uniform = true;
    for (style, piece) in HighlightIterator::new(hl, ops, with_nl, highlighter) {
        let piece = piece.trim_end_matches('\n');
        if piece.is_empty() {
            continue;
        }
        let c = style.foreground;
        let rgb = (c.r, c.g, c.b);
        let bold = style.font_style.contains(FontStyle::BOLD);
        let italic = style.font_style.contains(FontStyle::ITALIC);
        uniform &= rgb == fg && !bold && !italic;
        spans.push(HighlightSpan {
            skip_chars: 0,
            text: piece.to_string(),
            color_rgb: rgb,
            bold,
            italic,
        });
    }
    if uniform {
        spans.clear();
        spans.push(HighlightSpan::plain(String::new(), fg));
    }
    spans
}

/// 只突顯超長行的一段視窗；視窗之前的字元記在首個區段的 `skip_chars`，以前景色繪製
fn highlight_window(
    text: &str,
    syntax: &SyntaxReference,
    highlighter: &Highlighter,
    vis: (usize, usize),
    fg: (u8, u8, u8),
) -> LineSpans {
    let (start, end) = window_range(text, vis);
    let skip = text[..start].chars().count();
    let slice = &text[start..end];
    let with_nl = format!("{slice}\n");
    let mut state = ParseState::new(syntax);
    let ops = state.parse_line(&with_nl, syntax_set()).unwrap_or_default();
    let mut hl = HighlightState::new(highlighter, ScopeStack::new());
    let mut spans = spans_of(&mut hl, &ops, &with_nl, highlighter, fg);
    let to = skip + slice.chars().count();
    let hash = crate::core::content_hash(text);
    if spans.len() == 1 && spans[0].text.is_empty() {
        // 整段同色：整行以前景色顯示，但仍只宣稱已解析到視窗結尾
        return LineSpans {
            spans: Rc::new(spans),
            from: 0,
            to,
            hash,
        };
    }
    if skip > 0 {
        spans[0].skip_chars = skip;
    }
    LineSpans {
        spans: Rc::new(spans),
        from: skip,
        to,
        hash,
    }
}

/// 單一檢查點：進入 `line` 行前的解析狀態（= 前一行結束後）
struct Checkpoint {
    line: usize,
    parse: ParseState,
    hl: HighlightState,
}

/// 一行的突顯結果，以及它涵蓋的字元範圍
struct LineSpans {
    spans: Rc<Vec<HighlightSpan>>,
    /// 涵蓋範圍（相對於行首的字元索引）；整行皆已解析時為 `0..usize::MAX`
    from: usize,
    to: usize,
    /// 行內容雜湊。視窗突顯的超長行靠它判斷內容變了沒：沒變就不重建視窗
    hash: u64,
}

impl LineSpans {
    /// 整行皆已解析
    fn whole(spans: Vec<HighlightSpan>) -> Self {
        Self {
            spans: Rc::new(spans),
            from: 0,
            to: usize::MAX,
            hash: 0,
        }
    }

    fn covers(&self, want: (usize, usize)) -> bool {
        self.from <= want.0 && self.to >= want.1
    }
}

/// 一份文件的語法突顯快取：保存解析狀態檢查點與已突顯的行
///
/// 編輯只標記 `dirty_from`，不丟棄後續行的快取；重解析時與編輯前留下的
/// 檢查點比對狀態，一致（收斂）即停止——典型編輯只需重解析被編輯的行。
pub struct SyntaxCache {
    syntax_name: String,
    theme_name: String,
    is_dark: bool,
    /// 依行號遞增；含編輯後仍未重驗證的「舊」檢查點（僅供收斂比對，不作為起算點）
    checkpoints: Vec<Checkpoint>,
    /// 自此行（含）起的快取不可信；None = 沒有失效
    dirty_from: Option<usize>,
    /// 分時解析中斷點：此行（含）之後尚未突顯；None = 沒有未完成的工作
    parse_frontier: Option<usize>,
    /// 單次 highlight 的解析預算（測試可調）；None = 不限時
    parse_budget: Option<Duration>,
    lines: HashMap<usize, LineSpans>,
}

impl Default for SyntaxCache {
    fn default() -> Self {
        Self {
            syntax_name: PLAIN_TEXT.to_string(),
            theme_name: String::new(),
            is_dark: false,
            checkpoints: Vec::new(),
            dirty_from: None,
            parse_frontier: None,
            parse_budget: Some(PARSE_BUDGET),
            lines: HashMap::new(),
        }
    }
}

impl SyntaxCache {
    /// 自第 `line` 行起（含）的快取失效
    ///
    /// 不立即重解析也不丟棄後續快取：保留舊檢查點供收斂比對，待下次
    /// [`Self::highlight`] 時才重解析受影響的範圍。
    pub fn invalidate_from(&mut self, line: usize) {
        self.dirty_from = Some(self.dirty_from.map_or(line, |d| d.min(line)));
    }

    /// Rebase cached line identities before invalidating parser state.
    pub fn lines_replaced(&mut self, start: usize, removed: usize, inserted: usize) {
        if removed != inserted {
            let old_end = start + removed;
            let shifted = |line: usize| line - removed + inserted;
            self.checkpoints.retain_mut(|c| {
                if c.line >= old_end {
                    c.line = shifted(c.line);
                    true
                } else {
                    c.line < start
                }
            });
            self.lines
                .retain(|&line, _| line < start || line >= old_end);
            // Remove all moving entries first, so shifted keys cannot overwrite
            // entries that have not moved yet. Span allocations remain Rc-shared.
            let moving: Vec<_> = self.lines.extract_if(|&line, _| line >= old_end).collect();
            self.lines.extend(
                moving
                    .into_iter()
                    .map(|(line, spans)| (shifted(line), spans)),
            );
        }
        self.invalidate_from(start);
        if let Some(frontier) = &mut self.parse_frontier {
            *frontier = (*frontier).min(start);
        }
    }

    /// 清除全部快取
    pub fn clear(&mut self) {
        self.checkpoints.clear();
        self.dirty_from = None;
        self.parse_frontier = None;
        self.lines.clear();
    }

    /// 檢查點數量上限；過多時只保留整段界線的檢查點
    fn trim_checkpoints(&mut self) {
        if self.checkpoints.len() > CHECKPOINT_CAP {
            self.checkpoints
                .retain(|c| c.line % CHECKPOINT_INTERVAL == 0);
        }
    }

    /// 文字預設前景色
    pub fn default_fg(&self) -> (u8, u8, u8) {
        theme_by_name(&self.theme_name, self.is_dark)
            .settings
            .foreground
            .map(|c| (c.r, c.g, c.b))
            .unwrap_or(if self.is_dark {
                (216, 222, 233)
            } else {
                (34, 34, 34)
            })
    }

    /// 取得 [first, first + count) 行的突顯結果；語法或主題改變時自動重建
    ///
    /// `windows` 是畫面可見行的字元範圍 `(行號, 起始字元, 結束字元)`（依行號排序）。
    /// 行長超過 [`WINDOW_LINE_BYTES`] 者只解析涵蓋該範圍的一段視窗，其餘字元以
    /// 前景色顯示；成本因此只與可見字元數有關，而與行長無關。
    ///
    /// 解析工作超過每幀預算時先回傳前景色暫替區段（[`Self::has_pending`] 為真，
    /// UI 應要求重繪續跑）；列印請改用 [`Self::highlight_full`]。
    #[allow(clippy::too_many_arguments)] // 參數與快取輸入一一對應，拆成結構只是多一層轉手
    pub fn highlight(
        &mut self,
        lines: &[String],
        first: usize,
        count: usize,
        syntax_name: &str,
        theme_name: &str,
        is_dark: bool,
        windows: &[(usize, usize, usize)],
    ) -> Vec<Rc<Vec<HighlightSpan>>> {
        self.highlight_inner(
            lines,
            first,
            count,
            syntax_name,
            theme_name,
            is_dark,
            self.parse_budget,
            windows,
        )
    }

    /// 無預算上限的完整突顯（列印用）：會先跑完上次分時剩下的進度
    pub fn highlight_full(
        &mut self,
        lines: &[String],
        first: usize,
        count: usize,
        syntax_name: &str,
        theme_name: &str,
        is_dark: bool,
    ) -> Vec<Rc<Vec<HighlightSpan>>> {
        if self.parse_frontier.is_some() {
            self.highlight_inner(
                lines,
                0,
                lines.len(),
                syntax_name,
                theme_name,
                is_dark,
                None,
                &[],
            );
        }
        self.highlight_inner(
            lines,
            first,
            count,
            syntax_name,
            theme_name,
            is_dark,
            None,
            &[],
        )
    }

    /// 是否還有本輪未解析完的行（UI 應要求重繪以續跑）
    pub fn has_pending(&self) -> bool {
        self.parse_frontier.is_some()
    }

    #[allow(clippy::too_many_arguments)] // 同上；呼叫端只有 highlight 與 highlight_full
    fn highlight_inner(
        &mut self,
        lines: &[String],
        first: usize,
        count: usize,
        syntax_name: &str,
        theme_name: &str,
        is_dark: bool,
        budget: Option<Duration>,
        windows: &[(usize, usize, usize)],
    ) -> Vec<Rc<Vec<HighlightSpan>>> {
        if self.syntax_name != syntax_name
            || self.theme_name != theme_name
            || self.is_dark != is_dark
        {
            self.syntax_name = syntax_name.to_string();
            self.theme_name = theme_name.to_string();
            self.is_dark = is_dark;
            self.clear();
        }
        let end = (first + count).min(lines.len());
        if first >= end {
            return Vec::new();
        }
        let fg = self.default_fg();
        // 只有帶視窗資訊（畫面可見範圍）才做視窗突顯；列印與其他完整請求傳空切片
        let windowed = !windows.is_empty();
        let dirty = self.dirty_from;
        let pending = self.parse_frontier;
        let want = |l: usize| view_range(windows, l);
        // 快取已涵蓋要求的範圍（不判斷內容是否仍有效）
        let cached_ok = |cache: &HashMap<usize, LineSpans>, l: usize| {
            cache.get(&l).is_some_and(|c| c.covers(want(l)))
        };
        // 這一行是否仍需（重新）突顯
        let pending_line = |cache: &HashMap<usize, LineSpans>, l: usize| -> bool {
            let Some(c) = cache.get(&l) else {
                return true;
            };
            if windowed && lines[l].len() > WINDOW_LINE_BYTES {
                // 超長行只解析自己的視窗，與跨行狀態無關：內容或視窗範圍變了才重建。
                // 內容比對用雜湊，編輯別的行不會連帶重建（這才是分時預算的真正用途）。
                !c.covers(want(l)) || c.hash != crate::core::content_hash(&lines[l])
            } else {
                dirty.is_some_and(|d| l >= d) || !c.covers(want(l))
            }
        };
        let Some(syntax) = find_syntax(syntax_name) else {
            // 純文字：以空白文字區段代表整行前景色，並快取起來避免每幀複製整行
            self.parse_frontier = None;
            let mut out = Vec::with_capacity(end - first);
            for l in first..end {
                let cached = self.lines.entry(l).or_insert_with(|| {
                    LineSpans::whole(vec![HighlightSpan::plain(String::new(), fg)])
                });
                out.push(Rc::clone(&cached.spans));
            }
            return out;
        };
        if dirty.is_none()
            && pending.is_none_or(|f| f >= end)
            && (first..end).all(|l| cached_ok(&self.lines, l))
        {
            return (first..end)
                .map(|l| Rc::clone(&self.lines[&l].spans))
                .collect();
        }

        // 逐行結果快取只需涵蓋最近看過的範圍，過大時清空避免記憶體無限成長
        if self.lines.len() > 5000 {
            self.lines.clear();
        }
        let theme = theme_by_name(theme_name, is_dark);
        let highlighter = Highlighter::new(theme);
        let ps = syntax_set();

        // 需要重建/建立突顯的起點：
        // - 有中斷點（frontier）時，其前的行都已完成，可視範圍在其下時直接沿用快取
        // - 有編輯失效（dirty）時，自 dirty（或可視範圍起點，取較小）起狀態都須重掃
        let work_from = match (dirty, self.parse_frontier) {
            (Some(d), Some(f)) => first.max(d.min(f)),
            (Some(d), None) => first.min(d),
            (None, Some(f)) => first.max(f),
            (None, None) => first,
        };
        // 起算點：進入 work_from 前最近的「有效」檢查點。行號 > dirty 的檢查點
        // 是編輯前留下的舊狀態，從它起算會與後面的舊檢查點形成假收斂，不可作為起點；
        // 沒有有效檢查點時由第 0 行或目標附近重新起算
        let cp_limit = work_from.min(dirty.unwrap_or(usize::MAX));
        let at = self.checkpoints.partition_point(|c| c.line <= cp_limit);
        let save_checkpoints = at > 0 || work_from <= MAX_CATCH_UP_LINES;
        let (mut parse, mut hl, mut line_no) = if at > 0 {
            let cp = &self.checkpoints[at - 1];
            (cp.parse.clone(), cp.hl.clone(), cp.line)
        } else {
            let start = if work_from <= MAX_CATCH_UP_LINES {
                0
            } else {
                work_from - work_from % CHECKPOINT_INTERVAL
            };
            (
                ParseState::new(syntax),
                HighlightState::new(&highlighter, ScopeStack::new()),
                start,
            )
        };
        if self.checkpoints.is_empty() && save_checkpoints {
            self.checkpoints.push(Checkpoint {
                line: 0,
                parse: parse.clone(),
                hl: hl.clone(),
            });
        }

        let deadline = budget.map(|b| Instant::now() + b);
        let mut bytes_since = 0usize;
        let mut converged = None;
        let mut cut_at = None;
        while line_no < end {
            let text = &lines[line_no];
            // 超長行：只解析可見視窗。視窗解析有自己的起始狀態，與逐行狀態無關，
            // 因此這種行對「跨行解析狀態」是透明的：不消耗也不產生狀態。好處是
            // 在超長行內編輯不會連帶重解析它後面的行，且狀態仍然確定（可收斂）。
            if windowed && text.len() > WINDOW_LINE_BYTES {
                if line_no >= work_from && pending_line(&self.lines, line_no) {
                    let entry = highlight_window(text, syntax, &highlighter, want(line_no), fg);
                    self.lines.insert(line_no, entry);
                }
            } else {
                // 超長行（列印）只解析開頭（在 UTF-8 字元邊界截斷），其餘字元沿用前景色
                let (with_nl, prefix_only) = if text.len() <= MAX_PARSE_LINE_BYTES {
                    (format!("{}\n", text), false)
                } else {
                    let mut cut = MAX_PARSE_LINE_BYTES;
                    while !text.is_char_boundary(cut) {
                        cut -= 1;
                    }
                    (format!("{}\n", &text[..cut]), true)
                };
                let ops = parse.parse_line(&with_nl, ps).unwrap_or_default();
                bytes_since += with_nl.len();
                // 需要重建的行（≥ work_from 且「已失效或沒有快取」）：產生並覆蓋快取；
                // 其餘只推進突顯狀態
                let stale = dirty.is_some_and(|d| line_no >= d);
                if line_no >= work_from && (stale || !self.lines.contains_key(&line_no)) {
                    // 超長行解析到的開頭就是「已解析範圍」上限（位元組數不會小於字元數，安全）
                    let to = if prefix_only {
                        MAX_PARSE_LINE_BYTES
                    } else {
                        usize::MAX
                    };
                    self.lines.insert(
                        line_no,
                        LineSpans {
                            spans: Rc::new(spans_of(&mut hl, &ops, &with_nl, &highlighter, fg)),
                            from: 0,
                            to,
                            hash: 0,
                        },
                    );
                } else {
                    // 只推進突顯狀態，不產生區段
                    for _ in HighlightIterator::new(&mut hl, &ops, &with_nl, &highlighter) {}
                }
            }
            let next = line_no + 1;
            // 收斂判定：解析完 dirty 之後的行，若進入下一行的狀態與編輯前的
            // 檢查點相同，代表更後面的舊快取仍然正確，直接沿用並停止
            if dirty.is_none_or(|d| next > d) {
                let at = self.checkpoints.partition_point(|c| c.line < next);
                if let Some(c) = self.checkpoints.get(at).filter(|c| c.line == next) {
                    if c.parse == parse && c.hl == hl {
                        if (next..end).all(|l| cached_ok(&self.lines, l)) {
                            converged = Some(next);
                            break;
                        }
                    } else {
                        // 狀態已分歧：以此行後的新狀態取代舊檢查點
                        self.checkpoints[at] = Checkpoint {
                            line: next,
                            parse: parse.clone(),
                            hl: hl.clone(),
                        };
                    }
                }
            }
            // 分時預算：超過就中斷。存下目前狀態當檢查點，下幀自 next 續跑；
            // 沒有剩餘工作（其餘行都有快取且未失效）就直接收工
            if let Some(deadline) = deadline
                && Instant::now() >= deadline
            {
                let rest_work = (next..end).find(|&l| pending_line(&self.lines, l));
                if rest_work.is_some() {
                    let at = self.checkpoints.partition_point(|c| c.line < next);
                    let exists = self.checkpoints.get(at).is_some_and(|c| c.line == next);
                    if !exists {
                        self.checkpoints.insert(
                            at,
                            Checkpoint {
                                line: next,
                                parse: parse.clone(),
                                hl: hl.clone(),
                            },
                        );
                    }
                    cut_at = Some(next);
                }
                break;
            }
            if save_checkpoints {
                let at = self.checkpoints.partition_point(|c| c.line < next);
                let exists = self.checkpoints.get(at).is_some_and(|c| c.line == next);
                if !exists
                    && (next % CHECKPOINT_INTERVAL == 0 || bytes_since >= CHECKPOINT_MIN_BYTES)
                {
                    self.checkpoints.insert(
                        at,
                        Checkpoint {
                            line: next,
                            parse: parse.clone(),
                            hl: hl.clone(),
                        },
                    );
                    bytes_since = 0;
                    self.trim_checkpoints();
                }
            }
            line_no = next;
        }
        match converged {
            Some(_) => {
                // 收斂：next 起的舊快取仍然正確
                self.dirty_from = None;
                self.parse_frontier = None;
            }
            None => match cut_at {
                Some(next) => {
                    // 預算中斷：[work_from..next) 已重建；dirty 尚未驗證到收斂，
                    // 未重建的失效區仍不可信
                    self.dirty_from = dirty.map(|d| d.max(next));
                    self.parse_frontier = Some(next);
                }
                None => {
                    // 已處理到 end
                    self.parse_frontier = None;
                    self.dirty_from =
                        (dirty.is_some_and(|d| end < d) && end < lines.len()).then_some(end);
                }
            },
        }
        // out 依可視範圍補齊：快取優先，沒有的行以前景色暫替
        let missing = Rc::new(vec![HighlightSpan::plain(String::new(), fg)]);
        let mut out = Vec::with_capacity(end - first);
        for l in first..end {
            out.push(
                self.lines
                    .get(&l)
                    .map_or_else(|| Rc::clone(&missing), |c| Rc::clone(&c.spans)),
            );
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 反覆呼叫直到分時解析完成，回傳最後一次的完整結果
    fn drain(
        cache: &mut SyntaxCache,
        lines: &[String],
        first: usize,
        count: usize,
    ) -> Vec<Rc<Vec<HighlightSpan>>> {
        loop {
            let out = cache.highlight(lines, first, count, "Rust", "InspiredGitHub", false, &[]);
            if !cache.has_pending() {
                return out;
            }
        }
    }

    #[test]
    fn test_bundled_syntax_palettes_color_real_highlighted_tokens() {
        let presets = super::super::settings::theme_presets();
        assert_eq!(presets.len(), 26);
        let lines = [r#"let name = "MadEdit"; // comment"#.into()];
        for preset in presets {
            for (dark, colors) in [(false, &preset.syntax.light), (true, &preset.syntax.dark)] {
                assert_eq!(colors.tokens.len(), 21);
                let name = &preset.name;
                let actual = theme_colors(&name, dark);
                assert_eq!(actual.background, colors.background.into());
                assert_eq!(actual.foreground, colors.foreground.into());
                let ini = ["[section]".into(), "key=value".into(), "; note".into()];
                let nut = ["local n = 1; // note".into()];
                // INI and Squirrel have fixed-color patches for other themes; presets keep
                // their own palette for them too.
                for (syntax, sample, row, role, text) in [
                    ("Rust", &lines[..], 0, "keyword", "let"),
                    ("Rust", &lines[..], 0, "string", "MadEdit"),
                    ("Rust", &lines[..], 0, "comment", "comment"),
                    ("INI", &ini[..], 0, "title", "section"),
                    ("INI", &ini[..], 1, "property", "key"),
                    ("INI", &ini[..], 2, "comment", "note"),
                    ("Squirrel", &nut[..], 0, "keyword", "local"),
                    ("Squirrel", &nut[..], 0, "comment", "note"),
                ] {
                    let highlighted = SyntaxCache::default().highlight_full(
                        sample,
                        0,
                        sample.len(),
                        syntax,
                        name,
                        dark,
                    );
                    let [r, g, b] = colors.tokens[role];
                    assert!(
                        highlighted[row]
                            .iter()
                            .any(|span| span.text.contains(text) && span.color_rgb == (r, g, b)),
                        "{name} (dark={dark}) {syntax} {text}: {:?}",
                        highlighted[row]
                    );
                }
            }
        }
    }

    #[test]
    fn test_syntax_theme_resolves_pairs_and_falls_back_for_unpaired_appearance() {
        let catalog = theme_catalog();
        for dark in [false, true] {
            let default = &catalog.themes.themes[default_theme_name(dark)];
            assert!(std::ptr::eq(catalog.resolve("", dark), default));
            let suffix = if dark { ".dark" } else { ".light" };
            assert!(std::ptr::eq(
                catalog.resolve("base16-ocean", dark),
                &catalog.themes.themes[&format!("base16-ocean{suffix}")]
            ));
        }
        assert!(std::ptr::eq(
            catalog.resolve("InspiredGitHub", true),
            &catalog.themes.themes[default_theme_name(true)]
        ));
    }

    #[test]
    fn test_custom_syntax_and_theme_override_fallbacks_despite_bad_files() {
        let dir = crate::test_support::TempDir::new("custom-syntax-theme");
        let syntaxes = dir.path().join("syntaxes/nested");
        let themes = dir.path().join("themes");
        std::fs::create_dir_all(&syntaxes).unwrap();
        std::fs::create_dir_all(&themes).unwrap();
        std::fs::write(
            syntaxes.join("00-broken.sublime-syntax"),
            "contexts: [invalid",
        )
        .unwrap();
        std::fs::write(
            syntaxes.join("custom.sublime-syntax"),
            r#"%YAML 1.2
---
name: Custom Language
file_extensions: [ts, toml, CustomFile]
scope: source.custom
contexts:
  main:
    - match: '\bmagic\b'
      scope: keyword.control.custom
"#,
        )
        .unwrap();
        std::fs::write(themes.join("00-broken.tmTheme"), "not a plist").unwrap();
        std::fs::write(
            themes.join("Custom.tmTheme"),
            r##"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>name</key><string>Custom</string>
<key>settings</key><array>
<dict><key>settings</key><dict><key>foreground</key><string>#112233</string></dict></dict>
<dict><key>scope</key><string>keyword.control.custom</string><key>settings</key><dict>
<key>foreground</key><string>#dd2244</string><key>fontStyle</key><string>bold italic</string>
</dict></dict></array></dict></plist>"##,
        )
        .unwrap();
        let defaults = load_syntaxes(None);
        assert_eq!(
            detect_syntax_in(&defaults, Path::new("foo.ts"), ""),
            "JavaScript"
        );
        let ps = load_syntaxes(Some(dir.path()));
        for file in ["foo.ts", "foo.toml", "CustomFile"] {
            assert_eq!(
                detect_syntax_in(&ps, Path::new(file), ""),
                "Custom Language"
            );
        }
        let themes = load_themes(Some(dir.path()));
        let theme = &themes.themes["Custom"];
        let syntax = ps.find_syntax_by_name("Custom Language").unwrap();
        let mut hl = syntect::easy::HighlightLines::new(syntax, theme);
        let spans = hl.highlight_line("magic\n", &ps).unwrap();
        let style = spans.iter().find(|(_, s)| s.contains("magic")).unwrap().0;
        assert_eq!(
            (style.foreground.r, style.foreground.g, style.foreground.b),
            (0xdd, 0x22, 0x44)
        );
        assert!(
            style
                .font_style
                .contains(FontStyle::BOLD | FontStyle::ITALIC)
        );
        assert!(themes.themes.contains_key("InspiredGitHub"));
    }

    /// Scope stack (space-separated) in effect at the first occurrence of
    /// `needle` on the 1-based `line_no` of `text`.
    fn scopes_at(ps: &SyntaxSet, syntax: &str, text: &str, line_no: usize, needle: &str) -> String {
        let syntax = ps.find_syntax_by_name(syntax).unwrap();
        let mut state = ParseState::new(syntax);
        let mut stack = ScopeStack::new();
        for (index, line) in syntect::util::LinesWithEndings::from(text).enumerate() {
            let ops = state.parse_line(line, ps).unwrap();
            let target = (index + 1 == line_no).then(|| line.find(needle).unwrap());
            for (range, op) in syntect::easy::ScopeRangeIterator::new(&ops, line) {
                stack.apply(op).unwrap();
                if target.is_some_and(|t| range.contains(&t)) {
                    return stack
                        .as_slice()
                        .iter()
                        .map(|s| s.build_string())
                        .collect::<Vec<_>>()
                        .join(" ");
                }
            }
        }
        panic!("{needle:?} not found on line {line_no}");
    }

    #[test]
    fn test_example_syntaxes_load_and_highlight_their_samples() {
        // examples/syntaxes is documentation for users, not bundled: keep it loadable.
        let dir = crate::test_support::TempDir::new("example-syntaxes");
        let syntaxes = dir.path().join("syntaxes");
        std::fs::create_dir_all(&syntaxes).unwrap();
        for (name, text) in [
            (
                "VisualBasic.sublime-syntax",
                include_str!("../../examples/syntaxes/VisualBasic.sublime-syntax"),
            ),
            (
                "ASPNET.sublime-syntax",
                include_str!("../../examples/syntaxes/ASPNET.sublime-syntax"),
            ),
        ] {
            std::fs::write(syntaxes.join(name), text).unwrap();
        }
        let ps = load_syntaxes(Some(dir.path()));
        for file in ["a.bas", "Form1.frm", "Class1.cls", "a.vbs", "a.vb"] {
            assert_eq!(detect_syntax_in(&ps, Path::new(file), ""), "Visual Basic");
        }
        for file in ["Default.aspx", "a.ascx", "Site.master", "Global.asax"] {
            assert_eq!(detect_syntax_in(&ps, Path::new(file), ""), "HTML (ASP.NET)");
        }
        assert_eq!(detect_syntax_in(&ps, Path::new("a.asp"), ""), "HTML (ASP)");

        let form = include_str!("../../examples/syntaxes/samples/Form1.frm");
        let vb = |line, needle| scopes_at(&ps, "Visual Basic", form, line, needle);
        assert!(vb(2, "VB.Form").ends_with("support.class.vb"));
        assert!(vb(9, "GetTickCount").ends_with("entity.name.function.vb"));
        assert!(vb(12, "\"\"hi").ends_with("constant.character.escape.vb"));
        assert!(vb(13, "&HFF").ends_with("constant.numeric.hex.vb"));
        assert!(vb(16, "#1/1/2000#").ends_with("constant.other.date.vb"));
        assert!(vb(17, "old").ends_with("comment.line.rem.vb"));

        let cs_page = include_str!("../../examples/syntaxes/samples/Default.aspx");
        let cs = |line, needle| scopes_at(&ps, "HTML (ASP.NET)", cs_page, line, needle);
        assert!(cs(1, "CodeBehind").ends_with("entity.other.attribute-name.aspnet"));
        assert!(cs(2, "not code").ends_with("comment.block.aspnet"));
        assert!(cs(4, "Eval").contains("source.cs.embedded.aspnet"));
        assert!(cs(7, "int").ends_with("storage.type.cs"));
        assert!(cs(9, "var").contains("source.js"));

        let vb_page = include_str!("../../examples/syntaxes/samples/Vb.aspx");
        let page = |line, needle| scopes_at(&ps, "HTML (ASP.NET)", vb_page, line, needle);
        assert!(page(2, "Format").ends_with("support.function.builtin.vb"));
        assert!(page(5, "Dim").contains("source.vb.embedded.aspnet"));
        assert!(page(5, "note").ends_with("comment.line.apostrophe.vb"));
    }

    #[test]
    fn test_missing_custom_resource_folders_keep_builtins() {
        let dir = crate::test_support::TempDir::new("no-custom-syntax");
        let ps = load_syntaxes(Some(dir.path()));
        assert_eq!(detect_syntax_in(&ps, Path::new("foo.ts"), ""), "JavaScript");
        assert_eq!(detect_syntax_in(&ps, Path::new("foo.swift"), ""), "Rust");
        assert_eq!(detect_syntax_in(&ps, Path::new("foo.rs"), ""), "Rust");
        assert!(
            load_themes(Some(dir.path()))
                .themes
                .contains_key("InspiredGitHub")
        );
    }

    #[test]
    fn test_markdown_preserves_bold_and_italic_spans() {
        let lines = vec!["# Heading".into(), "**bold** and *italic*".into()];
        let spans = SyntaxCache::default().highlight_full(
            &lines,
            0,
            lines.len(),
            "Markdown",
            "InspiredGitHub",
            false,
        );
        assert!(
            spans[0]
                .iter()
                .any(|s| s.bold && s.text.contains("Heading"))
        );
        assert!(spans[1].iter().any(|s| s.bold && s.text.contains("bold")));
        assert!(
            spans[1]
                .iter()
                .any(|s| s.italic && s.text.contains("italic"))
        );
    }

    #[test]
    fn test_bundled_syntax_palettes_preserve_markdown_emphasis() {
        let lines = [
            "# Heading with *heading emphasis*".into(),
            "**strong** and *emphasis* and **outer *nested* text**".into(),
        ];
        for preset in super::super::settings::theme_presets() {
            let mut cache = SyntaxCache::default();
            for dark in [false, true] {
                let spans =
                    cache.highlight_full(&lines, 0, lines.len(), "Markdown", &preset.name, dark);
                for (row, text, bold, italic) in [
                    (0, "Heading", true, false),
                    (0, "heading emphasis", true, true),
                    (1, "strong", true, false),
                    (1, "emphasis", false, true),
                    (1, "nested", true, true),
                ] {
                    assert!(
                        spans[row].iter().any(|span| span.text.contains(text)
                            && span.bold == bold
                            && span.italic == italic),
                        "{} (dark={dark}): {text} in {:?}",
                        preset.name,
                        spans[row]
                    );
                }
            }
        }
    }

    #[test]
    fn test_foreground_colored_styles_are_not_collapsed() {
        let mut theme = Theme::default();
        let color = syntect::highlighting::Color {
            r: 30,
            g: 40,
            b: 50,
            a: 255,
        };
        theme.settings.foreground = Some(color);
        theme.scopes.push(syntect::highlighting::ThemeItem {
            scope: "markup.heading".parse().unwrap(),
            style: syntect::highlighting::StyleModifier {
                foreground: Some(color),
                font_style: Some(FontStyle::BOLD | FontStyle::ITALIC),
                ..Default::default()
            },
        });
        let highlighter = Highlighter::new(&theme);
        let mut parse = ParseState::new(syntax_set().find_syntax_by_name("Markdown").unwrap());
        let mut hl = HighlightState::new(&highlighter, ScopeStack::new());
        let ops = parse.parse_line("# Heading\n", syntax_set()).unwrap();
        let spans = spans_of(&mut hl, &ops, "# Heading\n", &highlighter, (30, 40, 50));
        assert!(
            spans
                .iter()
                .any(|s| s.bold && s.italic && s.text.contains("Heading"))
        );
    }

    #[test]
    fn test_bundled_powershell_syntax_loads_and_highlights() {
        let ps = load_syntaxes(None);
        for file in ["script.ps1", "module.psm1", "data.psd1"] {
            assert_eq!(
                detect_syntax_in(&ps, Path::new(file), ""),
                "PowerShell",
                "{file}"
            );
        }
        assert!(
            syntax_names().iter().any(|name| name == "PowerShell"),
            "the syntax menu must list PowerShell"
        );
        let syntax = ps
            .find_syntax_by_name("PowerShell")
            .expect("bundled PowerShell syntax");
        let pushes = |line: &str, needle: &str| {
            let mut state = ParseState::new(syntax);
            let ops = state.parse_line(line, &ps).unwrap();
            ops.iter().any(|(_, op)| matches!(op, ScopeStackOp::Push(scope) if scope.to_string().contains(needle)))
        };
        assert!(
            pushes("# a comment\n", "comment.line"),
            "line comments must be recognized"
        );
        assert!(
            pushes("<# block\n", "comment.block"),
            "block comments must be recognized"
        );
        assert!(
            pushes("Get-ChildItem -Path $env:PATH\n", "support.function"),
            "cmdlets must be recognized"
        );
        assert!(
            pushes("$name = 'value'\n", "variable.other"),
            "variables must be recognized"
        );
        assert_eq!(
            comment_tokens("PowerShell"),
            (Some("#"), Some(("<#", "#>")))
        );
    }

    #[test]
    fn test_bundled_squirrel_syntax_loads_and_highlights() {
        let ps = load_syntaxes(None);
        // .nut 在狀態欄顯示為 nut（高亮與選單仍是 Squirrel 語法）
        assert_eq!(detect_syntax_in(&ps, Path::new("script.nut"), ""), "nut");
        assert!(
            syntax_names().iter().any(|name| name == "Squirrel"),
            "the syntax menu must list Squirrel"
        );
        assert_eq!(
            find_syntax("nut").map(|s| s.name.as_str()),
            Some("Squirrel")
        );
        let syntax = ps
            .find_syntax_by_name("Squirrel")
            .expect("bundled Squirrel syntax");
        let pushes = |line: &str, needle: &str| {
            let mut state = ParseState::new(syntax);
            let ops = state.parse_line(line, &ps).unwrap();
            ops.iter().any(|(_, op)| matches!(op, ScopeStackOp::Push(scope) if scope.to_string().contains(needle)))
        };
        assert!(
            pushes("// a comment\n", "comment.line"),
            "line comments must be recognized"
        );
        assert!(
            pushes("/* block */\n", "comment.block"),
            "block comments must be recognized"
        );
        assert!(
            pushes("class Foo extends Bar\n", "entity.name.type"),
            "classes must be recognized"
        );
        assert!(
            pushes("local n = 0x1A;\n", "constant.numeric"),
            "numbers must be recognized"
        );
        assert!(
            pushes("local s = \"hi\";\n", "string.quoted"),
            "strings must be recognized"
        );
        // 使用者擴充（ADO / Win32 / MFC）：類別、常數與呼叫
        assert!(
            pushes("local c = ADOSQLCommand();\n", "support.class"),
            "ADO classes must be recognized"
        );
        assert!(
            pushes("local ds = ADODataset();\n", "support.class"),
            "ADO dataset type must be recognized"
        );
        assert!(
            pushes("local r = MB_OK;\n", "constant.other"),
            "Win32 constants must be recognized"
        );
        assert!(
            pushes("local t = DB_DRIVER_TYPE_MSSQL;\n", "constant.other"),
            "ADO driver constants must be recognized"
        );
        assert!(
            pushes("AttachToDB(c, \"x\");\n", "support.function"),
            "extended functions must be recognized"
        );
        assert!(
            pushes("db.openQuery(\"select 1\");\n", "support.function"),
            "member calls must be recognized"
        );
        assert!(
            pushes("ds.MoveNext();\n", "support.function"),
            "dataset methods after a dot must be recognized"
        );
        // 同名區域變數不應被標成函式（open 不是呼叫）
        assert!(
            !pushes("local open = 1;\n", "support.function"),
            "plain identifiers must stay unscoped"
        );
        assert_eq!(comment_tokens("Squirrel"), (Some("//"), Some(("/*", "*/"))));
        assert_eq!(comment_tokens("nut"), (Some("//"), Some(("/*", "*/"))));
    }

    #[test]
    fn test_bundled_ini_syntax_loads_and_highlights() {
        let ps = load_syntaxes(None);
        for file in ["config.ini", "settings.cfg", "app.conf"] {
            assert_eq!(detect_syntax_in(&ps, Path::new(file), ""), "INI", "{file}");
        }
        assert!(
            syntax_names().iter().any(|name| name == "INI"),
            "the syntax menu must list INI"
        );
        let syntax = ps.find_syntax_by_name("INI").expect("bundled INI syntax");
        let pushes = |line: &str, needle: &str| {
            let mut state = ParseState::new(syntax);
            let ops = state.parse_line(line, &ps).unwrap();
            ops.iter().any(|(_, op)| matches!(op, ScopeStackOp::Push(scope) if scope.to_string().contains(needle)))
        };
        assert!(
            pushes("; note\n", "comment.line"),
            "semicolon comments must be recognized"
        );
        assert!(
            pushes("[Section]\n", "entity.name"),
            "sections must be recognized"
        );
        assert!(
            pushes("key=value\n", "meta.mapping"),
            "key-value pairs must be recognized"
        );
        assert_eq!(comment_tokens("INI"), (Some(";"), None));
    }

    #[test]
    fn test_bundled_gitignore_syntax_loads_and_highlights() {
        let ps = load_syntaxes(None);
        for file in [
            ".gitignore",
            "gitignore",
            ".ignore",
            "ignore",
            ".dockerignore",
        ] {
            assert_eq!(
                detect_syntax_in(&ps, Path::new(file), ""),
                "Git Ignore",
                "{file}"
            );
        }
        assert!(
            syntax_names().iter().any(|name| name == "Git Ignore"),
            "the syntax menu must list Git Ignore"
        );
        let syntax = ps
            .find_syntax_by_name("Git Ignore")
            .expect("bundled Git Ignore syntax");
        let pushes = |line: &str, needle: &str| {
            let mut state = ParseState::new(syntax);
            let ops = state.parse_line(line, &ps).unwrap();
            ops.iter().any(|(_, op)| matches!(op, ScopeStackOp::Push(scope) if scope.to_string().contains(needle)))
        };
        assert!(
            pushes("# build output\n", "comment.line"),
            "number-sign comments must be recognized"
        );
        assert!(
            pushes("!keep.log\n", "operator.negation"),
            "negation must be recognized"
        );
        assert!(
            pushes("build/**/*.tmp\n", "operator.glob"),
            "glob operators must be recognized"
        );
        assert!(
            pushes("data/[0-9].bin\n", "character-class"),
            "character classes must be recognized"
        );
        assert!(
            pushes(r"logs/\*.log", "character.escape"),
            "escaped stars must be recognized"
        );
        assert!(
            pushes("target/debug/\n", "separator.path"),
            "path separators must be recognized"
        );
        assert_eq!(comment_tokens("Git Ignore"), (Some("#"), None));
    }

    #[test]
    fn test_ztr_config_syntax_name_and_highlighting() {
        let ps = load_syntaxes(None);
        // 狀態欄顯示 ztr；高亮沿用 YAML
        assert_eq!(
            detect_syntax_in(&ps, Path::new("G:\\x\\pure-code.ztrtoml"), ""),
            "ztr"
        );
        assert_eq!(
            detect_syntax_in(&ps, Path::new("G:\\x\\PURE-CODE.ZTRTOML"), ""),
            "ztr"
        );
        assert_eq!(detect_syntax_in(&ps, Path::new("plain.toml"), ""), "YAML");
        // 舊式雙點名稱不再視為 ztr 配置檔
        assert_eq!(detect_syntax_in(&ps, Path::new("x.ztr.toml"), ""), "YAML");
        assert_eq!(find_syntax("ztr").map(|s| s.name.as_str()), Some("YAML"));
        assert_eq!(comment_tokens("ztr"), (Some("#"), None));
    }

    #[test]
    fn test_ini_theme_colors_distinguish_key_value_and_section() {
        use std::str::FromStr;
        for dark in [false, true] {
            let name = default_theme_name(dark);
            let theme = theme_by_name(name, dark);
            let ps = load_syntaxes(None);
            let color_of = |stack_text: &str| {
                let stack = syntect::parsing::ScopeStack::from_str(stack_text).unwrap();
                // 补丁规则附加在末尾且选择器最具体（得分最高），与高亮器一致取最后一个匹配项。
                theme
                    .scopes
                    .iter()
                    .rev()
                    .find(|item| {
                        item.scope
                            .selectors
                            .iter()
                            .any(|sel| sel.does_match(stack.as_slice()).is_some())
                    })
                    .and_then(|item| item.style.foreground)
            };
            let key = color_of("source.ini meta.mapping.key.ini").expect("key rule");
            let value = color_of("source.ini meta.mapping.value.ini").expect("value rule");
            let section = color_of("source.ini meta.section.ini entity.name.section.ini")
                .expect("section rule");
            let separator =
                color_of("source.ini punctuation.separator.key-value.ini").expect("separator rule");
            assert_ne!(key, value, "{name}: key and value must differ");
            assert_ne!(section, key, "{name}: section and key must differ");
            assert_ne!(separator, value, "{name}: separator and value must differ");
            // 實際高亮一整行，確認最終樣式就是補上的顏色（不被主題原有規則蓋掉）
            let highlight = |line: &str, scope_contains: &str| {
                let syntax = ps.find_syntax_by_name("INI").unwrap();
                let highlighter = Highlighter::new(theme);
                let mut state = ParseState::new(syntax);
                let ops = state.parse_line(line, &ps).unwrap();
                let mut hl = HighlightState::new(&highlighter, ScopeStack::new());
                HighlightIterator::new(&mut hl, &ops, line, &highlighter)
                    .find(|(_, text)| text.contains(scope_contains))
                    .map(|(style, _)| (style.foreground, style.font_style))
            };
            let (fg, _) = highlight("[Info]\n", "Info").expect("section text");
            assert_eq!(
                fg, section,
                "{name}: rendered section color must be the patched one"
            );
            let (_, section_style) = highlight("[Info]\n", "Info").expect("section text");
            assert!(
                section_style.contains(FontStyle::BOLD),
                "{name}: section name must be bold"
            );
            let (fg, _) = highlight("Num=1\n", "Num").expect("key text");
            assert_eq!(
                fg, key,
                "{name}: rendered key color must be the patched one"
            );
        }
    }

    #[test]
    fn test_squirrel_extension_colors_are_distinct() {
        let ps = load_syntaxes(None);
        let syntax = ps
            .find_syntax_by_name("Squirrel")
            .expect("bundled Squirrel syntax");
        for dark in [false, true] {
            let name = default_theme_name(dark);
            let theme = theme_by_name(name, dark);
            let default_fg = theme
                .settings
                .foreground
                .unwrap_or(syntect::highlighting::Color::BLACK);
            let highlight = |line: &str, needle: &str| {
                let highlighter = Highlighter::new(theme);
                let mut state = ParseState::new(syntax);
                let ops = state.parse_line(line, &ps).unwrap();
                let mut hl = HighlightState::new(&highlighter, ScopeStack::new());
                HighlightIterator::new(&mut hl, &ops, line, &highlighter)
                    .find(|(_, text)| text.contains(needle))
                    .map(|(style, _)| (style.foreground, style.font_style))
            };
            let (class_fg, class_style) =
                highlight("local c = ADOSQLCommand();\n", "ADOSQLCommand").expect("class");
            let (func_fg, _) = highlight("AttachToDB(db);\n", "AttachToDB").expect("function");
            let (const_fg, _) = highlight("local m = MB_OK;\n", "MB_OK").expect("constant");
            assert!(
                class_style.contains(FontStyle::BOLD),
                "{name}: classes must be bold"
            );
            assert_ne!(class_fg, default_fg, "{name}: class color must be themed");
            assert_ne!(func_fg, default_fg, "{name}: function color must be themed");
            assert_ne!(
                const_fg, default_fg,
                "{name}: constant color must be themed"
            );
            assert_ne!(
                class_fg, func_fg,
                "{name}: class and function colors must differ"
            );
            assert_ne!(
                func_fg, const_fg,
                "{name}: function and constant colors must differ"
            );
            assert_ne!(
                class_fg, const_fg,
                "{name}: class and constant colors must differ"
            );
        }
    }

    #[test]
    fn test_detect_syntax() {
        assert_eq!(detect_syntax(Path::new("main.rs"), ""), "Rust");
        assert_eq!(detect_syntax(Path::new("a.py"), ""), "Python");
        assert_eq!(
            detect_syntax(Path::new("script"), "#!/bin/bash"),
            "Bourne Again Shell (bash)"
        );
        assert_eq!(
            detect_syntax(Path::new("notes.unknownext"), "hello"),
            PLAIN_TEXT
        );
    }

    #[test]
    fn test_unknown_extension_with_xml_content_sniffs_as_xml() {
        let ps = load_syntaxes(None);
        // .drawio: a root element without an `<?xml` declaration
        assert_eq!(
            detect_syntax_in(
                &ps,
                Path::new("系統設計圖.drawio"),
                "<mxfile host=\"65bd71144e\">"
            ),
            "XML"
        );
        // Extension-less XML fragments, namespaces and self-closing root tags
        assert_eq!(
            detect_syntax_in(&ps, Path::new("config"), "<?xml version=\"1.0\"?>"),
            "XML"
        );
        assert_eq!(
            detect_syntax_in(&ps, Path::new("data.feed"), "<feed xmlns=\"...\">"),
            "XML"
        );
        assert_eq!(
            detect_syntax_in(&ps, Path::new("icon"), "<svg:svg xmlns:svg=\"...\">"),
            "XML"
        );
        assert_eq!(detect_syntax_in(&ps, Path::new("root"), "<root/>"), "XML");
        // Non-XML content stays plain
        assert_eq!(
            detect_syntax_in(&ps, Path::new("notes.unknownext"), "< 5 表示"),
            PLAIN_TEXT
        );
        assert_eq!(
            detect_syntax_in(&ps, Path::new("notes.unknownext"), "<List<int> 變數"),
            PLAIN_TEXT
        );
        assert_eq!(
            detect_syntax_in(&ps, Path::new("notes.unknownext"), "hello < world"),
            PLAIN_TEXT
        );
    }

    #[test]
    fn test_csproj_and_msbuild_xml_extensions_highlight_as_xml() {
        let ps = load_syntaxes(None);
        for file in [
            "App.csproj",
            "App.CSPROJ",
            "Directory.Build.props",
            "Directory.Build.targets",
            "Lib.fsproj",
            "Legacy.vbproj",
            "Native.vcxproj",
            "App.slnx",
            "Pkg.nuspec",
            "MainWindow.xaml",
            "MainWindow.axaml",
            "Strings.resx",
        ] {
            // SDK-style project files start with <Project ...> rather than <?xml ...?>
            assert_eq!(
                detect_syntax_in(&ps, Path::new(file), "<Project Sdk=\"Microsoft.NET.Sdk\">"),
                "XML",
                "{file}"
            );
        }

        let lines = vec![
            "<Project Sdk=\"Microsoft.NET.Sdk\">".to_string(),
            "  <!-- build config -->".to_string(),
            "  <PropertyGroup>".to_string(),
            "    <TargetFramework>net9.0</TargetFramework>".to_string(),
            "  </PropertyGroup>".to_string(),
            "</Project>".to_string(),
        ];
        let mut cache = SyntaxCache::default();
        let spans = cache.highlight_full(
            &lines,
            0,
            lines.len(),
            "XML",
            default_theme_name(false),
            false,
        );
        let fg = cache.default_fg();

        // Tag/attribute/string, comment, and element text lines must be highlighted beyond plain fg
        assert!(
            spans[0]
                .iter()
                .any(|s| s.color_rgb != fg && s.text.contains("Project")),
            "XML tag name must be highlighted"
        );
        assert!(
            spans[0]
                .iter()
                .any(|s| s.color_rgb != fg && s.text.contains("Microsoft.NET.Sdk")),
            "XML attribute value must be highlighted"
        );
        assert!(
            spans[1]
                .iter()
                .any(|s| s.color_rgb != fg && s.text.contains("build config")),
            "XML comment must be highlighted"
        );
        assert!(
            spans[3]
                .iter()
                .any(|s| s.color_rgb != fg && s.text.contains("TargetFramework")),
            "nested XML element tag must be highlighted"
        );
        assert_eq!(comment_tokens("XML"), (None, Some(("<!--", "-->"))));

        // Custom user syntax in syntaxes/ must still take precedence over the XML fallback
        let dir = crate::test_support::TempDir::new("custom-csproj-syntax");
        let syntaxes = dir.path().join("syntaxes");
        std::fs::create_dir_all(&syntaxes).unwrap();
        std::fs::write(
            syntaxes.join("custom-csproj.sublime-syntax"),
            "%YAML 1.2\n---\nname: Custom Csproj\nfile_extensions: [csproj]\nscope: source.custom.csproj\ncontexts:\n  main:\n    - match: '.*'\n      scope: text.plain\n",
        )
        .unwrap();
        let custom_ps = load_syntaxes(Some(dir.path()));
        assert_eq!(
            detect_syntax_in(&custom_ps, Path::new("App.csproj"), ""),
            "Custom Csproj"
        );
    }

    #[test]
    fn test_long_line_only_parses_prefix() {
        // 沒有視窗資訊（例如列印）時，超長行只解析開頭，不應 panic，且區段文字總長不超過行長
        let long = format!("let s = \"{}\";", "x".repeat(MAX_PARSE_LINE_BYTES * 2));
        let lines = vec!["fn main() {".to_string(), long, "}".to_string()];
        let mut cache = SyntaxCache::default();
        let out = cache.highlight(&lines, 0, 3, "Rust", "InspiredGitHub", false, &[]);
        assert_eq!(out.len(), 3);
        let text_chars: usize = out[1].iter().map(|s| s.text.chars().count()).sum();
        assert!(text_chars <= MAX_PARSE_LINE_BYTES, "超長行只突顯開頭");
        assert!(text_chars <= lines[1].chars().count());
    }

    #[test]
    fn test_long_line_window_parses_only_visible_region() {
        // 160 KB 單行：只解析涵蓋可見範圍的 1 KB 視窗，成本與行長無關
        let lines = vec!["let a=1;".repeat(20_000)];
        let mut cache = SyntaxCache::default();
        let vis = (100_000, 100_100);
        let out = cache.highlight(
            &lines,
            0,
            1,
            "Rust",
            "InspiredGitHub",
            false,
            &[(0, vis.0, vis.1)],
        );
        assert!(!cache.has_pending());
        let spans = &out[0];
        let parsed: usize = spans.iter().map(|s| s.text.chars().count()).sum();
        assert!(
            parsed <= WINDOW_BYTES,
            "只解析視窗（{parsed} 字元），不得解析整行"
        );
        assert!(
            spans[0].skip_chars > 0 && spans[0].skip_chars <= vis.0,
            "視窗之前的字元必須跳過"
        );
        assert!(
            spans[0].skip_chars + parsed >= vis.1,
            "視窗必須涵蓋可見範圍"
        );
        assert!(
            spans.iter().any(|s| s.color_rgb != cache.default_fg()),
            "可見範圍必須有語法著色"
        );
        // 同一視窗再要一次：直接沿用快取
        let again = cache.highlight(
            &lines,
            0,
            1,
            "Rust",
            "InspiredGitHub",
            false,
            &[(0, vis.0, vis.1)],
        );
        assert!(Rc::ptr_eq(&out[0], &again[0]), "同一視窗不應重解析");
    }

    #[test]
    fn test_long_line_window_respects_char_boundaries() {
        // 含全形字的超長行：視窗起點的 256 位元組格線會落在多位元組字元中間
        // 一長串全形字（字串或註解）：64 位元組內找不到 `;` `{` `}`，
        // 視窗起點會退回 256 位元組格線，正好落在字元中間
        let line = format!("let s = \"{}\";", "中文內容測試".repeat(4000));
        let chars = line.chars().count();
        let lines = vec![line];
        let mut cache = SyntaxCache {
            parse_budget: None,
            ..SyntaxCache::default()
        };
        for start in (0..chars).step_by(61) {
            let vis = (start, (start + 40).min(chars));
            let out = cache.highlight(
                &lines,
                0,
                1,
                "Rust",
                "InspiredGitHub",
                false,
                &[(0, vis.0, vis.1)],
            );
            let spans = &out[0];
            // 單一空區段代表「整行同色」：可見範圍一定有顏色
            let (from, to) = if spans.len() == 1 && spans[0].text.is_empty() {
                (0, usize::MAX)
            } else {
                let from = spans[0].skip_chars;
                (
                    from,
                    from + spans.iter().map(|s| s.text.chars().count()).sum::<usize>(),
                )
            };
            assert!(
                from <= vis.0,
                "視窗必須涵蓋可見起點（start={start} vis={vis:?} from={from} to={to}）"
            );
            assert!(
                to >= vis.1,
                "視窗必須涵蓋可見終點（start={start} vis={vis:?} from={from} to={to}）"
            );
        }
    }

    #[test]
    fn test_long_line_window_follows_scroll() {
        // 視窗隨可見範圍移動：行首與行尾各自只解析附近，編輯後也只重建視窗
        let mut lines = vec!["let a=1;".repeat(20_000)];
        let mut cache = SyntaxCache::default();
        let head = cache.highlight(
            &lines,
            0,
            1,
            "Rust",
            "InspiredGitHub",
            false,
            &[(0, 0, 200)],
        );
        assert_eq!(head[0][0].skip_chars, 0, "行首視窗從第 0 字元起算");
        let tail = cache.highlight(
            &lines,
            0,
            1,
            "Rust",
            "InspiredGitHub",
            false,
            &[(0, 150_000, 150_200)],
        );
        assert!(tail[0][0].skip_chars > 149_000, "行尾視窗不重解析行首");
        assert!(tail[0][0].skip_chars <= 150_000);
        lines[0].insert(150_050, 'x');
        cache.invalidate_from(0);
        let after = cache.highlight(
            &lines,
            0,
            1,
            "Rust",
            "InspiredGitHub",
            false,
            &[(0, 150_000, 150_200)],
        );
        let parsed: usize = after[0].iter().map(|s| s.text.chars().count()).sum();
        assert!(parsed <= WINDOW_BYTES, "編輯後仍只解析視窗");
        assert!(after[0][0].skip_chars > 149_000);
        assert!(!cache.has_pending());
    }

    #[test]
    fn test_plain_text_spans_are_cached_and_empty() {
        let lines = vec!["just text".to_string(), "更多文字".to_string()];
        let mut cache = SyntaxCache::default();
        let first = cache.highlight(&lines, 0, 2, PLAIN_TEXT, "InspiredGitHub", false, &[]);
        assert_eq!(first.len(), 2);
        for line in &first {
            assert_eq!(line.len(), 1);
            assert!(line[0].text.is_empty(), "純文字以空白區段代表整行前景色");
        }
        // 第二次呼叫走快取，結果一致
        let again = cache.highlight(&lines, 0, 2, PLAIN_TEXT, "InspiredGitHub", false, &[]);
        assert_eq!(first, again);
    }

    #[test]
    fn test_multiline_comment_state_carries_across_lines() {
        let lines: Vec<String> = ["/* start", "still comment", "*/ fn main() {}"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let mut cache = SyntaxCache::default();
        // 只請求第 2 行，也必須知道它位於註解內（與從頭突顯的結果一致）
        let only_second = drain(&mut cache, &lines, 1, 1);
        let mut fresh = SyntaxCache::default();
        let all = drain(&mut fresh, &lines, 0, 3);
        assert_eq!(only_second[0], all[1]);
        // 註解顏色應不同於一般程式碼 fn 關鍵字
        assert_ne!(all[1][0].color_rgb, all[2].last().unwrap().color_rgb);
    }

    #[test]
    fn test_line_insert_and_delete_keeps_colors_aligned() {
        let mut lines: Vec<String> = (0..80)
            .map(|i| {
                if i % 2 == 0 {
                    format!("// c{i}")
                } else {
                    format!("let v{i} = {i};")
                }
            })
            .collect();
        let mut cache = SyntaxCache::default();
        drain(&mut cache, &lines, 0, lines.len());
        lines.insert(5, String::new());
        cache.lines_replaced(5, 0, 1);
        assert_eq!(
            drain(&mut cache, &lines, 0, lines.len()),
            drain(&mut SyntaxCache::default(), &lines, 0, lines.len())
        );
        lines.drain(10..12);
        cache.lines_replaced(10, 2, 0);
        assert_eq!(
            drain(&mut cache, &lines, 0, lines.len()),
            drain(&mut SyntaxCache::default(), &lines, 0, lines.len())
        );
    }

    #[test]
    fn test_line_insert_before_pending_frontier() {
        let mut lines: Vec<String> = (0..80).map(|i| format!("let v{i} = {i};")).collect();
        let mut cache = SyntaxCache {
            parse_budget: Some(Duration::ZERO),
            ..Default::default()
        };
        for _ in 0..8 {
            cache.highlight(&lines, 0, lines.len(), "Rust", "InspiredGitHub", false, &[]);
        }
        assert!(cache.has_pending());
        lines.insert(2, "/*".into());
        cache.lines_replaced(2, 0, 1);
        lines.insert(40, "*/".into());
        cache.lines_replaced(40, 0, 1);
        assert_eq!(
            drain(&mut cache, &lines, 12, lines.len() - 12),
            drain(&mut SyntaxCache::default(), &lines, 12, lines.len() - 12)
        );
    }

    #[test]
    fn test_invalidate_after_edit() {
        let mut lines: Vec<String> = vec!["let a = 1;".into(), "let b = 2;".into()];
        let mut cache = SyntaxCache::default();
        cache.highlight(&lines, 0, 2, "Rust", "InspiredGitHub", false, &[]);
        lines[1] = "// comment".into();
        cache.invalidate_from(1);
        let out = cache.highlight(&lines, 1, 1, "Rust", "InspiredGitHub", false, &[]);
        let text: String = out[0].iter().map(|s| s.text.as_str()).collect();
        assert_eq!(text, "// comment");
        assert_eq!(out[0][0].color_rgb, out[0].last().unwrap().color_rgb);
    }

    #[test]
    fn test_edit_converges_and_reuses_following_cache() {
        // 編輯不影響後續行狀態時，重解析到下一個檢查點即收斂，後續行沿用原快取（Rc 同源）
        // 行長 ≥ CHECKPOINT_MIN_BYTES：每行後都有檢查點，收斂即時發生
        let pad = "x".repeat(4096);
        let mut lines: Vec<String> = (0..6)
            .map(|i| format!("let v{i} = {i}; // {pad}"))
            .collect();
        let mut cache = SyntaxCache::default();
        let before = drain(&mut cache, &lines, 0, 6);
        lines[1].push('x');
        cache.invalidate_from(1);
        let after = drain(&mut cache, &lines, 1, 5);
        assert_eq!(after.len(), 5);
        let text: String = after[0].iter().map(|s| s.text.as_str()).collect();
        assert_eq!(text, lines[1], "編輯的行必須重建");
        assert!(
            Rc::ptr_eq(&before[2], &after[1]),
            "收斂後第 2 行必須沿用原快取"
        );
        assert!(
            Rc::ptr_eq(&before[5], &after[4]),
            "收斂後第 5 行必須沿用原快取"
        );
        assert_eq!(cache.dirty_from, None);
    }

    #[test]
    fn test_diverging_edit_rehighlights_following_lines() {
        // 在第 1 行打開區塊註解：後續行狀態分歧，必須重解析且顏色改變
        let pad = "x".repeat(4096);
        let mut lines: Vec<String> = (0..6)
            .map(|i| format!("let v{i} = {i}; // {pad}"))
            .collect();
        let mut cache = SyntaxCache::default();
        let before = drain(&mut cache, &lines, 0, 6);
        lines[1] = format!("/* let v1 // {pad}");
        cache.invalidate_from(1);
        let after = drain(&mut cache, &lines, 1, 5);
        assert!(
            !Rc::ptr_eq(&before[2], &after[1]),
            "註解狀態分歧，第 2 行必須重解析"
        );
        assert_ne!(
            before[2][0].color_rgb,
            after[1].last().unwrap().color_rgb,
            "第 2 行應變為註解色"
        );
        assert!(
            !Rc::ptr_eq(&before[3], &after[2]),
            "註解持續到結尾前都應重解析"
        );
        // 收斂後與從頭重算的結果一致
        let mut fresh = SyntaxCache::default();
        let all = drain(&mut fresh, &lines, 0, 6);
        for i in 0..5 {
            assert_eq!(after[i], all[i + 1]);
        }
    }

    #[test]
    fn test_time_sliced_highlight_fills_progressively() {
        // 預算歸零：每幀只解析一行，未完成的行先以前景色暫替，最終結果與一次算完一致
        let pad = "x".repeat(4096);
        let lines: Vec<String> = (0..6)
            .map(|i| format!("let v{i} = {i}; // {pad}"))
            .collect();
        let mut cache = SyntaxCache {
            parse_budget: Some(Duration::ZERO),
            ..Default::default()
        };
        let mut frames = 0;
        let last = loop {
            assert!(frames < 20, "分時解析必須在有限幀內完成");
            let out = cache.highlight(&lines, 0, 6, "Rust", "InspiredGitHub", false, &[]);
            frames += 1;
            assert_eq!(out.len(), 6);
            if !cache.has_pending() {
                break out;
            }
        };
        let mut fresh = SyntaxCache::default();
        let all = drain(&mut fresh, &lines, 0, 6);
        for i in 0..6 {
            assert_eq!(last[i], all[i], "分時完成後應與一次算完一致");
        }
        assert!(frames > 1, "零預算必須分多幀");
    }

    #[test]
    fn test_diverging_edit_below_viewport_rebuilds_stale_lines() {
        // 編輯行在可視範圍之前且狀態分歧（未關閉的區塊註解）：可視範圍的行必須全部重解析
        let pad = "x".repeat(4096);
        let mut lines: Vec<String> = (0..8)
            .map(|i| format!("let v{i} = {i}; // {pad}"))
            .collect();
        let mut cache = SyntaxCache::default();
        let before = drain(&mut cache, &lines, 0, 8);
        lines[1] = format!("/* let v1 // {pad}");
        cache.invalidate_from(1);
        let after = drain(&mut cache, &lines, 4, 4);
        assert_eq!(after.len(), 4);
        for i in 0..4 {
            assert!(
                !Rc::ptr_eq(&before[4 + i], &after[i]),
                "註解分歧，第 {} 行必須重解析",
                4 + i
            );
        }
        // 與從頭重算的結果一致
        let mut fresh = SyntaxCache::default();
        let all = drain(&mut fresh, &lines, 0, 8);
        for i in 0..4 {
            assert_eq!(after[i], all[4 + i]);
        }
    }

    #[test]
    fn test_syntax_names_contains_common_languages() {
        let names = syntax_names();
        assert_eq!(names[0], PLAIN_TEXT);
        for n in ["Rust", "Python", "C++", "JavaScript", "HTML"] {
            assert!(names.iter().any(|x| x == n), "{n}");
        }
    }
}
