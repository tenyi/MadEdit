//! 使用者設定（對應原版「選項」對話框與 MadEdit.cfg），以 JSON 存於系統設定目錄

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::favorites::FavoriteGroup;
use super::search::RegexFlavor;

/// 查找／取代的範圍（仿 UltraEdit：當前文件、選定文字、所有打開文件）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SearchScope {
    #[default]
    CurrentFile,
    Selection,
    AllOpenFiles,
}

/// 自動換行模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum WrapMode {
    #[default]
    NoWrap,
    ByWindow,
    ByColumn,
}

/// 開檔時的檢視模式
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum OpenViewMode {
    /// 依檔案內容自動判斷（二進位檔以十六進位開啟）
    #[default]
    Auto,
    Text,
    Column,
    Hex,
}

/// Release channel used by the built-in online updater.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UpdateChannel {
    /// Stable releases only (skips prereleases).
    #[default]
    #[serde(rename = "stable")]
    Stable,
    /// Stable and pre-release builds (picks the highest semver release).
    #[serde(rename = "prerelease")]
    Prerelease,
}

/// 深淺色主題
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// Toolbar icon set selectable in Options > Appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ToolbarIconTheme {
    #[default]
    #[serde(rename = "aqua")]
    Aqua,
    #[serde(rename = "enamel")]
    Enamel,
    #[serde(rename = "aluminum")]
    Aluminum,
    #[serde(rename = "classic")]
    Classic,
}

impl ToolbarIconTheme {
    pub const ALL: [Self; 4] = [Self::Aqua, Self::Enamel, Self::Aluminum, Self::Classic];
}

/// Toolbar icon display size selectable in Options > Appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum ToolbarIconSize {
    #[serde(rename = "small")]
    Small,
    #[default]
    #[serde(rename = "medium")]
    Medium,
    #[serde(rename = "large")]
    Large,
    #[serde(rename = "extra_large")]
    ExtraLarge,
}

impl ToolbarIconSize {
    #[cfg(test)]
    pub const ALL: [Self; 4] = [Self::Small, Self::Medium, Self::Large, Self::ExtraLarge];

    /// Logical icon edge length in egui points.
    pub const fn px(self) -> f32 {
        match self {
            Self::Small => 16.0,
            Self::Medium => 20.0,
            Self::Large => 24.0,
            Self::ExtraLarge => 32.0,
        }
    }
}

/// Application icon selectable in Options > Appearance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum AppIconTheme {
    #[default]
    #[serde(rename = "stationery")]
    Stationery,
    #[serde(rename = "mad_teeth")]
    MadTeeth,
    #[serde(rename = "instrument")]
    Instrument,
    #[serde(rename = "classic")]
    Classic,
}

impl AppIconTheme {
    pub const ALL: [Self; 4] = [
        Self::Stationery,
        Self::MadTeeth,
        Self::Instrument,
        Self::Classic,
    ];
}

/// Graphics backend used at startup; takes effect after a restart. Variant names are the
/// persisted names in settings.json. `Auto` prefers DirectX 12 with an OpenGL fallback on
/// Windows and uses the platform default elsewhere.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GraphicsBackend {
    #[default]
    #[serde(rename = "auto", alias = "directx")]
    Auto,
    #[serde(rename = "vulkan")]
    Vulkan,
    #[serde(rename = "opengl")]
    OpenGL,
}

/// Which GPU wgpu prefers at startup; takes effect after a restart. "System" takes the
/// adapter the OS treats as this app's default, normally the one driving the display.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum GpuPreference {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "power_saving")]
    PowerSaving,
    #[serde(rename = "high_performance")]
    HighPerformance,
}

/// 介面語言。`System` 跟隨作業系統；其餘為固定語言。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum UiLanguage {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "zh-TW")]
    ZhTw,
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "ja")]
    Ja,
    #[serde(rename = "ko")]
    Ko,
    #[serde(rename = "de")]
    De,
    #[serde(rename = "es")]
    Es,
    #[serde(rename = "fr")]
    Fr,
    #[serde(rename = "it")]
    It,
    #[serde(rename = "pt")]
    Pt,
}

impl UiLanguage {
    pub const ALL: [UiLanguage; 11] = [
        UiLanguage::System,
        UiLanguage::En,
        UiLanguage::ZhTw,
        UiLanguage::ZhCn,
        UiLanguage::Ja,
        UiLanguage::Ko,
        UiLanguage::De,
        UiLanguage::Es,
        UiLanguage::Fr,
        UiLanguage::It,
        UiLanguage::Pt,
    ];

    /// 語言在選單中的名稱。除「跟隨系統」外一律用該語言自己的寫法，方便在看不懂目前介面時切換。
    pub fn native_name(self) -> &'static str {
        match self {
            UiLanguage::System => "System",
            UiLanguage::En => "English",
            UiLanguage::ZhTw => "繁體中文",
            UiLanguage::ZhCn => "简体中文",
            UiLanguage::Ja => "日本語",
            UiLanguage::Ko => "한국어",
            UiLanguage::De => "Deutsch",
            UiLanguage::Es => "Español",
            UiLanguage::Fr => "Français",
            UiLanguage::It => "Italiano",
            UiLanguage::Pt => "Português",
        }
    }
}

/// 工作階段中的一個檔案（啟動時重新開啟）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionFile {
    pub path: PathBuf,
    pub line: usize,
    pub col: usize,
}

/// 排序選項
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
#[derive(Default)]
pub struct SortOptions {
    pub descending: bool,
    pub case_sensitive: bool,
    pub numeric: bool,
    pub remove_duplicates: bool,
}

/// 全形／半形轉換選項
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct WidthOptions {
    pub letters: bool,
    pub digits: bool,
    pub symbols: bool,
    pub space: bool,
    pub katakana: bool,
}

impl Default for WidthOptions {
    fn default() -> Self {
        Self {
            letters: true,
            digits: true,
            symbols: true,
            space: true,
            katakana: true,
        }
    }
}

/// 插入遞增數字選項
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct NumberOptions {
    pub initial: i64,
    pub step: i64,
    pub total: usize,
    /// 0 十進位、1 十六進位、2 八進位、3 二進位
    pub format: u8,
    pub uppercase_hex: bool,
    pub align_left: bool,
    pub zero_pad: bool,
    pub prefix: String,
    pub postfix: String,
}

impl Default for NumberOptions {
    fn default() -> Self {
        Self {
            initial: 1,
            step: 1,
            total: 10,
            format: 0,
            uppercase_hex: true,
            align_left: false,
            zero_pad: false,
            prefix: String::new(),
            postfix: String::new(),
        }
    }
}

/// 列印（輸出 HTML 後交給瀏覽器列印）選項
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct PrintOptions {
    pub syntax_colors: bool,
    pub line_numbers: bool,
    pub bookmarks: bool,
    pub end_of_line: bool,
    pub tab_chars: bool,
    pub space_chars: bool,
    pub header: bool,
    pub header_left: String,
    pub header_center: String,
    pub header_right: String,
    pub footer: bool,
    pub footer_left: String,
    pub footer_center: String,
    pub footer_right: String,
    /// 十六進位模式列印位移標頭：0 無、1 僅第一頁、2 每頁
    pub hex_offset_header: u8,
}

impl Default for PrintOptions {
    fn default() -> Self {
        Self {
            syntax_colors: true,
            line_numbers: true,
            bookmarks: false,
            end_of_line: false,
            tab_chars: false,
            space_chars: false,
            header: true,
            header_left: "%f".into(),
            header_center: String::new(),
            header_right: "%n/%s".into(),
            footer: true,
            footer_left: String::new(),
            footer_center: "%d %t".into(),
            footer_right: String::new(),
            hex_offset_header: 1,
        }
    }
}

/// 在多個檔案中尋找的設定
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FindInFilesOptions {
    pub directory: String,
    pub file_filter: String,
    pub exclude_filter: String,
    pub subdirectories: bool,
    /// 只在已開啟的檔案中搜尋
    pub opened_files_only: bool,
}

impl Default for FindInFilesOptions {
    fn default() -> Self {
        Self {
            directory: String::new(),
            file_filter: "*".into(),
            exclude_filter: String::new(),
            subdirectories: true,
            opened_files_only: false,
        }
    }
}

/// 資源管理器頁籤狀態（跨階段記住位置與外觀）
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExplorerOptions {
    /// ▣ 分欄模式（樹下方顯示所選資料夾內容列表）
    pub split: bool,
    /// 上半部樹佔分欄高度的比例（拖拽分隔條後記住）
    pub ratio: f32,
    /// 生效中的檔名篩選詞（按「>」或 Enter 後的值）
    pub filter: String,
    /// 目前選中的資料夾
    pub selected: Option<String>,
    /// 展開中的資料夾（絕對路徑清單）
    pub expanded: Vec<String>,
    /// 分欄列表排序欄：0=名稱 1=修改日期 2=類型 3=大小
    pub sort_column: u8,
    /// 分欄列表是否降冪
    pub sort_descending: bool,
    /// 分欄列表欄寬 [名稱, 修改日期, 類型, 大小]；名稱 0 = 依內容自動
    pub col_widths: Vec<f32>,
}

impl Default for ExplorerOptions {
    fn default() -> Self {
        Self {
            split: false,
            ratio: 0.5,
            filter: String::new(),
            selected: None,
            expanded: Vec::new(),
            sort_column: 0,
            sort_descending: false,
            col_widths: Vec::new(),
        }
    }
}

/// Per-appearance interface colors. Omitted overrides inherit the preset's colors.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ThemeColors {
    #[serde(
        rename = "panel_background",
        alias = "panel",
        skip_serializing_if = "Option::is_none"
    )]
    pub panel: Option<[u8; 3]>,
    #[serde(
        rename = "window_background",
        alias = "window",
        skip_serializing_if = "Option::is_none"
    )]
    pub window: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<[u8; 3]>,
    #[serde(
        rename = "selection_background",
        alias = "selection",
        skip_serializing_if = "Option::is_none"
    )]
    pub selection: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub border: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_background: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_background_alt: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub view_text: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_hover: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_pressed: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub control_text: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub focus_outline: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hover_outline: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_selected: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text_dim: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub warning: Option<[u8; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub danger: Option<[u8; 3]>,
}

impl ThemeColors {
    pub fn with_overrides(self, overrides: Self) -> Self {
        Self {
            panel: overrides.panel.or(self.panel),
            window: overrides.window.or(self.window),
            text: overrides.text.or(self.text),
            selection: overrides.selection.or(self.selection),
            border: overrides.border.or(self.border),
            view_background: overrides.view_background.or(self.view_background),
            view_background_alt: overrides.view_background_alt.or(self.view_background_alt),
            view_text: overrides.view_text.or(self.view_text),
            control: overrides.control.or(self.control),
            control_hover: overrides.control_hover.or(self.control_hover),
            control_pressed: overrides.control_pressed.or(self.control_pressed),
            control_text: overrides.control_text.or(self.control_text),
            focus_outline: overrides.focus_outline.or(self.focus_outline),
            hover_outline: overrides.hover_outline.or(self.hover_outline),
            text_selected: overrides.text_selected.or(self.text_selected),
            text_dim: overrides.text_dim.or(self.text_dim),
            link: overrides.link.or(self.link),
            warning: overrides.warning.or(self.warning),
            danger: overrides.danger.or(self.danger),
        }
    }

    /// The full interface palette stored before independent theme overrides.
    fn legacy_palette(self) -> [Option<[u8; 3]>; 5] {
        [
            self.panel,
            self.window,
            self.text,
            self.selection,
            self.border,
        ]
    }

    fn without_defaults(self, base: Self) -> Self {
        Self {
            panel: self.panel.filter(|&color| Some(color) != base.panel),
            window: self.window.filter(|&color| Some(color) != base.window),
            text: self.text.filter(|&color| Some(color) != base.text),
            selection: self
                .selection
                .filter(|&color| Some(color) != base.selection),
            border: self.border.filter(|&color| Some(color) != base.border),
            view_background: self
                .view_background
                .filter(|&color| Some(color) != base.view_background),
            view_background_alt: self
                .view_background_alt
                .filter(|&color| Some(color) != base.view_background_alt),
            view_text: self
                .view_text
                .filter(|&color| Some(color) != base.view_text),
            control: self.control.filter(|&color| Some(color) != base.control),
            control_hover: self
                .control_hover
                .filter(|&color| Some(color) != base.control_hover),
            control_pressed: self
                .control_pressed
                .filter(|&color| Some(color) != base.control_pressed),
            control_text: self
                .control_text
                .filter(|&color| Some(color) != base.control_text),
            focus_outline: self
                .focus_outline
                .filter(|&color| Some(color) != base.focus_outline),
            hover_outline: self
                .hover_outline
                .filter(|&color| Some(color) != base.hover_outline),
            text_selected: self
                .text_selected
                .filter(|&color| Some(color) != base.text_selected),
            text_dim: self.text_dim.filter(|&color| Some(color) != base.text_dim),
            link: self.link.filter(|&color| Some(color) != base.link),
            warning: self.warning.filter(|&color| Some(color) != base.warning),
            danger: self.danger.filter(|&color| Some(color) != base.danger),
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThemePreset {
    #[serde(rename = "$schema")]
    _schema: Option<String>,
    pub name: String,
    pub light: ThemeColors,
    pub dark: ThemeColors,
    pub syntax: PresetSyntaxPair,
}

#[derive(Deserialize)]
pub struct PresetSyntaxPair {
    pub light: PresetSyntax,
    pub dark: PresetSyntax,
}

#[derive(Deserialize)]
pub struct PresetSyntax {
    pub foreground: [u8; 3],
    pub background: [u8; 3],
    pub tokens: std::collections::BTreeMap<String, [u8; 3]>,
}

impl ThemePreset {
    pub fn syntax_name(&self, dark: bool) -> String {
        format!("{} ({})", self.name, if dark { "Dark" } else { "Light" })
    }
}

pub fn theme_presets() -> &'static [ThemePreset] {
    static PRESETS: std::sync::OnceLock<Vec<ThemePreset>> = std::sync::OnceLock::new();
    PRESETS.get_or_init(|| {
        [
            include_str!("../../assets/themes/paper.json"),
            include_str!("../../assets/themes/slate.json"),
            include_str!("../../assets/themes/ocean.json"),
            include_str!("../../assets/themes/lavender.json"),
            include_str!("../../assets/themes/dracula.json"),
            include_str!("../../assets/themes/colorblind-blue-orange.json"),
            include_str!("../../assets/themes/breeze.json"),
            include_str!("../../assets/themes/breeze-classic.json"),
            include_str!("../../assets/themes/catppuccin-frappe.json"),
            include_str!("../../assets/themes/catppuccin-macchiato.json"),
            include_str!("../../assets/themes/catppuccin-mocha.json"),
            include_str!("../../assets/themes/eldritch-abyss.json"),
            include_str!("../../assets/themes/eldritch-cthulhu.json"),
            include_str!("../../assets/themes/github.json"),
            include_str!("../../assets/themes/gruvbox.json"),
            include_str!("../../assets/themes/nord.json"),
            include_str!("../../assets/themes/one.json"),
            include_str!("../../assets/themes/oxygen.json"),
            include_str!("../../assets/themes/oxygen-cold.json"),
            include_str!("../../assets/themes/solarized.json"),
            include_str!("../../assets/themes/solarized-bordered.json"),
            include_str!("../../assets/themes/colorblind-teal-rose.json"),
            include_str!("../../assets/themes/tokyo-night.json"),
            include_str!("../../assets/themes/tokyo-night-storm.json"),
            include_str!("../../assets/themes/yinkie.json"),
            include_str!("../../assets/themes/zion.json"),
        ]
        .into_iter()
        .map(|json| serde_json::from_str(json).expect("valid bundled theme preset"))
        .collect()
    })
}

pub fn theme_preset(name: &str) -> Option<&'static ThemePreset> {
    if name.is_empty() {
        return None;
    }
    theme_presets().iter().find(|preset| preset.name == name)
}

pub const DEFAULT_EDITOR_FONT_SIZE: f32 = 16.0;
pub const DEFAULT_UI_FONT_SIZE: f32 = 13.0;

/// 全部設定
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub auto_check_updates: bool,
    pub update_channel: UpdateChannel,
    pub last_update_check: u64,
    pub skipped_update: String,
    // ── 檢視 ──
    /// 編輯區字型（空字串表示自動挑選）
    pub font_family: String,
    pub font_size: f32,
    /// 介面字型（選單、對話框、分頁等；空字串表示自動）。
    /// 不影響編輯區與「執行輸出」面板，兩者固定使用編輯區字型
    pub ui_font_family: String,
    /// Interface body text size in points. Other UI text styles scale with it.
    pub ui_font_size: f32,
    /// 「執行輸出」面板的「輸出到檔案（result.log）」勾選狀態（跨階段記住，重開程式沿用）
    pub output_log_to_file: bool,
    /// 「執行輸出」面板是否顯示（檢視 → 運行輸出）：記住使用者最後的顯示/隱藏狀態
    pub show_script_output: bool,
    /// 開啟檔案時自動顯示預覽（預設關閉，於「工具 → 選項」設定）：開啟時，
    /// 打開檔案依副檔名自動分發到 Markdown／HTML／圖形（SVG、點陣圖片）預覽
    pub auto_preview: bool,
    /// 等寬模式：每個字元依固定格子寬度排列（關閉時依字型實際字寬排列）
    pub fixed_width: bool,
    pub tab_size: usize,
    pub indent_size: usize,
    /// 行距百分比（100–250）
    pub line_spacing: u32,
    pub wrap_mode: WrapMode,
    pub wrap_column: usize,
    pub show_line_numbers: bool,
    pub show_bookmarks: bool,
    /// 代碼折疊：左側 gutter 顯示折疊三角，支援折疊/展開大括號區塊
    pub code_folding: bool,
    pub show_col_hint: bool,
    pub col_hint_position: usize,
    pub show_ruler: bool,
    pub show_eol: bool,
    /// Tools > Compare Files: changes of blank lines only are not differences
    pub compare_ignore_blank_lines: bool,
    /// Tools > Compare Files: upper and lower case compare equal
    pub compare_ignore_case: bool,
    /// Tools > Compare Files: spaces and tabs are not compared
    pub compare_ignore_whitespace: bool,
    /// Tools > Compare Files: line terminator styles (CRLF, LF, CR) compare equal
    pub compare_ignore_eol: bool,
    pub show_tab: bool,
    pub show_space: bool,
    pub mark_active_line: bool,
    pub mark_brace_pair: bool,
    pub right_to_left: bool,
    pub typewriter_mode: bool,
    pub spell_check: bool,
    pub spell_language: String,
    pub theme: ThemeChoice,
    /// Bundled interface and syntax preset. An empty name selects MadEdit's defaults.
    pub theme_preset: String,
    /// Toolbar icon set (3D skeuomorphic presets or classic pixel art).
    pub toolbar_icon_theme: ToolbarIconTheme,
    /// Toolbar icon size (Small 16 / Medium 20 / Large 24 / Extra Large 32 pt).
    pub toolbar_icon_size: ToolbarIconSize,
    /// Enabled toolbar item IDs; `None` shows the default full toolbar.
    #[serde(default)]
    pub toolbar_items: Option<Vec<String>>,
    /// Runtime application icon (window/taskbar/Dock and About dialog).
    pub app_icon_theme: AppIconTheme,
    pub use_plasma_colors: bool,
    pub theme_colors_light: ThemeColors,
    pub theme_colors_dark: ThemeColors,
    /// 介面語言；預設跟隨作業系統
    pub ui_language: UiLanguage,
    pub show_toolbar: bool,
    pub show_menubar: bool,
    pub show_statusbar: bool,
    pub always_on_top: bool,

    // ── 收藏 ──
    /// 收藏群組；每個群組可放多個檔案，面板可一次開啟整組
    pub favorites: Vec<FavoriteGroup>,
    /// 面板上的檔案只顯示檔名，不顯示完整路徑
    pub favorites_show_names_only: bool,
    /// 「最近開啟的檔案」區塊是否展開
    pub favorites_recent_expanded: bool,
    /// 左側「文件視圖」面板是否顯示（檢視 → 文件視圖）
    pub show_file_view: bool,
    /// 文件視圖面板寬度（使用者拖曳分隔線後記住）
    pub file_view_width: f32,
    /// 資源管理器頁籤狀態（分欄、篩選、選中位置與展開節點，跨階段記住）
    pub explorer: ExplorerOptions,

    // ── 一般 ──
    /// 新文件與「強制使用預設編碼」採用的編碼
    pub default_encoding: String,
    /// 內容不是合法 UTF-8 時優先嘗試的編碼
    pub fallback_encoding: String,
    pub enforce_default_encoding: bool,
    /// 超過此大小（MB）的檔案只以十六進位模式開啟
    pub max_text_file_mb: u64,
    /// Graphics backend for the next start; `Auto` prefers DirectX 12 (with OpenGL fallback) on Windows and the platform default elsewhere
    pub graphics_backend: GraphicsBackend,
    /// GPU preference for the next start; "System" takes the OS default adapter, normally the one driving the display
    pub gpu_preference: GpuPreference,
    /// Windows-only software (CPU/WARP) rendering fallback for the next start; ignored outside Windows
    pub graphics_software_fallback: bool,
    pub open_view_mode: OpenViewMode,
    pub max_search_result_chars: usize,
    pub reload_files_on_startup: bool,
    pub restore_caret_position: bool,
    /// 檔案被其他程式修改時，沒有未儲存修改的文件直接重新載入（關閉時只顯示提示）
    pub auto_reload_external: bool,
    pub auto_save: bool,
    pub auto_save_minutes: u32,
    pub auto_backup: bool,
    pub purge_history_on_exit: bool,

    // ── 編輯 ──
    pub date_time_format: String,
    pub insert_spaces_for_tab: bool,
    pub auto_indent: bool,
    pub auto_complete_pair: bool,
    /// 自動補全成對字元時，若有選取則以成對字元包住選取內容（否則取代選取）
    pub wrap_selection_with_pair: bool,
    pub auto_copy_mouse_selection: bool,
    pub middle_click_paste: bool,
    pub auto_fill_column_paste: bool,
    pub double_click_highlight: bool,

    // ── 新文件 ──
    pub new_doc_encoding: String,
    pub new_doc_bom: bool,
    /// "CRLF" / "LF" / "CR"
    pub new_doc_newline: String,
    pub new_doc_syntax: String,

    // ── 其他 ──
    pub print: PrintOptions,
    pub sort: SortOptions,
    pub width: WidthOptions,
    pub numbers: NumberOptions,
    pub find_in_files: FindInFilesOptions,
    /// 快捷鍵覆寫：命令識別碼 → 按鍵清單（如 "Ctrl+Shift+K"）
    pub key_bindings: HashMap<String, Vec<String>>,
    pub astyle_options: String,
    pub search_match_case: bool,
    pub search_whole_word: bool,
    pub search_regex: bool,
    /// 正規表達式方言（Unix / Perl / UltraEdit）；只在 search_regex 開啟時有意義
    pub search_regex_flavor: RegexFlavor,
    /// 查找／取代範圍：當前文件、選定文字、所有打開文件
    pub search_scope: SearchScope,
    /// 查找「過濾行」：把不匹配（Show）或匹配（Hide）的行摺疊隱藏
    pub find_filter_lines: bool,
    /// 過濾方向：true＝只顯示匹配行（Hide 不匹配行），false＝只隱藏匹配行
    pub find_filter_show: bool,
    pub search_wrap_around: bool,
    /// 查找／取代浮窗上次的位置（右上角錨點）；拖動結束或關閉時更新
    pub find_window_pos: Option<(f32, f32)>,

    // ── 歷史 ──
    pub recent_files: Vec<PathBuf>,
    pub recent_finds: Vec<String>,
    pub recent_replaces: Vec<String>,
    pub recent_dirs: Vec<String>,
    pub session_files: Vec<SessionFile>,
    pub session_active: usize,
    /// 各檔案上次的游標位置
    pub caret_positions: HashMap<String, (usize, usize)>,
    pub window_size: Option<(f32, f32)>,
    pub personal_dictionary: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            auto_check_updates: true,
            update_channel: UpdateChannel::Stable,
            last_update_check: 0,
            skipped_update: String::new(),
            font_family: String::new(),
            font_size: DEFAULT_EDITOR_FONT_SIZE,
            ui_font_family: String::new(),
            ui_font_size: DEFAULT_UI_FONT_SIZE,
            output_log_to_file: false,
            show_script_output: false,
            auto_preview: false,
            fixed_width: false,
            tab_size: 4,
            indent_size: 4,
            line_spacing: 100,
            wrap_mode: WrapMode::NoWrap,
            wrap_column: 80,
            show_line_numbers: true,
            show_bookmarks: true,
            code_folding: false,
            show_col_hint: false,
            col_hint_position: 80,
            show_ruler: true,
            show_eol: false,
            compare_ignore_blank_lines: false,
            compare_ignore_case: false,
            compare_ignore_whitespace: false,
            compare_ignore_eol: true,
            show_tab: false,
            show_space: false,
            mark_active_line: true,
            mark_brace_pair: true,
            right_to_left: false,
            typewriter_mode: false,
            spell_check: false,
            spell_language: "en_US".into(),
            theme: ThemeChoice::System,
            theme_preset: String::new(),
            toolbar_icon_theme: ToolbarIconTheme::default(),
            toolbar_icon_size: ToolbarIconSize::default(),
            toolbar_items: None,
            app_icon_theme: AppIconTheme::default(),
            use_plasma_colors: false,
            theme_colors_light: ThemeColors::default(),
            theme_colors_dark: ThemeColors::default(),
            ui_language: UiLanguage::System,
            show_toolbar: true,
            show_menubar: true,
            show_statusbar: true,
            always_on_top: false,

            favorites: Vec::new(),
            favorites_show_names_only: true,
            favorites_recent_expanded: false,
            // 預設關閉：面板是新的工作區，從「檢視 → 文件視圖」開啟
            show_file_view: false,
            file_view_width: 240.0,
            explorer: ExplorerOptions::default(),

            default_encoding: "UTF-8".into(),
            fallback_encoding: "Big5".into(),
            enforce_default_encoding: false,
            max_text_file_mb: 100,
            graphics_backend: GraphicsBackend::Auto,
            gpu_preference: GpuPreference::System,
            graphics_software_fallback: false,
            open_view_mode: OpenViewMode::Auto,
            max_search_result_chars: 100,
            reload_files_on_startup: true,
            restore_caret_position: true,
            auto_reload_external: false,
            auto_save: false,
            auto_save_minutes: 10,
            auto_backup: false,
            purge_history_on_exit: false,

            date_time_format: "%Y-%m-%d %H:%M:%S".into(),
            insert_spaces_for_tab: false,
            auto_indent: true,
            auto_complete_pair: false,
            wrap_selection_with_pair: true,
            auto_copy_mouse_selection: false,
            middle_click_paste: cfg!(target_os = "linux"),
            auto_fill_column_paste: true,
            double_click_highlight: true,

            new_doc_encoding: "UTF-8".into(),
            new_doc_bom: false,
            new_doc_newline: if cfg!(windows) {
                "CRLF".into()
            } else {
                "LF".into()
            },
            new_doc_syntax: "Plain Text".into(),

            print: PrintOptions::default(),
            sort: SortOptions::default(),
            width: WidthOptions::default(),
            numbers: NumberOptions::default(),
            find_in_files: FindInFilesOptions::default(),
            key_bindings: HashMap::new(),
            astyle_options: "--style=allman --indent=spaces=4".into(),
            search_match_case: false,
            search_whole_word: false,
            search_regex: false,
            search_wrap_around: true,
            search_scope: SearchScope::default(),
            find_filter_lines: false,
            find_filter_show: true,
            search_regex_flavor: RegexFlavor::default(),
            find_window_pos: None,

            recent_files: Vec::new(),
            recent_finds: Vec::new(),
            recent_replaces: Vec::new(),
            recent_dirs: Vec::new(),
            session_files: Vec::new(),
            session_active: 0,
            caret_positions: HashMap::new(),
            window_size: None,
            personal_dictionary: Vec::new(),
        }
    }
}

/// 歷史清單上限
const MAX_RECENT: usize = 20;

/// `path` without a `\\?\` verbatim prefix, unless that would name a different file: Windows
/// normalizes plain paths, dropping a trailing dot or space from a name and reading reserved
/// names (CON, NUL, COM1, …, with any extension) as devices. Such paths keep the prefix, which
/// is only hidden where they are shown (`display_path`).
fn plain_if_same(path: PathBuf) -> PathBuf {
    let plain = super::favorites::clean_path(path.clone());
    if plain == path {
        return path;
    }
    let safe = plain.components().all(|c| match c {
        std::path::Component::Normal(name) => {
            let name = name.to_string_lossy();
            let stem = name
                .split('.')
                .next()
                .unwrap_or("")
                .trim_end()
                .to_ascii_uppercase();
            let reserved = matches!(
                stem.as_str(),
                "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
            ) || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                && stem.len() == 4
                && stem.as_bytes()[3].is_ascii_digit()
                && stem.as_bytes()[3] != b'0')
                || ((stem.starts_with("COM") || stem.starts_with("LPT"))
                    && ["¹", "²", "³"].iter().any(|d| stem[3..] == **d));
            !reserved && !name.ends_with('.') && !name.ends_with(' ')
        }
        _ => true,
    });
    if safe { plain } else { path }
}

/// 設定檔讀不到時的資料。介面再用目前語言組成完整句子
pub struct SettingsLoadError {
    /// 備份成功時為備份路徑，失敗時為備份錯誤
    pub backup: Result<PathBuf, String>,
    pub detail: String,
}

impl Settings {
    pub fn preset(&self) -> Option<&'static ThemePreset> {
        theme_preset(&self.theme_preset)
    }

    pub fn preset_name(&self) -> &'static str {
        self.preset().map_or("", |preset| preset.name.as_str())
    }

    pub fn select_preset(&mut self, name: &str) {
        self.theme_preset = name.into();
        self.theme_colors_light = ThemeColors::default();
        self.theme_colors_dark = ThemeColors::default();
    }

    pub fn theme_colors(&self, dark: bool) -> ThemeColors {
        let base = self.preset().map_or_else(ThemeColors::default, |preset| {
            if dark { preset.dark } else { preset.light }
        });
        base.with_overrides(if dark {
            self.theme_colors_dark
        } else {
            self.theme_colors_light
        })
    }

    /// These live settings with the changes a dialog made to its copy: every top-level field
    /// where `edited` differs from `base` (the copy as the dialog started) takes `edited`'s
    /// value, and all other fields keep their live value. The Options dialog is not modal, so
    /// while it is open the recent files, View toggles, zoom and so on keep changing; copying
    /// its whole draft back would revert them.
    pub fn with_edits(&self, base: &Settings, edited: &Settings) -> Settings {
        use serde_json::{Value, to_value};
        let (Ok(Value::Object(base)), Ok(Value::Object(edited)), Ok(Value::Object(mut live))) =
            (to_value(base), to_value(edited), to_value(self))
        else {
            return edited.clone();
        };
        for (key, value) in edited {
            if base.get(&key) != Some(&value) {
                live.insert(key, value);
            }
        }
        serde_json::from_value(Value::Object(live)).unwrap_or_else(|_| self.clone())
    }

    /// 設定檔路徑（例如 macOS 的 ~/Library/Application Support/MadEdit/settings.json）
    pub fn path() -> Option<PathBuf> {
        // 單元測試不讀寫使用者的設定檔
        if cfg!(test) {
            return None;
        }
        // 便攜版與原生整合測試可使用獨立目錄，避免覆寫日常工作的設定與工作階段。
        if let Some(dir) = std::env::var_os("MADEDIT_CONFIG_DIR").filter(|d| !d.is_empty()) {
            return Some(PathBuf::from(dir).join("settings.json"));
        }
        dirs::config_dir().map(|d| d.join("MadEdit").join("settings.json"))
    }

    /// 載入設定；檔案不存在或格式錯誤時使用預設值
    pub fn load() -> Self {
        Self::load_checked().0
    }

    /// 載入設定，並回傳需要告知使用者的錯誤（設定檔損毀時已另存備份）
    pub fn load_checked() -> (Self, Option<SettingsLoadError>) {
        match Self::path() {
            Some(p) => Self::load_from(&p),
            None => (Self::default(), None),
        }
    }

    /// 自指定路徑載入；檔案不存在時靜默使用預設值，讀取或解析失敗時先把原檔複製為 `.bak`
    /// 再使用預設值，避免之後存回設定時永久覆蓋使用者的原始設定
    fn load_from(path: &Path) -> (Self, Option<SettingsLoadError>) {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return (Self::default(), None),
            Err(e) => {
                return (
                    Self::default(),
                    Some(Self::corrupt_message(path, &e.to_string())),
                );
            }
        };
        let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
        match serde_json::from_str::<Self>(text) {
            Ok(mut s) => {
                if let Ok(raw) = serde_json::from_str(text) {
                    s.migrate_encodings(&raw);
                    s.migrate_theme_preset(&raw);
                    s.migrate_search_scope(&raw);
                }
                if let Some(keys) = s.key_bindings.remove("menuHighlighting") {
                    s.key_bindings.entry("menuEditTheme".into()).or_insert(keys);
                }
                s.clean_recent_files();
                (s, None)
            }
            Err(e) => (
                Self::default(),
                Some(Self::corrupt_message(path, &e.to_string())),
            ),
        }
    }

    /// 舊版設定沒有 fallback 編碼，且預設編碼（如 Big5）實際上只是偵測失敗時的備援：
    /// 把它移到 fallback，預設編碼改為 UTF-8。強制使用預設編碼的使用者維持原設定。
    fn migrate_encodings(&mut self, raw: &serde_json::Value) {
        if raw.get("fallback_encoding").is_some() || self.enforce_default_encoding {
            return;
        }
        if self.default_encoding != "UTF-8" {
            self.fallback_encoding = std::mem::replace(&mut self.default_encoding, "UTF-8".into());
        }
    }

    /// 舊版的「只在選取範圍內」開關遷移為三選一的查找範圍
    fn migrate_search_scope(&mut self, raw: &serde_json::Value) {
        if raw.get("search_scope").is_some() {
            return;
        }
        if raw
            .get("search_in_selection")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            self.search_scope = SearchScope::Selection;
        }
    }

    /// Earlier settings saved full interface palettes and independent syntax names.
    /// Prefer the exact interface preset. If it was changed, use the saved syntax
    /// name to recover its base preset and keep the remaining interface overrides.
    fn migrate_theme_preset(&mut self, raw: &serde_json::Value) {
        if raw.get("theme_preset").is_some() {
            return;
        }
        let presets = theme_presets();
        let dark_first = self.theme == ThemeChoice::Dark;
        let keys: &[&str] = if raw.get("syntax_theme").is_some() {
            &["syntax_theme"]
        } else if dark_first {
            &["syntax_theme_dark", "syntax_theme_light"]
        } else {
            &["syntax_theme_light", "syntax_theme_dark"]
        };
        let matching_interface = presets.iter().find(|preset| {
            preset.light.legacy_palette() == self.theme_colors_light.legacy_palette()
                && preset.dark.legacy_palette() == self.theme_colors_dark.legacy_palette()
        });
        let preset = matching_interface.or_else(|| {
            keys.iter()
                .filter_map(|&key| raw.get(key).and_then(serde_json::Value::as_str))
                .find_map(|name| {
                    presets
                        .iter()
                        .find(|p| p.name == super::syntax::theme_family(name))
                })
        });
        if let Some(preset) = preset {
            self.theme_preset = preset.name.clone();
            self.theme_colors_light = self.theme_colors_light.without_defaults(preset.light);
            self.theme_colors_dark = self.theme_colors_dark.without_defaults(preset.dark);
        }
    }

    /// 備份無法使用的設定檔。介面再依目前語言組成提示
    fn corrupt_message(path: &Path, err: &str) -> SettingsLoadError {
        let mut bak = path.as_os_str().to_owned();
        bak.push(".bak");
        let bak = PathBuf::from(bak);
        SettingsLoadError {
            backup: match std::fs::copy(path, &bak) {
                Ok(_) => Ok(bak),
                Err(e) => Err(e.to_string()),
            },
            detail: err.to_string(),
        }
    }

    /// 寫回設定檔
    pub fn save(&self) -> std::io::Result<()> {
        match Self::path() {
            Some(p) => self.save_to(&p),
            None => Ok(()),
        }
    }

    /// 以原子寫入存到指定路徑，寫入途中中止也不會留下截斷的設定檔
    fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let json = serde_json::to_string_pretty(self).map_err(std::io::Error::other)?;
        super::document::atomic_write(path, |f| std::io::Write::write_all(f, json.as_bytes()))
    }

    /// 將項目移到歷史清單最前面
    pub fn push_history<T: PartialEq + Clone>(list: &mut Vec<T>, item: T) {
        list.retain(|x| *x != item);
        list.insert(0, item);
        list.truncate(MAX_RECENT);
    }

    /// Recent files are kept without Windows' `\\?\` verbatim prefix (which canonical paths
    /// carry) where the plain path names the same file, so the menu shows them as typed and
    /// one file is listed once.
    pub fn add_recent_file(&mut self, path: PathBuf) {
        Self::push_history(&mut self.recent_files, plain_if_same(path));
    }

    /// Lists saved by earlier versions may hold `\\?\` paths: drop the prefix where it is
    /// safe, and the duplicates that leaves, keeping the most recent place of each file.
    fn clean_recent_files(&mut self) {
        let mut out: Vec<PathBuf> = Vec::with_capacity(self.recent_files.len());
        for p in self.recent_files.drain(..).map(plain_if_same) {
            if !out.contains(&p) {
                out.push(p);
            }
        }
        self.recent_files = out;
    }

    /// 清除所有歷史紀錄
    pub fn purge_history(&mut self) {
        self.recent_files.clear();
        self.recent_finds.clear();
        self.recent_replaces.clear();
        self.recent_dirs.clear();
        self.caret_positions.clear();
    }

    /// 記住檔案的游標位置（最多保留 500 筆）
    pub fn remember_caret(&mut self, path: &std::path::Path, line: usize, col: usize) {
        if self.caret_positions.len() > 500 {
            self.caret_positions.clear();
        }
        self.caret_positions
            .insert(path.to_string_lossy().into_owned(), (line, col));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_search_scope_migrates_from_in_selection() {
        // 舊設定只有「只在選取範圍內」開關：true 遷移為 Selection，缺省為 CurrentFile
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        let raw: serde_json::Value =
            serde_json::from_str(r#"{"search_in_selection": true}"#).unwrap();
        s.migrate_search_scope(&raw);
        assert_eq!(s.search_scope, SearchScope::Selection);
        let mut s: Settings = serde_json::from_str("{}").unwrap();
        let raw: serde_json::Value = serde_json::from_str("{}").unwrap();
        s.migrate_search_scope(&raw);
        assert_eq!(s.search_scope, SearchScope::CurrentFile);
    }

    fn temp_dir(name: &str) -> PathBuf {
        let d =
            std::env::temp_dir().join(format!("madedit_settings_{}_{}", std::process::id(), name));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn folding_requires_opt_in_and_round_trips() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert!(!settings.code_folding);
        settings.code_folding = true;
        let saved = serde_json::to_string(&settings).unwrap();
        assert!(
            serde_json::from_str::<Settings>(&saved)
                .unwrap()
                .code_folding
        );
    }

    #[test]
    fn test_with_edits_keeps_live_changes_the_dialog_did_not_touch() {
        let base = Settings::default();
        let mut edited = base.clone();
        edited.tab_size = 8;
        edited.print.line_numbers = !base.print.line_numbers;
        let mut live = base.clone();
        live.recent_files
            .push(PathBuf::from("/tmp/opened-meanwhile.txt"));
        live.show_ruler = !base.show_ruler;
        live.tab_size = 2;
        let merged = live.with_edits(&base, &edited);
        assert_eq!(merged.tab_size, 8, "the dialog's change wins");
        assert_eq!(merged.print.line_numbers, edited.print.line_numbers);
        assert_eq!(merged.recent_files, live.recent_files);
        assert_eq!(merged.show_ruler, live.show_ruler);
        // Nothing edited: the live settings come back unchanged.
        let same = live.with_edits(&base, &base);
        assert_eq!(
            serde_json::to_value(&same).unwrap(),
            serde_json::to_value(&live).unwrap()
        );
    }

    #[test]
    fn test_legacy_theme_settings_migrate_to_one_preset() {
        let dir = crate::test_support::TempDir::new("syntax-theme-migration");
        let path = dir.path().join("settings.json");
        for (json, expected) in [
            (
                r#"{"syntax_theme_light":"InspiredGitHub","syntax_theme_dark":"base16-ocean.dark"}"#,
                "",
            ),
            (
                r#"{"syntax_theme_light":"Ocean (Light)","syntax_theme_dark":"Ocean (Dark)"}"#,
                "Ocean",
            ),
            (
                r#"{"theme":"Dark","syntax_theme_light":"Dracula (Light)","syntax_theme_dark":"Ocean (Dark)"}"#,
                "Ocean",
            ),
            (
                r#"{"theme":"Light","syntax_theme_light":"InspiredGitHub","syntax_theme_dark":"Ocean (Dark)"}"#,
                "Ocean",
            ),
            (
                r#"{"theme":"Dark","syntax_theme":"","syntax_theme_dark":"Ocean (Dark)"}"#,
                "",
            ),
            (
                r#"{"syntax_theme":"Local Custom Theme","theme_colors_light":{"panel":[255,232,130]}}"#,
                "",
            ),
            (
                r#"{"syntax_theme":"Ocean","theme_preset":"Dracula"}"#,
                "Dracula",
            ),
        ] {
            std::fs::write(&path, json).unwrap();
            let (settings, error) = Settings::load_from(&path);
            assert!(error.is_none());
            assert_eq!(settings.theme_preset, expected, "{json}");
            let current = serde_json::to_value(settings).unwrap();
            assert_eq!(current["theme_preset"], expected);
            assert!(current.get("syntax_theme").is_none());
            assert!(current.get("syntax_theme_light").is_none());
            assert!(current.get("syntax_theme_dark").is_none());
        }
        let ocean = theme_presets()
            .iter()
            .find(|preset| preset.name == "Ocean")
            .unwrap();
        let load = |light: ThemeColors, syntax: &str| {
            let old = serde_json::json!({
                "theme_colors_light": light,
                "theme_colors_dark": ocean.dark,
                "syntax_theme": syntax,
                "key_bindings": {"menuHighlighting": ["Ctrl+F11"]}
            });
            std::fs::write(&path, old.to_string()).unwrap();
            let (settings, error) = Settings::load_from(&path);
            assert!(error.is_none());
            assert_eq!(settings.key_bindings["menuEditTheme"], ["Ctrl+F11"]);
            assert!(!settings.key_bindings.contains_key("menuHighlighting"));
            assert_eq!(settings.theme_preset, "Ocean");
            assert_eq!(settings.theme_colors(false), light);
            assert_eq!(settings.theme_colors(true), ocean.dark);
            settings
        };
        let exact = load(ocean.light, "Dracula");
        assert_eq!(exact.theme_colors_light, ThemeColors::default());
        assert_eq!(exact.theme_colors_dark, ThemeColors::default());
        let panel = Some([255, 232, 130]);
        let modified = load(
            ThemeColors {
                panel,
                ..ocean.light
            },
            "Ocean",
        );
        assert_eq!(
            modified.theme_colors_light,
            ThemeColors {
                panel,
                ..ThemeColors::default()
            }
        );
    }

    #[test]
    fn test_legacy_kde_palettes_restore_presets_without_syntax_names() {
        for name in ["Breeze", "Breeze Classic", "Oxygen", "Oxygen Cold", "Zion"] {
            let preset = theme_preset(name).unwrap();
            let legacy = |palette: ThemeColors| {
                let [panel, window, text, selection, border] = palette.legacy_palette();
                serde_json::json!({
                    "panel": panel, "window": window, "text": text,
                    "selection": selection, "border": border
                })
            };
            let raw = serde_json::json!({
                "theme_colors_light": legacy(preset.light),
                "theme_colors_dark": legacy(preset.dark)
            });
            let mut settings: Settings = serde_json::from_value(raw.clone()).unwrap();
            settings.migrate_theme_preset(&raw);
            assert_eq!(settings.theme_preset, name);
            assert_eq!(settings.theme_colors(false), preset.light);
            assert_eq!(settings.theme_colors(true), preset.dark);
            assert_eq!(settings.theme_colors_light, ThemeColors::default());
            assert_eq!(settings.theme_colors_dark, ThemeColors::default());
        }
    }

    #[test]
    fn test_legacy_default_encoding_moves_to_fallback() {
        let path =
            std::env::temp_dir().join(format!("madedit-enc-migrate-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"default_encoding":"Big5"}"#).unwrap();
        let (s, err) = Settings::load_from(&path);
        let _ = std::fs::remove_file(&path);
        assert!(err.is_none());
        assert_eq!(s.default_encoding, "UTF-8");
        assert_eq!(s.fallback_encoding, "Big5");
    }

    #[test]
    fn test_settings_save_and_load_roundtrip() {
        let dir = temp_dir("roundtrip");
        let p = dir.join("settings.json");
        let mut s = Settings::default();
        s.add_recent_file(PathBuf::from("/a.txt"));
        s.theme = ThemeChoice::Dark;
        s.save_to(&p).unwrap();
        let (loaded, err) = Settings::load_from(&p);
        assert!(err.is_none());
        assert_eq!(loaded.recent_files, vec![PathBuf::from("/a.txt")]);
        // The theme picked last time is the one the next launch starts in.
        assert_eq!(loaded.theme, ThemeChoice::Dark);
        // 檔案不存在：靜默使用預設值
        let (missing, err) = Settings::load_from(&dir.join("missing.json"));
        assert!(err.is_none());
        // Without a settings file the theme follows the system.
        assert_eq!(missing.theme, ThemeChoice::System);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_favorites_roundtrip_and_legacy_settings_without_the_field() {
        let mut s = Settings::default();
        let mut group = FavoriteGroup::new("工作");
        group.add(PathBuf::from("/work/a.txt"));
        group.add(PathBuf::from("/work/b.txt"));
        s.favorites.push(group);
        s.favorites_show_names_only = false;
        s.show_file_view = true;
        s.file_view_width = 320.0;
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.favorites, s.favorites);
        assert!(!back.favorites_show_names_only);
        assert!(back.show_file_view);
        assert_eq!(back.file_view_width, 320.0);
        // 舊版設定檔沒有收藏欄位：使用預設值（面板關閉、僅顯示名稱）
        let legacy: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert!(legacy.favorites.is_empty());
        assert!(legacy.favorites_show_names_only);
        assert!(!legacy.show_file_view);
    }

    #[test]
    fn test_auto_reload_external_defaults_off_and_roundtrips() {
        assert!(
            !Settings::default().auto_reload_external,
            "既有行為是顯示提示，不能預設自動覆蓋"
        );
        let mut s = Settings::default();
        s.auto_reload_external = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.auto_reload_external);
        // 舊版設定檔沒有這個欄位：維持提示流程
        let legacy: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert!(!legacy.auto_reload_external);
    }

    #[test]
    fn test_graphics_backend_defaults_to_auto_and_roundtrips() {
        // Auto is the default (DX12 with OpenGL fallback on Windows, platform default elsewhere):
        // Vulkan keeps losing the device on the machines this option was added for, so only an
        // explicit choice may select it.
        assert_eq!(Settings::default().graphics_backend, GraphicsBackend::Auto);
        let mut s = Settings::default();
        s.graphics_backend = GraphicsBackend::Vulkan;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.graphics_backend, GraphicsBackend::Vulkan);
        // Legacy settings files lack this field (or may use the earlier "directx" alias):
        // fall back to the default backend.
        let legacy: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert_eq!(legacy.graphics_backend, GraphicsBackend::Auto);
        let aliased: Settings = serde_json::from_str(r#"{"graphics_backend": "directx"}"#).unwrap();
        assert_eq!(aliased.graphics_backend, GraphicsBackend::Auto);
        // The persisted names in settings.json are stable identifiers.
        assert_eq!(
            serde_json::to_string(&GraphicsBackend::Auto).unwrap(),
            "\"auto\""
        );
        assert_eq!(
            serde_json::to_string(&GraphicsBackend::Vulkan).unwrap(),
            "\"vulkan\""
        );
        assert_eq!(
            serde_json::to_string(&GraphicsBackend::OpenGL).unwrap(),
            "\"opengl\""
        );
        // Software fallback defaults to false and round-trips.
        assert!(!Settings::default().graphics_software_fallback);
        assert!(!legacy.graphics_software_fallback);
        s.graphics_software_fallback = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.graphics_software_fallback);
    }

    #[test]
    fn test_gpu_preference_defaults_to_system_and_roundtrips() {
        // "System" is the default: it selects the adapter driving the display, which is
        // what a 2D editor needs; the discrete GPU is opt-in.
        assert_eq!(Settings::default().gpu_preference, GpuPreference::System);
        let mut s = Settings::default();
        s.gpu_preference = GpuPreference::HighPerformance;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert_eq!(back.gpu_preference, GpuPreference::HighPerformance);
        // Legacy settings files lack this field: fall back to the system default.
        let legacy: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert_eq!(legacy.gpu_preference, GpuPreference::System);
        // The persisted names in settings.json are stable identifiers.
        assert_eq!(
            serde_json::to_string(&GpuPreference::System).unwrap(),
            "\"system\""
        );
        assert_eq!(
            serde_json::to_string(&GpuPreference::PowerSaving).unwrap(),
            "\"power_saving\""
        );
        assert_eq!(
            serde_json::to_string(&GpuPreference::HighPerformance).unwrap(),
            "\"high_performance\""
        );
    }

    #[test]
    fn test_explorer_options_roundtrip_and_legacy_defaults() {
        let mut s = Settings::default();
        s.explorer.split = true;
        s.explorer.ratio = 0.7;
        s.explorer.filter = "*.rs".into();
        s.explorer.selected = Some(r"D:\work".into());
        s.explorer.expanded = vec![r"D:\".into(), r"D:\work".into()];
        s.explorer.col_widths = vec![180.0, 115.0, 60.0, 80.0];
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.explorer.split);
        assert_eq!(back.explorer.ratio, 0.7);
        assert_eq!(back.explorer.filter, "*.rs");
        assert_eq!(back.explorer.selected.as_deref(), Some(r"D:\work"));
        assert_eq!(
            back.explorer.expanded,
            vec![r"D:\".to_string(), r"D:\work".to_string()]
        );
        assert_eq!(
            back.explorer.col_widths,
            vec![180.0, 115.0, 60.0, 80.0],
            "欄寬要寫入並讀回設定"
        );
        // 舊版設定檔沒有 explorer 欄位：全部回到預設（不分欄、無篩選、無選中）
        let legacy: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert_eq!(legacy.explorer, ExplorerOptions::default());
    }

    #[test]
    fn test_explorer_options_tolerate_missing_new_fields() {
        // 前一個版本寫出的 explorer 物件沒有排序欄位：必須正常載入，
        // 不能因缺欄位被判成「設定檔損壞」（那會把使用者的設定改名成 .bak 並回到預設）。
        let legacy = r#"{"explorer": {"split": true, "ratio": 0.6, "filter": "*.rs", "selected": "D:\\work", "expanded": ["D:\\"]}}"#;
        let s: Settings = serde_json::from_str(legacy).expect("缺少排序欄位的舊設定必須能載入");
        assert!(s.explorer.split);
        assert_eq!(s.explorer.ratio, 0.6);
        assert_eq!(s.explorer.filter, "*.rs");
        assert_eq!(s.explorer.selected.as_deref(), Some(r"D:\work"));
        assert_eq!(s.explorer.expanded, vec![r"D:\".to_string()]);
        // 缺少的新欄位回退預設：名稱升冪
        assert_eq!(
            (s.explorer.sort_column, s.explorer.sort_descending),
            (0, false)
        );
    }

    #[test]
    fn test_svg_auto_preview_defaults_off_and_roundtrips() {
        assert!(!Settings::default().auto_preview, "預設不自動開啟預覽");
        let mut s = Settings::default();
        s.auto_preview = true;
        let back: Settings = serde_json::from_str(&serde_json::to_string(&s).unwrap()).unwrap();
        assert!(back.auto_preview, "勾選狀態必須寫入並讀回設定");
        // 舊版設定檔的分項開關欄位已合併為 auto_preview：未知欄位忽略、維持關閉
        let legacy: Settings =
            serde_json::from_str(r#"{"tab_size": 8, "svg_auto_preview": true, "img_auto_preview": true, "md_auto_preview": true}"#).unwrap();
        assert!(!legacy.auto_preview);
    }

    #[test]
    fn test_default_font_size_is_16() {
        assert_eq!(Settings::default().font_size, 16.0, "預設字型大小 16");
    }

    #[test]
    fn test_corrupt_settings_are_backed_up_and_reported() {
        let dir = temp_dir("corrupt");
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("settings.json");
        let truncated = r#"{"recent_files": ["/a.txt""#;
        std::fs::write(&p, truncated).unwrap();
        let (loaded, err) = Settings::load_from(&p);
        assert!(err.is_some());
        assert!(loaded.recent_files.is_empty());
        // 原始內容保留在 .bak，之後存回預設值也不會遺失
        loaded.save_to(&p).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.join("settings.json.bak")).unwrap(),
            truncated
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_legacy_interface_keys_serialize_with_new_names() {
        let settings: Settings = serde_json::from_str(
            r#"{"theme_colors_light":{"panel":[1,2,3],"window":[4,5,6],"selection":[7,8,9]}}"#,
        )
        .unwrap();
        let colors = settings.theme_colors(false);
        assert_eq!(colors.panel, Some([1, 2, 3]));
        assert_eq!(colors.window, Some([4, 5, 6]));
        assert_eq!(colors.selection, Some([7, 8, 9]));
        assert!(!settings.use_plasma_colors);
        assert_eq!(
            serde_json::to_value(colors).unwrap(),
            serde_json::json!({
                "panel_background":[1, 2, 3], "window_background":[4, 5, 6],
                "selection_background":[7, 8, 9]
            })
        );
    }

    #[test]
    fn test_bundled_theme_presets_have_complete_light_and_dark_palettes() {
        let presets = theme_presets();
        assert_eq!(presets.len(), 26);
        for (i, preset) in presets.iter().enumerate() {
            assert!(!preset.name.is_empty());
            assert!(
                presets[..i].iter().all(|other| other.name != preset.name
                    && (other.light != preset.light || other.dark != preset.dark)),
                "{}",
                preset.name
            );
            assert_ne!(preset.light, preset.dark);
            for palette in [&preset.light, &preset.dark] {
                assert!(
                    palette.panel.is_some()
                        && palette.window.is_some()
                        && palette.text.is_some()
                        && palette.selection.is_some()
                        && palette.border.is_some(),
                    "{}",
                    preset.name
                );
            }
        }
    }

    #[test]
    fn test_settings_roundtrip_and_partial_json() {
        let mut s = Settings {
            font_size: 18.0,
            ui_font_family: "Segoe UI".into(),
            output_log_to_file: true,
            show_script_output: true,
            ..Default::default()
        };
        s.ui_font_size = 15.0;
        s.theme_colors_light.panel = Some([240, 235, 225]);
        s.add_recent_file(PathBuf::from("/a"));
        s.add_recent_file(PathBuf::from("/b"));
        s.add_recent_file(PathBuf::from("/a"));
        assert_eq!(
            s.recent_files,
            vec![PathBuf::from("/a"), PathBuf::from("/b")]
        );
        let json = serde_json::to_string(&s).unwrap();
        let back: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(back.font_size, 18.0);
        assert_eq!(back.ui_font_family, "Segoe UI");
        assert_eq!(back.ui_font_size, 15.0);
        assert_eq!(back.theme_colors_light.panel, Some([240, 235, 225]));
        assert_eq!(back.theme_colors_dark, ThemeColors::default());
        assert!(back.output_log_to_file, "the log toggle persists");
        assert!(
            back.show_script_output,
            "the Script Output panel state persists"
        );
        // 舊版設定檔缺少欄位時以預設值補上
        let partial: Settings = serde_json::from_str(r#"{"tab_size": 8}"#).unwrap();
        assert_eq!(partial.tab_size, 8);
        assert!(partial.show_line_numbers);
        assert!(
            partial.ui_font_family.is_empty(),
            "missing ui_font_family means automatic"
        );
        assert_eq!(partial.ui_font_size, 13.0);
        assert_eq!(partial.theme_colors_light, ThemeColors::default());
        assert!(
            !partial.output_log_to_file,
            "missing log toggle defaults to off"
        );
        assert!(
            !partial.show_script_output,
            "missing Script Output state defaults to hidden"
        );
    }

    #[cfg(windows)]
    #[test]
    fn recent_files_drop_the_verbatim_prefix() {
        let mut s = Settings::default();
        s.add_recent_file(PathBuf::from(r"\\?\C:\work\a.txt"));
        s.add_recent_file(PathBuf::from(r"\\?\UNC\server\share\b.txt"));
        s.add_recent_file(PathBuf::from(r"C:\work\a.txt"));
        assert_eq!(
            s.recent_files,
            vec![
                PathBuf::from(r"C:\work\a.txt"),
                PathBuf::from(r"\\server\share\b.txt")
            ]
        );
        // A list saved by an earlier version is cleaned when loaded.
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let json =
            serde_json::json!({ "recent_files": [r"\\?\C:\x.txt", r"C:\x.txt", r"\\?\C:\y.txt"] });
        std::fs::write(&file, json.to_string()).unwrap();
        let (loaded, err) = Settings::load_from(&file);
        assert!(err.is_none());
        assert_eq!(
            loaded.recent_files,
            vec![PathBuf::from(r"C:\x.txt"), PathBuf::from(r"C:\y.txt")]
        );
        // Names only reachable verbatim keep the prefix: a trailing dot or space, a device name.
        for odd in [
            r"\\?\C:\data\report.",
            r"\\?\C:\data\note ",
            r"\\?\C:\data\con.txt",
            r"\\?\C:\nul\a.txt",
            r"\\?\C:\data\COM1",
        ] {
            assert_eq!(
                plain_if_same(PathBuf::from(odd)),
                PathBuf::from(odd),
                "{odd}"
            );
        }
        for fine in [
            r"\\?\C:\data\console.txt",
            r"\\?\C:\data\com10.txt",
            r"\\?\C:\data\.git\x",
            r"\\?\C:\data\a.b.txt",
        ] {
            assert_eq!(
                plain_if_same(PathBuf::from(fine)),
                PathBuf::from(&fine[4..]),
                "{fine}"
            );
        }
        // The menu still shows such a path without the prefix.
        assert_eq!(
            super::super::display_path(std::path::Path::new(r"\\?\C:\data\report.")),
            r"C:\data\report."
        );
    }

    #[test]
    fn test_load_from_accepts_utf8_bom() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("settings.json");
        let mut bytes = vec![0xEF, 0xBB, 0xBF];
        bytes.extend_from_slice(br#"{"tab_size": 8, "graphics_software_fallback": true}"#);
        std::fs::write(&file, bytes).unwrap();
        let (loaded, err) = Settings::load_from(&file);
        assert!(err.is_none(), "UTF-8 BOM should not fail settings load");
        assert_eq!(loaded.tab_size, 8);
        assert!(loaded.graphics_software_fallback);
        assert!(!dir.path().join("settings.json.bak").exists());

        // Malformed JSON after a UTF-8 BOM is still reported as corrupt.
        let mut bad = vec![0xEF, 0xBB, 0xBF];
        bad.extend_from_slice(b"{not json");
        std::fs::write(&file, bad).unwrap();
        let (_, bad_err) = Settings::load_from(&file);
        assert!(bad_err.is_some());
    }

    #[test]
    fn test_icon_themes_round_trip_and_with_edits() {
        let def = Settings::default();
        assert_eq!(def.toolbar_icon_theme, ToolbarIconTheme::Aqua);
        assert_eq!(def.toolbar_icon_size, ToolbarIconSize::Medium);
        assert_eq!(def.toolbar_icon_size.px(), 20.0);
        assert_eq!(def.app_icon_theme, AppIconTheme::Stationery);

        for tb in ToolbarIconTheme::ALL {
            for sz in ToolbarIconSize::ALL {
                for app in AppIconTheme::ALL {
                    let mut s = Settings::default();
                    s.toolbar_icon_theme = tb;
                    s.toolbar_icon_size = sz;
                    s.app_icon_theme = app;
                    let json = serde_json::to_string(&s).unwrap();
                    let parsed: Settings = serde_json::from_str(&json).unwrap();
                    assert_eq!(parsed.toolbar_icon_theme, tb);
                    assert_eq!(parsed.toolbar_icon_size, sz);
                    assert_eq!(parsed.app_icon_theme, app);
                }
            }
        }

        // Missing fields in older settings.json fall back to the defaults.
        let older: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(older.toolbar_icon_theme, ToolbarIconTheme::Aqua);
        assert_eq!(older.toolbar_icon_size, ToolbarIconSize::Medium);
        assert_eq!(older.app_icon_theme, AppIconTheme::Stationery);

        // Options dialog edits apply through Settings::with_edits.
        let base = Settings::default();
        let mut edited = base.clone();
        edited.toolbar_icon_theme = ToolbarIconTheme::Aluminum;
        edited.toolbar_icon_size = ToolbarIconSize::Large;
        edited.toolbar_items = Some(vec!["new".into(), "filesave".into()]);
        edited.app_icon_theme = AppIconTheme::Instrument;
        let merged = base.with_edits(&base, &edited);
        assert_eq!(merged.toolbar_icon_theme, ToolbarIconTheme::Aluminum);
        assert_eq!(merged.toolbar_icon_size, ToolbarIconSize::Large);
        assert_eq!(
            merged.toolbar_items,
            Some(vec!["new".to_string(), "filesave".to_string()])
        );
        assert_eq!(merged.app_icon_theme, AppIconTheme::Instrument);

        // Resetting toolbar_items from Some(...) back to None must survive with_edits.
        let mut reset = merged.clone();
        reset.toolbar_items = None;
        let restored = merged.with_edits(&merged, &reset);
        assert_eq!(restored.toolbar_items, None);
    }
}
