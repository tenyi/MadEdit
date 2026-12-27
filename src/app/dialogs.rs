//! 對話框：選項、字型、排序、遞增數字、全形半形、在檔案中尋找、編碼轉換、字數統計等，以及確認視窗

use eframe::egui::{self, Key, RichText};

use super::commands::{self, C, plain_label};
use super::favorites::FavTarget;
use super::form;
use super::i18n::{self, Lang};
use super::{App, Confirm};
use crate::core::document::EditKind;
use crate::core::encoding::{self, ALL_ENCODINGS};
use crate::core::model::EditMode;
#[cfg(not(target_os = "macos"))]
use crate::core::settings::GraphicsBackend;
use crate::core::settings::{
    AppIconTheme, DEFAULT_EDITOR_FONT_SIZE, DEFAULT_UI_FONT_SIZE, GpuPreference, OpenViewMode,
    PrintOptions, Settings, SortOptions, ThemeChoice, ThemeColors, ToolbarIconSize,
    ToolbarIconTheme, UiLanguage, UpdateChannel, WidthOptions, theme_presets,
};
use crate::core::spell;
use crate::core::syntax;
use crate::core::textops::{self, WordCount};

/// 對話框視窗：第一次出現時置於主視窗中央（之後可自由拖曳）
pub(super) fn dialog_window(
    ctx: &egui::Context,
    title: impl Into<egui::WidgetText>,
) -> egui::Window<'static> {
    // Dialogs are not collapsible: the title-bar arrow only hides the content and looks dated.
    egui::Window::new(title)
        .pivot(egui::Align2::CENTER_CENTER)
        .default_pos(ctx.content_rect().center())
        .collapsible(false)
}

/// Sets a dialog's content width and its form style: taller, roomier controls than the compact
/// menus and toolbar, and outlined fields, which would otherwise vanish into the light theme's
/// cards. Call it first in every dialog and confirmation.
pub(super) fn begin_dialog(ui: &mut egui::Ui, width: f32) {
    ui.set_width(width);
    let spacing = ui.spacing_mut();
    spacing.button_padding = egui::vec2(10.0, 4.0);
    spacing.interact_size.y = 26.0;
    form::outline_fields(ui);
}

/// Whether Enter should run the dialog's primary action: no widget has the keyboard (a
/// single-line field gives it up on Enter, a focused button takes Enter for itself) and the
/// dialog is not ignoring keys (see `show_dialogs`).
pub(super) fn enter_pressed(ui: &egui::Ui, ignore_keys: bool) -> bool {
    !ignore_keys && ui.memory(|m| m.focused().is_none()) && ui.input(|i| i.key_pressed(Key::Enter))
}

/// Accent-filled button for a dialog's main, safe action (OK, Save). Destructive choices such as
/// Overwrite or Reload use `danger_button` instead, so they never look like the default.
pub(super) fn primary_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new(text).color(egui::Color32::WHITE))
            .fill(form::ACCENT)
            .stroke(egui::Stroke::NONE),
    )
}

/// Button for a choice that throws work away (Don't Save, Overwrite, Clear), in the error colour.
fn danger_button(ui: &mut egui::Ui, text: &str) -> egui::Response {
    let color = ui.visuals().error_fg_color;
    ui.add(egui::Button::new(RichText::new(text).color(color)))
}

/// Space between the parts of the Font dialog: filter, list, size card and note. Matches the
/// space `form::section` leaves above a card.
const FONT_DIALOG_GAP: f32 = form::SECTION_GAP;

/// Width of a small button at the end of a form field, such as browse or history: every such
/// button is this wide and as tall as the field, so the fields before them share one right edge.
const FIELD_BUTTON_WIDTH: f32 = 30.0;

/// A framed button at the end of a field row, as tall as the field, with `tip` as its tooltip
/// and `name` as its screen reader name.
fn field_button(ui: &mut egui::Ui, text: &str, tip: &str, name: &str) -> egui::Response {
    ui.scope(|ui| {
        ui.spacing_mut().button_padding.x = 4.0;
        let size = egui::vec2(FIELD_BUTTON_WIDTH, ui.spacing().interact_size.y);
        form::icon_button(ui, egui::Button::new(text).min_size(size), tip, name)
    })
    .inner
}

/// A dialog's button row below a separator, right-aligned like the Options dialog. `add` lays
/// the buttons out right to left, so the first one it adds (the primary action) is rightmost.
pub(super) fn footer<R>(ui: &mut egui::Ui, add: impl FnOnce(&mut egui::Ui) -> R) -> R {
    ui.add_space(4.0);
    ui.separator();
    ui.add_space(2.0);
    ui.horizontal(|ui| {
        // Wider buttons, so short labels such as "OK" are still easy targets.
        ui.spacing_mut().button_padding.x = 16.0;
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), add)
            .inner
    })
    .inner
}

/// A dialog's content width: `width`, or less when the main window is narrower.
pub(super) fn dialog_width(ctx: &egui::Context, width: f32) -> f32 {
    width
        .min(ctx.content_rect().width() - DIALOG_SIDE_MARGIN)
        .max(240.0)
}

/// A dialog's content above its footer. It scrolls when the main window is too short for it,
/// so the footer buttons always stay on screen. Shorter content keeps its natural height.
/// `opened` (the dialog's first frame) starts it at the top rather than where it was left.
pub(super) fn dialog_body<R>(
    ui: &mut egui::Ui,
    opened: bool,
    add: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    let max_height = (ui.ctx().content_rect().height() - DIALOG_CHROME_HEIGHT).max(80.0);
    // Without the minimum, the window's sizing pass squeezes the area to the default window
    // height and pushes the footer out of the window.
    let mut area = egui::ScrollArea::vertical()
        .id_salt("dialog-body")
        .auto_shrink([false, true])
        .min_scrolled_height(max_height)
        .max_height(max_height);
    if opened {
        area = area.vertical_scroll_offset(0.0);
    }
    area.show(ui, add).inner
}

/// A card holding a fixed-height scrolling list of `form::list_row`s, so filtering a list never
/// resizes its dialog.
fn list_card(ui: &mut egui::Ui, id: &str, height: f32, add: impl FnOnce(&mut egui::Ui)) {
    form::card(ui, egui::Margin::same(4), |ui| {
        let area = egui::ScrollArea::vertical()
            .id_salt(id)
            .auto_shrink([false, false])
            .min_scrolled_height(height)
            .max_height(height);
        area.show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui);
        });
    });
}

/// What a list shows instead of rows when it has none, so it never looks broken.
fn empty_list(ui: &mut egui::Ui, text: &str) {
    ui.add_space(24.0);
    ui.vertical_centered(|ui| ui.label(RichText::new(text).weak()));
}

/// The title and text of a confirmation, at the same width and type as the dialogs.
fn confirm_body(ui: &mut egui::Ui, opened: bool, title: &str, texts: &[&str]) {
    begin_dialog(ui, dialog_width(ui.ctx(), 400.0));
    ui.label(RichText::new(title).size(16.0).strong());
    ui.add_space(4.0);
    dialog_body(ui, opened, |ui| {
        for text in texts {
            ui.add(egui::Label::new(*text).wrap());
        }
    });
}

/// A dimmed explanatory paragraph under a dialog's cards.
fn hint(ui: &mut egui::Ui, text: &str) {
    ui.add(egui::Label::new(RichText::new(text).weak()).wrap());
}

fn theme_color_section<const N: usize>(
    ui: &mut egui::Ui,
    title: &str,
    rows: [(&str, &mut Option<[u8; 3]>, egui::Color32); N],
) {
    form::section(ui, title, |s| {
        for (label, value, default) in rows {
            s.row(label, |ui| {
                let [r, g, b, _] = default.to_array();
                let mut rgb = value.unwrap_or([r, g, b]);
                let response = ui.color_edit_button_srgb(&mut rgb);
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, label));
                if response.on_hover_text(label).changed() {
                    *value = (rgb != [r, g, b]).then_some(rgb);
                }
            });
        }
    });
}

/// 選項對話框的狀態
#[derive(Default)]
pub struct OptionsState {
    pub(super) tab: usize,
    /// 編輯中的設定副本（按「確定」或「套用」才寫回）
    draft: Option<Settings>,
    /// The settings the draft started from (or was last applied as). Only fields that differ
    /// between the two are written back, so live changes made meanwhile are kept.
    base: Option<Settings>,
    /// 正在擷取快捷鍵的命令
    pub capturing: Option<C>,
    selected: Option<C>,
    filter: String,
    /// Appearance chosen with the theme editor's Preview switch. While the Theme Editor page is
    /// shown, the whole interface follows it; it is never saved.
    theme_preview_dark: Option<bool>,
    syntax_preview: syntax::SyntaxCache,
}

impl OptionsState {
    pub(super) fn edited<T: PartialEq>(&self, field: impl Fn(&Settings) -> &T) -> Option<&T> {
        let draft = field(self.draft.as_ref()?);
        (draft != field(self.base.as_ref()?)).then_some(draft)
    }

    /// The appearance the Theme Editor page previews, while that page is shown.
    pub(super) fn previewed_appearance(&self) -> Option<bool> {
        (self.tab == OPTIONS_THEME_TAB)
            .then_some(self.theme_preview_dark)
            .flatten()
    }

    pub(super) fn set_preview_appearance(&mut self, dark: Option<bool>) {
        self.theme_preview_dark = dark;
    }

    pub(super) fn theme_editor() -> Self {
        Self {
            tab: OPTIONS_THEME_TAB,
            ..Self::default()
        }
    }
}

pub enum Dialog {
    Options(Box<OptionsState>),
    Font {
        filter: String,
        family: String,
        size: f32,
    },
    PageSetup,
    RecentFiles {
        filter: String,
    },
    /// Convert to half/full width by options. The switches edit `draft`, which is saved to the
    /// settings only by Convert, so Cancel leaves them as they were.
    Width {
        full: bool,
        draft: WidthOptions,
    },
    InsertNumbers,
    /// Sort options. The controls edit `draft`, which is saved to the settings only by Sort,
    /// so Cancel leaves them as they were.
    Sort {
        draft: SortOptions,
    },
    FindInFiles {
        query: String,
        replacement: String,
    },
    TempMacro {
        script: String,
        error: Option<String>,
    },
    SourceFormatter,
    PurgeHistories,
    ConvertEncoding {
        encoding: String,
        bom: bool,
    },
    WordCount(WordCount, bool),
    /// Tools > Compare Files: the two paths, and whether to compare bytes.
    Compare {
        left: String,
        right: String,
        binary: bool,
    },
    /// Window > Window List: the filter typed above the list.
    WindowList {
        filter: String,
    },
    /// 收藏面板：新增群組、重新命名群組或檔案項目
    FavoriteName {
        target: FavTarget,
        value: String,
        invalid: bool,
    },
    /// `copied_at` is when "Copy info" was last clicked (egui time), for a short confirmation.
    About {
        copied_at: Option<f64>,
    },
    /// Help > Keyboard Shortcuts: the current bindings grouped by menu, with a filter.
    Shortcuts {
        filter: String,
    },
    /// Online update details, download progress, and restart-to-apply prompt.
    Update,
}

/// Paints a macOS Settings-style rounded gradient badge with a crisp vector glyph for each
/// tab in the Options sidebar.
fn paint_options_tab_icon(painter: &egui::Painter, rect: egui::Rect, tab: usize) {
    use egui::{Align2, Color32, FontId, Stroke, pos2, vec2};

    let w = rect.width();
    let h = rect.height();
    let c = rect.center();
    let radius = w * 0.24;

    let (top, bottom) = match tab {
        0 => (
            Color32::from_rgb(0x8E, 0x98, 0xA6),
            Color32::from_rgb(0x52, 0x5B, 0x67),
        ), // General: slate grey
        1 => (
            Color32::from_rgb(0x6C, 0xB4, 0xFF),
            Color32::from_rgb(0x1F, 0x6F, 0xEB),
        ), // Edit: sky blue
        2 => (
            Color32::from_rgb(0x57, 0xD1, 0x82),
            Color32::from_rgb(0x1F, 0x9A, 0x4E),
        ), // New Document: emerald green
        3 => (
            Color32::from_rgb(0x4E, 0xC5, 0xD4),
            Color32::from_rgb(0x1D, 0x80, 0x96),
        ), // Print: teal
        4 => (
            Color32::from_rgb(0x81, 0x8C, 0xF8),
            Color32::from_rgb(0x4F, 0x46, 0xE5),
        ), // Keys: indigo
        5 => (
            Color32::from_rgb(0xFB, 0x71, 0x85),
            Color32::from_rgb(0xE1, 0x1D, 0x48),
        ), // Spell Check: coral rose
        6 => (
            Color32::from_rgb(0xC9, 0x8B, 0xFF),
            Color32::from_rgb(0x84, 0x3F, 0xE0),
        ), // Theme Editor: violet
        _ => (
            Color32::from_rgb(0xFF, 0xB8, 0x5C),
            Color32::from_rgb(0xD9, 0x77, 0x1E),
        ), // Toolbar: warm amber
    };

    painter.add(form::gradient_rounded_rect(rect, radius, top, bottom));

    let white = Color32::WHITE;
    match tab {
        0 => {
            // Gear: ring + 8 teeth + center dot.
            let ring_r = w * 0.21;
            let stroke = Stroke::new((w * 0.09).max(1.2), white);
            painter.circle_stroke(c, ring_r, stroke);
            let tooth_stroke = Stroke::new((w * 0.095).max(1.3), white);
            for i in 0..8 {
                let angle = i as f32 * std::f32::consts::FRAC_PI_4;
                let dir = vec2(angle.cos(), angle.sin());
                painter.line_segment([c + dir * (w * 0.24), c + dir * (w * 0.34)], tooth_stroke);
            }
            painter.circle_filled(c, w * 0.07, white);
        }
        1 => {
            // Slanted pencil: body quad + triangular tip.
            let p = |x: f32, y: f32| pos2(rect.left() + w * x, rect.top() + h * y);
            let body = vec![p(0.32, 0.56), p(0.66, 0.22), p(0.78, 0.34), p(0.44, 0.68)];
            painter.add(egui::Shape::convex_polygon(body, white, Stroke::NONE));
            let tip = vec![p(0.24, 0.76), p(0.30, 0.59), p(0.41, 0.70)];
            painter.add(egui::Shape::convex_polygon(tip, white, Stroke::NONE));
        }
        2 => {
            // Document page with a folded top-right corner and a plus sign inside.
            let p = |x: f32, y: f32| pos2(rect.left() + w * x, rect.top() + h * y);
            let stroke = Stroke::new((w * 0.075).max(1.1), white);
            let outline = vec![
                p(0.26, 0.18),
                p(0.58, 0.18),
                p(0.74, 0.34),
                p(0.74, 0.82),
                p(0.26, 0.82),
            ];
            painter.add(egui::Shape::closed_line(outline, stroke));
            painter.line_segment([p(0.57, 0.19), p(0.57, 0.35)], stroke);
            painter.line_segment([p(0.57, 0.35), p(0.73, 0.35)], stroke);
            // Plus sign
            painter.line_segment([p(0.39, 0.57), p(0.61, 0.57)], stroke);
            painter.line_segment([p(0.50, 0.46), p(0.50, 0.68)], stroke);
        }
        3 => {
            // Printer: top paper tray, main body, and bottom output sheet.
            let r = |x0: f32, y0: f32, x1: f32, y1: f32| {
                egui::Rect::from_min_max(
                    pos2(rect.left() + w * x0, rect.top() + h * y0),
                    pos2(rect.left() + w * x1, rect.top() + h * y1),
                )
            };
            painter.rect_filled(r(0.32, 0.19, 0.68, 0.36), w * 0.04, white);
            painter.rect_filled(r(0.19, 0.37, 0.81, 0.64), w * 0.09, white);
            painter.rect_filled(r(0.32, 0.55, 0.68, 0.81), w * 0.04, white);
            // Paper slot line & status dot
            painter.rect_stroke(
                r(0.32, 0.55, 0.68, 0.81),
                w * 0.03,
                Stroke::new((w * 0.05).max(0.8), bottom),
                egui::StrokeKind::Inside,
            );
            painter.circle_filled(
                pos2(rect.left() + w * 0.70, rect.top() + h * 0.47),
                w * 0.045,
                bottom,
            );
        }
        4 => {
            // Keycap with "Fn".
            let cap = rect.shrink(w * 0.18);
            painter.rect_filled(cap, w * 0.11, white);
            painter.text(
                cap.center(),
                Align2::CENTER_CENTER,
                "Fn",
                FontId::proportional(h * 0.35),
                bottom,
            );
        }
        5 => {
            // Spell check: "A" above a crisp vector checkmark.
            painter.text(
                pos2(c.x, rect.top() + h * 0.36),
                Align2::CENTER_CENTER,
                "A",
                FontId::proportional(h * 0.46),
                white,
            );
            let p = |x: f32, y: f32| pos2(rect.left() + w * x, rect.top() + h * y);
            let stroke = Stroke::new((w * 0.095).max(1.3), white);
            painter.line_segment([p(0.28, 0.70), p(0.44, 0.82)], stroke);
            painter.line_segment([p(0.44, 0.82), p(0.74, 0.58)], stroke);
        }
        6 => {
            // Theme Editor: three primary colour swatches with crisp white rims.
            let dot_r = w * 0.16;
            let d = w * 0.16;
            for (offset, color) in [
                (vec2(0.0, -d), Color32::from_rgb(0xFF, 0x5F, 0x57)),
                (vec2(-d, d * 0.75), Color32::from_rgb(0x28, 0xC8, 0x40)),
                (vec2(d, d * 0.75), Color32::from_rgb(0x3B, 0x8E, 0xFF)),
            ] {
                painter.circle(c + offset, dot_r, color, Stroke::new(1.0, white));
            }
        }
        _ => {
            // Toolbar: outer frame with a top strip of three tool buttons.
            let frame = rect.shrink(w * 0.18);
            let stroke = Stroke::new((w * 0.075).max(1.1), white);
            painter.rect_stroke(frame, w * 0.09, stroke, egui::StrokeKind::Inside);
            let bar_y = frame.top() + frame.height() * 0.38;
            painter.hline(frame.x_range(), bar_y, stroke);
            let btn_y = (frame.top() + bar_y) * 0.5;
            let btn_size = vec2(w * 0.11, w * 0.09);
            for frac in [0.24, 0.50, 0.76] {
                let bx = frame.left() + frame.width() * frac;
                painter.rect_filled(
                    egui::Rect::from_center_size(pos2(bx, btn_y), btn_size),
                    w * 0.02,
                    white,
                );
            }
        }
    }
}

/// Fixed size of the Options dialog's sidebar and page area, so switching pages never resizes
/// the window.
const OPTIONS_SIZE: egui::Vec2 = egui::vec2(720.0, 440.0);

/// Index of the Keys tab in the Options dialog, opened from Help > Keyboard Shortcuts.
pub(super) const OPTIONS_KEYS_TAB: usize = 4;
pub(super) const OPTIONS_THEME_TAB: usize = 6;
pub(super) const OPTIONS_TOOLBAR_TAB: usize = 7;

/// Seconds the About dialog shows "Copied" after "Copy info".
const COPIED_SECONDS: f64 = 2.0;

/// Width of the Page Setup dialog (its height follows the content).
const PAGE_SETUP_WIDTH: f32 = 480.0;

/// Size of the Keyboard Shortcuts dialog's list, which shows the menus in two columns.
const SHORTCUTS_SIZE: egui::Vec2 = egui::vec2(760.0, 440.0);

/// Below this list width the Keyboard Shortcuts dialog uses a single column.
const SHORTCUTS_TWO_COLUMN_WIDTH: f32 = 560.0;

/// Height the Options dialog needs around its pages: title bar, separator, footer buttons
/// and margins.
const OPTIONS_CHROME_HEIGHT: f32 = 120.0;

/// Height the Keyboard Shortcuts dialog needs around its list: title bar, filter row, the
/// list's card, separators, footer buttons and margins.
const SHORTCUTS_CHROME_HEIGHT: f32 = 170.0;

/// Height a list dialog (Font, Recent Files, Window List, Temporary Macro) needs around its
/// list: title bar, filter or hint, footer buttons and margins.
const LIST_DIALOG_CHROME_HEIGHT: f32 = 150.0;

/// Height a dialog needs outside `dialog_body`: title bar, footer buttons, margins and room
/// above and below the window.
const DIALOG_CHROME_HEIGHT: f32 = 130.0;

/// Height the Font dialog needs below its list on top of `LIST_DIALOG_CHROME_HEIGHT`: the
/// size row and the note about fallback fonts.
const FONT_DIALOG_EXTRA_HEIGHT: f32 = 110.0;

/// Room kept between a dialog and the sides of the main window.
const DIALOG_SIDE_MARGIN: f32 = 48.0;

/// A fixed dialog content size, shrunk when the main window (which can be as small as
/// 400 × 300) has less room, so the footer buttons always stay inside the window. `chrome` is
/// the height the dialog needs outside this content.
fn fit_to_window(ctx: &egui::Context, size: egui::Vec2, chrome: f32) -> egui::Vec2 {
    let room = ctx.content_rect().size() - egui::vec2(DIALOG_SIDE_MARGIN, chrome);
    size.min(room).max(egui::vec2(240.0, 60.0))
}

/// First command of each menu section in `commands::ALL` (the table is ordered by menu),
/// with the menu's translation key and Traditional Chinese title.
const COMMAND_SECTIONS: &[(C, &str, &str)] = &[
    (C::New, "menu.file", "檔案(F)"),
    (C::Undo, "menu.edit", "編輯(E)"),
    (C::Find, "menu.search", "搜尋(S)"),
    (C::AlwaysOnTop, "menu.view", "檢視(V)"),
    (C::RunTempMacro, "menu.macro", "巨集(M)"),
    (C::Options, "menu.tools", "工具(T)"),
    (C::ToggleWindow, "menu.window", "視窗(W)"),
    (C::KeyboardShortcuts, "menu.help", "說明(H)"),
];

/// The compare window's keys (Tools > Compare Files), listed in Help > Keyboard Shortcuts.
/// `undo` is how the undo key is written on this platform (Ctrl+Z, ⌘Z).
fn compare_window_keys(
    lang: super::i18n::Lang,
    undo: &str,
) -> Vec<(String, Vec<egui::KeyboardShortcut>)> {
    use egui::{Key, KeyboardShortcut as K, Modifiers as M};
    let t = |key: &str, zh: &'static str| {
        super::i18n::fill(super::i18n::translate(lang, key, zh), None, Some(undo))
    };
    vec![
        (
            t("cmp.next", "下一個差異"),
            vec![K::new(M::ALT, Key::ArrowDown), K::new(M::NONE, Key::F8)],
        ),
        (
            t("cmp.prev", "上一個差異"),
            vec![K::new(M::ALT, Key::ArrowUp), K::new(M::SHIFT, Key::F8)],
        ),
        (
            t(
                "keys.cmp_merge_right",
                "合併到右側（未開啟的檔案會在分頁中開啟，變更未儲存，可用 {q} 復原）",
            ),
            vec![K::new(M::ALT, Key::ArrowRight)],
        ),
        (
            t(
                "keys.cmp_merge_left",
                "合併到左側（未開啟的檔案會在分頁中開啟，變更未儲存，可用 {q} 復原）",
            ),
            vec![K::new(M::ALT, Key::ArrowLeft)],
        ),
        (
            t("keys.cmp_scroll", "捲動"),
            vec![
                K::new(M::NONE, Key::ArrowUp),
                K::new(M::NONE, Key::ArrowDown),
                K::new(M::NONE, Key::PageUp),
                K::new(M::NONE, Key::PageDown),
            ],
        ),
        (
            t("keys.cmp_hscroll", "水平捲動"),
            vec![
                K::new(M::NONE, Key::ArrowLeft),
                K::new(M::NONE, Key::ArrowRight),
                K::new(M::NONE, Key::Home),
                K::new(M::NONE, Key::End),
            ],
        ),
        (
            t("keys.cmp_ends", "到開頭／結尾"),
            vec![K::new(M::COMMAND, Key::Home), K::new(M::COMMAND, Key::End)],
        ),
        (t("btn.close", "關閉"), vec![K::new(M::NONE, Key::Escape)]),
    ]
}

/// The labels of the text compare options: ignore blank lines, case, whitespace, newline
/// styles.
pub(super) fn compare_option_labels(lang: super::i18n::Lang) -> [String; 4] {
    let t = |key: &str, zh: &'static str| super::i18n::translate(lang, key, zh).to_string();
    [
        t("cmp.ignore_blank", "忽略空白行"),
        t("cmp.ignore_case", "忽略大小寫"),
        t("cmp.ignore_ws", "忽略空白字元差異（空格／Tab）"),
        t("cmp.ignore_eol", "忽略換行符號差異（CRLF／LF／CR）"),
    ]
}

/// Index into `COMMAND_SECTIONS` of the menu each command in `commands::ALL` belongs to,
/// in the same order, found in one pass over the table.
fn command_sections() -> Vec<usize> {
    let mut section = 0;
    commands::ALL
        .iter()
        .map(|&c| {
            if COMMAND_SECTIONS
                .get(section + 1)
                .is_some_and(|&(first, _, _)| first == c)
            {
                section += 1;
            }
            section
        })
        .collect()
}

/// Where to split blocks of the given heights into two columns: blocks stay whole and in
/// order, the left column gets at least one block, and the split makes the two columns as
/// close in height as possible.
fn column_split(heights: &[usize]) -> usize {
    let total: i64 = heights.iter().map(|&h| h as i64).sum();
    let mut left = 0i64;
    for (i, &h) in heights.iter().enumerate() {
        // Stop before a block that would make the left column overshoot by more than the
        // right column now leads.
        if i > 0 && (left + h as i64) * 2 - total > total - left * 2 {
            return i;
        }
        left += h as i64;
    }
    heights.len()
}

/// The path with the home directory shown as "~", so copied info does not reveal the user name.
pub(super) fn tilde_path(path: &std::path::Path) -> String {
    match dirs::home_dir().and_then(|home| {
        path.strip_prefix(home)
            .ok()
            .map(std::path::Path::to_path_buf)
    }) {
        Some(rest) => format!("~{}{}", std::path::MAIN_SEPARATOR, rest.display()),
        None => path.display().to_string(),
    }
}

/// 列印選項（頁面設定與選項對話框共用）
fn print_options_ui(ui: &mut egui::Ui, p: &mut PrintOptions, lang: Lang) {
    let t = |k: &str, zh: &'static str| i18n::translate(lang, k, zh);
    form::section(ui, t("print.sec.content", "列印內容"), |s| {
        s.toggle(t("print.syntax", "列印語法色彩"), &mut p.syntax_colors);
        s.toggle(t("print.lines", "列印行號"), &mut p.line_numbers);
        s.toggle(t("print.bookmarks", "列印書籤"), &mut p.bookmarks);
        s.toggle(t("print.eol", "列印行尾字元"), &mut p.end_of_line);
        s.toggle(t("print.tabs", "列印 Tab 字元"), &mut p.tab_chars);
        s.toggle(t("print.spaces", "列印空白字元"), &mut p.space_chars);
        let choices = [
            (0, t("print.none", "無")),
            (1, t("print.first", "第一頁")),
            (2, t("print.every", "每頁")),
        ];
        s.row(
            t("print.hex_header", "十六進位模式位移標頭："),
            |ui| form::segmented(ui, &mut p.hex_offset_header, &choices),
        );
    });
    let parts = [
        t("print.left", "左"),
        t("print.center", "中"),
        t("print.right", "右"),
    ];
    form::section(ui, t("print.sec.header_footer", "頁首與頁尾"), |s| {
        s.toggle(t("print.header", "頁首"), &mut p.header);
        s.body(|ui| {
            three_fields(
                ui,
                p.header,
                t("print.header", "頁首"),
                parts,
                [
                    &mut p.header_left,
                    &mut p.header_center,
                    &mut p.header_right,
                ],
            )
        });
        s.toggle(t("print.footer", "頁尾"), &mut p.footer);
        s.body(|ui| {
            three_fields(
                ui,
                p.footer,
                t("print.footer", "頁尾"),
                parts,
                [
                    &mut p.footer_left,
                    &mut p.footer_center,
                    &mut p.footer_right,
                ],
            )
        });
        // Apart from the footer fields: the variables are for the header too.
        s.space(6.0);
        s.note(t(
            "print.vars",
            "變數：%f 檔名　%p 路徑　%n 頁碼　%s 總頁數　%d 日期　%t 時間",
        ));
    });
}

/// The left, centre and right parts of a page header or footer, sharing the row equally. Each
/// shows its part (`parts`) as placeholder text and is named "`name` part" for screen readers.
fn three_fields(
    ui: &mut egui::Ui,
    enabled: bool,
    name: &str,
    parts: [&str; 3],
    fields: [&mut String; 3],
) {
    ui.add_enabled_ui(enabled, |ui| {
        ui.horizontal(|ui| {
            let width = ((ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0).floor();
            for (field, part) in fields.into_iter().zip(parts) {
                ui.add(
                    egui::TextEdit::singleline(field)
                        .desired_width(width)
                        .hint_text(part),
                )
                .accessible_name(format!("{} {part}", form::bare(name)));
            }
        });
    });
}

fn encoding_combo(ui: &mut egui::Ui, id: &str, value: &mut String) {
    egui::ComboBox::from_id_salt(id)
        .selected_text(value.as_str())
        .width(200.0)
        .show_ui(ui, |ui| {
            egui::ScrollArea::vertical()
                .max_height(320.0)
                .show(ui, |ui| {
                    for &e in ALL_ENCODINGS {
                        ui.selectable_value(value, e.to_string(), e);
                    }
                });
        });
}

fn width_options_ui(ui: &mut egui::Ui, w: &mut WidthOptions, lang: Lang) {
    let t = |k: &str, zh: &'static str| i18n::translate(lang, k, zh);
    form::section(ui, "", |s| {
        s.toggle(t("width.letters", "英文字母"), &mut w.letters);
        s.toggle(t("width.digits", "數字"), &mut w.digits);
        s.toggle(t("width.symbols", "符號"), &mut w.symbols);
        s.toggle(t("width.space", "空白"), &mut w.space);
        s.toggle(t("width.katakana", "日文片假名"), &mut w.katakana);
    });
}

impl App {
    pub fn show_dialogs(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.dialog.take() else {
            self.shown_dialog = None;
            return;
        };
        let kind = std::mem::discriminant(&dlg);
        let opened = self.shown_dialog != Some(kind);
        if opened && self.shown_dialog.is_none() {
            // The dialog takes the keyboard: typing and Enter must not keep editing the document
            // behind it, or reach the find bar.
            if let Some(focused) = ctx.memory(|m| m.focused()) {
                ctx.memory_mut(|m| m.surrender_focus(focused));
            }
        }
        // Keys are ignored on the first frame, whose Enter may be the one that opened the dialog,
        // and while a confirmation on top of it takes them.
        let ignore_keys = opened || self.confirm.is_some() || self.compare_job.is_some();
        // Esc cancels like the close button, unless it is closing a drop-down list or the
        // Options dialog is waiting for a shortcut to bind.
        let capturing = matches!(&dlg, Dialog::Options(st) if st.capturing.is_some());
        let escape = !ignore_keys
            && !capturing
            && !egui::Popup::is_any_open(ctx)
            && ctx.input(|i| i.key_pressed(Key::Escape));
        let mut open = true;
        let mut close = escape;
        // Set when a dialog hands over to another one (About → Shortcuts → Options > Keys).
        let mut switch_to: Option<Dialog> = None;
        match &mut dlg {
            Dialog::Options(st) => self.options_dialog(ctx, st, &mut open),
            Dialog::Font {
                filter,
                family,
                size,
            } => {
                let filter_hint = form::bare(self.t("font.filter", "篩選：")).to_string();
                // Named like the editor font choice in Options > General.
                let l_auto = self.tf(
                    "opt.font_auto",
                    "自動（{q}）",
                    None,
                    Some(super::fonts::BUNDLED_EDITOR_FAMILY),
                );
                let l_reset = self.t("opt.reset_editor_font_size", "重設編輯區字型大小");
                let l_no_fonts = self.t("font.none", "沒有符合的字型");
                let l_size = self.t("font.size", "大小：");
                let l_cjk = self.t("font.cjk", "中文、日文等字元若字型中沒有，會自動以系統的 CJK 字型補字。比例字型請搭配關閉「等寬模式」。");
                let (l_ok, l_cancel) = (self.t("btn.ok", "確定"), self.t("btn.cancel", "取消"));
                let fit = fit_to_window(
                    ctx,
                    egui::vec2(440.0, 260.0),
                    LIST_DIALOG_CHROME_HEIGHT + FONT_DIALOG_EXTRA_HEIGHT,
                );
                let mut apply = false;
                dialog_window(ctx, self.t("dlg.font", "字型"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, fit.x);
                        let field = form::search_field(ui, filter, &filter_hint);
                        if opened {
                            field.request_focus();
                        }
                        // One gap between every part, the same one `form::section` leaves
                        // above the size card.
                        ui.add_space(FONT_DIALOG_GAP);
                        list_card(ui, "fonts", fit.y, |ui| {
                            let f = filter.to_lowercase();
                            if f.is_empty()
                                && form::list_row(
                                    ui,
                                    egui::Role::Button,
                                    family.is_empty(),
                                    &l_auto,
                                    "",
                                )
                                .clicked()
                            {
                                family.clear();
                            }
                            let mut any = f.is_empty();
                            for name in self
                                .fonts
                                .families
                                .iter()
                                .filter(|n| f.is_empty() || n.to_lowercase().contains(&f))
                            {
                                any = true;
                                if form::list_row(ui, egui::Role::Button, name == family, name, "")
                                    .clicked()
                                {
                                    *family = name.clone();
                                }
                            }
                            if !any {
                                empty_list(ui, l_no_fonts);
                            }
                        });
                        form::section(ui, "", |s| {
                            s.row(l_size, |ui| {
                                // The same reset as the editor font size in Options.
                                if form::icon_button(ui, egui::Button::new("↺"), l_reset, l_reset)
                                    .clicked()
                                {
                                    *size = DEFAULT_EDITOR_FONT_SIZE;
                                }
                                let response = form::number_field(
                                    ui,
                                    egui::DragValue::new(size).range(6.0..=72.0).speed(0.5),
                                );
                                ui.ctx().accesskit_node_builder(response.id, |node| {
                                    node.set_label(form::bare(l_size))
                                });
                            });
                        });
                        ui.add_space(FONT_DIALOG_GAP);
                        hint(ui, l_cjk);
                        footer(ui, |ui| {
                            apply = primary_button(ui, l_ok).clicked()
                                || enter_pressed(ui, ignore_keys);
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if apply {
                    self.settings.font_family = family.clone();
                    self.settings.font_size = *size;
                    self.save_settings();
                    close = true;
                }
            }
            Dialog::PageSetup => {
                let lang = self.ui_lang();
                let l_browser = self.t("print.browser", "列印時會以瀏覽器開啟排版後的頁面，紙張大小與邊界請在瀏覽器的列印對話框中設定。");
                let l_close = self.t("btn.close", "關閉");
                dialog_window(ctx, self.t("dlg.page", "頁面設定"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, PAGE_SETUP_WIDTH));
                        dialog_body(ui, opened, |ui| {
                            print_options_ui(ui, &mut self.settings.print, lang);
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, l_browser);
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_close).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::RecentFiles { filter } => {
                let mut chosen = None;
                let filter_hint = form::bare(self.t("opt.filter", "篩選：")).to_string();
                let l_no_recent = self.t("recent.empty", "還沒有最近使用的檔案");
                let l_no_match = self.t("recent.none", "沒有符合的檔案");
                let l_close = self.t("btn.close", "關閉");
                let l_missing = self.t("confirm.create_title", "檔案不存在");
                // The current tab's file is marked like the Window List's active tab.
                let current = self.doc().path.clone();
                let fit = fit_to_window(ctx, egui::vec2(560.0, 320.0), LIST_DIALOG_CHROME_HEIGHT);
                dialog_window(ctx, self.t("dlg.recent", "最近使用的檔案"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, fit.x);
                        let field = form::search_field(ui, filter, &filter_hint);
                        // Focused only when the dialog opens, so Tab can still move on to the list.
                        if opened {
                            field.request_focus();
                        }
                        ui.add_space(6.0);
                        let f = filter.to_lowercase();
                        let matches = |p: &std::path::PathBuf| {
                            f.is_empty() || p.display().to_string().to_lowercase().contains(&f)
                        };
                        list_card(ui, "recent", fit.y, |ui| {
                            if !self.settings.recent_files.iter().any(&matches) {
                                empty_list(
                                    ui,
                                    if f.is_empty() {
                                        l_no_recent
                                    } else {
                                        l_no_match
                                    },
                                );
                            }
                            for p in self.settings.recent_files.iter().filter(|p| matches(p)) {
                                // The file name, with its folder dimmed at the right.
                                let name = p
                                    .file_name()
                                    .map(|n| n.to_string_lossy().into_owned())
                                    .unwrap_or_else(|| p.display().to_string());
                                let folder = p.parent().map(tilde_path).unwrap_or_default();
                                // A missing file is dimmed but still opens: its drive may only be
                                // disconnected, and opening it explains what is wrong.
                                let missing = !p.exists();
                                let tip = if missing {
                                    format!("{}\n{l_missing}", p.display())
                                } else {
                                    p.display().to_string()
                                };
                                if form::faded_list_row(
                                    ui,
                                    egui::Role::Button,
                                    current.as_ref() == Some(p),
                                    missing,
                                    &name,
                                    &folder,
                                )
                                .on_hover_text(tip)
                                .clicked()
                                {
                                    chosen = Some(p.clone());
                                }
                            }
                        });
                        // Enter in the filter opens the first match; Enter on a focused row opens that row.
                        if chosen.is_none()
                            && field.lost_focus()
                            && ui.input(|i| i.key_pressed(Key::Enter))
                        {
                            chosen = self
                                .settings
                                .recent_files
                                .iter()
                                .find(|p| matches(p))
                                .cloned();
                        }
                        // Enter belongs to the filter (it opens the first match), so the
                        // primary button closes on click only.
                        footer(ui, |ui| {
                            if primary_button(ui, l_close).clicked() {
                                close = true;
                            }
                        });
                    });
                if let Some(p) = chosen {
                    self.open_path(&p);
                    close = true;
                }
            }
            Dialog::FavoriteName {
                target,
                value,
                invalid,
            } => {
                let title = match *target {
                    FavTarget::NewGroup => self.t("dlg.fav_group", "新增收藏群組"),
                    FavTarget::Group(_) => self.t("dlg.fav_rename_group", "重新命名收藏群組"),
                    FavTarget::Item(..) => self.t("dlg.fav_rename_item", "重新命名收藏檔案"),
                };
                let l_name = self.t("fav.name", "名稱：");
                let l_hint = self.t(
                    "fav.name_hint",
                    "只會改變面板上顯示的名稱，不會更動磁碟上的檔案。",
                );
                let l_required = self.t("fav.name_required", "名稱不能空白。");
                let (l_ok, l_cancel) = (self.t("btn.ok", "確定"), self.t("btn.cancel", "取消"));
                // 空白名稱對檔案項目代表恢復預設顯示，只有群組名稱必填。
                let is_item = matches!(*target, FavTarget::Item(..));
                let mut ok = false;
                let mut field = None;
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 420.0));
                        let name = form::bare(l_name);
                        form::section(ui, name, |s| {
                            field = Some(s.body(|ui| {
                                let edit = ui
                                    .add(
                                        egui::TextEdit::singleline(value)
                                            .desired_width(f32::INFINITY),
                                    )
                                    .accessible_name(name);
                                // The blank-name error points at the field until it changes.
                                if edit.changed() {
                                    *invalid = false;
                                }
                                if *invalid {
                                    let visuals = ui.visuals();
                                    let width = visuals.widgets.active.bg_stroke.width.max(1.0);
                                    ui.painter().rect_stroke(
                                        edit.rect,
                                        visuals.widgets.inactive.corner_radius,
                                        egui::Stroke::new(width, visuals.error_fg_color),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                edit
                            }));
                        });
                        if opened && let Some(field) = field {
                            field.request_focus();
                        }
                        if is_item || *invalid {
                            ui.add_space(form::SECTION_GAP);
                        }
                        if is_item {
                            hint(ui, l_hint);
                        }
                        if *invalid {
                            ui.add(
                                egui::Label::new(
                                    RichText::new(l_required).color(ui.visuals().error_fg_color),
                                )
                                .wrap(),
                            );
                        }
                        footer(ui, |ui| {
                            ok = primary_button(ui, l_ok).clicked()
                                || enter_pressed(ui, ignore_keys);
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if ok {
                    if is_item || !value.trim().is_empty() {
                        self.apply_favorite_name(*target, value.as_str());
                        close = true;
                    } else {
                        *invalid = true;
                    }
                }
            }
            Dialog::Width { full, draft } => {
                let full = *full;
                let title = if full {
                    self.t("dlg.fullwidth", "依選項轉為全形")
                } else {
                    self.t("dlg.halfwidth", "依選項轉為半形")
                };
                let lang = self.ui_lang();
                // Named like Convert Encoding's action: it changes the text, it does not just
                // close the dialog.
                let l_convert = self.t("enc.convert", "轉換");
                let l_cancel = self.t("btn.cancel", "取消");
                // Says what Convert will change, as nothing else in the dialog does.
                let l_scope = if self.doc().editor.selection.is_empty() {
                    self.t("width.scope_all", "未選取文字，將轉換整份文件。")
                } else {
                    self.t("width.scope_selection", "將轉換選取的文字。")
                };
                let mut convert = false;
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 360.0));
                        dialog_body(ui, opened, |ui| {
                            width_options_ui(ui, draft, lang);
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, l_scope);
                        });
                        let any = draft.letters
                            || draft.digits
                            || draft.symbols
                            || draft.space
                            || draft.katakana;
                        footer(ui, |ui| {
                            let button = ui.add_enabled_ui(any, |ui| primary_button(ui, l_convert));
                            convert =
                                any && (button.inner.clicked() || enter_pressed(ui, ignore_keys));
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if convert {
                    self.settings.width = draft.clone();
                    let o = draft.clone();
                    let text = self.doc().editor.selected_text();
                    let all = text.is_empty();
                    let src = if all {
                        self.doc().editor.lines.join("\n")
                    } else {
                        text
                    };
                    let out = if full {
                        textops::to_fullwidth(&src, &o)
                    } else {
                        textops::to_halfwidth(&src, &o)
                    };
                    let doc = self.doc_mut();
                    if all {
                        doc.replace_all_text(&out);
                    } else {
                        let hint = doc.selection_hint();
                        doc.edit(EditKind::Other, hint, |ed| ed.replace_selection(&out));
                    }
                    close = true;
                }
            }
            Dialog::InsertNumbers => {
                let title = self.t("dlg.numbers", "插入遞增數字");
                let l_initial = self.t("num.initial", "起始值：");
                let l_step = self.t("num.step", "遞增值：");
                let l_count = self.t("num.count", "數量（無列塊選取時）：");
                let l_format = self.t("num.format", "格式：");
                let l_base = self.t("num.base", "進位：");
                let bases = [
                    (0, self.t("num.dec", "十進位")),
                    (1, self.t("num.hex", "十六進位")),
                    (2, self.t("num.oct", "八進位")),
                    (3, self.t("num.bin", "二進位")),
                ];
                let l_affix = self.t("num.affix", "前綴／後綴：");
                let l_prefix = self.t("num.prefix", "前綴");
                let l_suffix = self.t("num.suffix", "後綴");
                let l_values = self.t("num.values", "數字");
                let l_upper = self.t("num.upper", "十六進位使用大寫");
                let l_align = self.t("num.align", "對齊：");
                let aligns = [
                    (false, self.t("num.right", "靠右對齊")),
                    (true, self.t("num.left", "靠左對齊")),
                ];
                let l_pad = self.t("num.pad", "前面補零");
                let l_hint = self.t(
                    "num.hint",
                    "列塊模式下會在矩形選取的每一行插入一個數字；否則自游標處起每行插入一個。",
                );
                let (l_ok, l_cancel) = (self.t("btn.ok", "確定"), self.t("btn.cancel", "取消"));
                let mut insert = false;
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 440.0));
                        dialog_body(ui, opened, |ui| {
                            let n = &mut self.settings.numbers;
                            form::section(ui, l_values, |s| {
                                s.row(l_initial, |ui| {
                                    form::number_field(ui, egui::DragValue::new(&mut n.initial))
                                });
                                s.row(l_step, |ui| {
                                    form::number_field(ui, egui::DragValue::new(&mut n.step))
                                });
                                s.row(l_count, |ui| {
                                    form::number_field(
                                        ui,
                                        egui::DragValue::new(&mut n.total).range(1..=1_000_000),
                                    )
                                });
                            });
                            form::section(ui, l_format, |s| {
                                s.row(l_base, |ui| form::segmented(ui, &mut n.format, &bases));
                                // Only hexadecimal has letters to put in upper case.
                                s.toggle_if(n.format == 1, l_upper, &mut n.uppercase_hex);
                                // Right to left: the suffix field first, so the prefix reads first.
                                // Each says which it is, and is as wide as the number fields.
                                s.row(l_affix, |ui| {
                                    for (text, part) in
                                        [(&mut n.postfix, l_suffix), (&mut n.prefix, l_prefix)]
                                    {
                                        ui.add(
                                            egui::TextEdit::singleline(text)
                                                .desired_width(form::NUMBER_WIDTH)
                                                .hint_text(part),
                                        )
                                        .accessible_name(part);
                                    }
                                });
                                s.row(l_align, |ui| {
                                    form::segmented(ui, &mut n.align_left, &aligns)
                                });
                                s.toggle(l_pad, &mut n.zero_pad);
                            });
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, l_hint);
                        });
                        footer(ui, |ui| {
                            insert = primary_button(ui, l_ok).clicked()
                                || enter_pressed(ui, ignore_keys);
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if insert {
                    self.insert_numbers();
                    close = true;
                }
            }
            Dialog::Sort { draft } => {
                let title = self.t("dlg.sort", "排序選項");
                let l_order = self.t("sort.order", "順序：");
                let orders = [
                    (false, self.t("sort.asc", "遞增")),
                    (true, self.t("sort.desc", "遞減")),
                ];
                let l_case = self.t("sort.case", "區分大小寫");
                let l_num = self.t("sort.numeric", "依數值排序");
                let l_dup = self.t("sort.unique", "移除重複行");
                let l_go = self.t("sort.go", "排序");
                // Cancel, not Close: it drops the changes made here.
                let l_cancel = self.t("btn.cancel", "取消");
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 380.0));
                        dialog_body(ui, opened, |ui| {
                            let s = &mut *draft;
                            form::section(ui, "", |sec| {
                                sec.row(l_order, |ui| {
                                    form::segmented(ui, &mut s.descending, &orders)
                                });
                                sec.toggle(l_case, &mut s.case_sensitive);
                                sec.toggle(l_num, &mut s.numeric);
                                sec.toggle(l_dup, &mut s.remove_duplicates);
                            });
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_go).clicked() || enter_pressed(ui, ignore_keys)
                            {
                                self.settings.sort = draft.clone();
                                self.pending.push(C::SortByOptions);
                                close = true;
                            }
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::FindInFiles { query, replacement } => {
                let mut start: Option<Option<String>> = None;
                let title = self.t("dlg.find_files", "在檔案中尋找／取代");
                let l_find = self.t("fif.find", "尋找：");
                let l_rep = self.t("fif.replace", "取代為：");
                let l_what = self.t("fif.what", "搜尋內容");
                let l_scope = self.t("fif.scope", "搜尋範圍");
                let l_dir = self.t("fif.folder", "資料夾：");
                let l_browse = self.t("fif.browse", "選擇資料夾");
                let l_types = self.t("fif.types", "檔案類型：");
                let l_types_hint = self.t("fif.types_hint", "例如 *.rs;*.toml");
                let l_ex = self.t("fif.exclude", "排除：");
                let l_ex_hint = self.t("fif.exclude_hint", "例如 target;*.min.js");
                let l_sub = self.t("fif.subdirs", "包含子資料夾");
                let l_opened = self.t("fif.opened", "只在已開啟的檔案中");
                let l_match = self.t("fif.match", "比對方式");
                let l_case = self.t("fif.case", "區分大小寫");
                let l_word = self.t("fif.whole_word", "全字比對");
                let l_regex = self.t("fif.regex", "使用正規表示式（Regex）");
                let l_warn = self.t("fif.warn", "取代未開啟的檔案會直接寫入磁碟且無法復原；已開啟的檔案在編輯器中取代，可復原。");
                let l_find_all = self.t("fif.find_all", "全部尋找");
                let l_rep_all = self.t("find.replace_all", "全部取代");
                let l_close = self.t("btn.close", "關閉");
                let l_find_hist = self.t("find.history", "尋找歷史").to_string();
                let l_rep_hist = self.t("find.replace_history_tip", "取代歷史").to_string();
                let l_hist_remove = self.t("find.history_remove", "移除此紀錄").to_string();
                let l_hist_clear = self.t("find.history_clear", "清空搜尋紀錄").to_string();
                let width = dialog_width(ctx, 560.0);
                // Text fields share one width so their left edges line up too.
                let field = (width * 0.6).floor();
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, width);
                        dialog_body(ui, opened, |ui| {
                            // Each field with the same history button as the find window,
                            // at its right like the folder row's browse button.
                            let history_field =
                                |ui: &mut egui::Ui, text: &mut String, tip: &str| {
                                    let b = field_button(ui, "🕘", tip, tip);
                                    ui.add(egui::TextEdit::singleline(text).desired_width(
                                        field - ui.min_rect().width() - ui.spacing().item_spacing.x,
                                    ));
                                    b
                                };
                            let (find_hist, rep_hist) = {
                                let mut out = None;
                                form::section(ui, l_what, |s| {
                                    let f =
                                        s.row(l_find, |ui| history_field(ui, query, &l_find_hist));
                                    let r = s.row(l_rep, |ui| {
                                        history_field(ui, replacement, &l_rep_hist)
                                    });
                                    // What Replace All does to files that are not open, next
                                    // to the field it is about.
                                    s.note(l_warn);
                                    out = Some((f, r));
                                });
                                out.expect("section rows")
                            };
                            let lists = [
                                (
                                    find_hist,
                                    &mut self.fif.query_history_open,
                                    &mut self.settings.recent_finds,
                                    &mut *query,
                                ),
                                (
                                    rep_hist,
                                    &mut self.fif.replace_history_open,
                                    &mut self.settings.recent_replaces,
                                    &mut *replacement,
                                ),
                            ];
                            for (trigger, open_list, entries, text) in lists {
                                if trigger.clicked() {
                                    *open_list = !*open_list;
                                }
                                match super::find::history_dropdown(
                                    ui,
                                    &trigger,
                                    open_list,
                                    entries,
                                    &l_hist_remove,
                                    &l_hist_clear,
                                ) {
                                    super::find::HistAction::Pick(h) => *text = h,
                                    super::find::HistAction::Remove(h) => {
                                        entries.retain(|x| *x != h)
                                    }
                                    super::find::HistAction::Clear => entries.clear(),
                                    super::find::HistAction::None => {}
                                }
                            }
                            let o = &mut self.settings.find_in_files;
                            form::section(ui, l_scope, |s| {
                                s.row(l_dir, |ui| {
                                    if field_button(ui, "…", l_browse, l_browse).clicked()
                                        && let Some(d) = rfd::FileDialog::new().pick_folder()
                                    {
                                        o.directory = d.display().to_string();
                                    }
                                    ui.add(
                                        egui::TextEdit::singleline(&mut o.directory).desired_width(
                                            field
                                                - ui.min_rect().width()
                                                - ui.spacing().item_spacing.x,
                                        ),
                                    );
                                });
                                s.row(l_types, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut o.file_filter)
                                            .desired_width(field)
                                            .hint_text(l_types_hint),
                                    )
                                });
                                s.row(l_ex, |ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(&mut o.exclude_filter)
                                            .desired_width(field)
                                            .hint_text(l_ex_hint),
                                    )
                                });
                                s.toggle(l_sub, &mut o.subdirectories);
                                s.toggle(l_opened, &mut o.opened_files_only);
                            });
                            form::section(ui, l_match, |s| {
                                s.toggle(l_case, &mut self.settings.search_match_case);
                                s.toggle(l_word, &mut self.settings.search_whole_word);
                                s.toggle(l_regex, &mut self.settings.search_regex);
                            });
                        });
                        let ready = !self.fif.running && !query.is_empty();
                        footer(ui, |ui| {
                            if ui
                                .add_enabled_ui(ready, |ui| primary_button(ui, l_find_all))
                                .inner
                                .clicked()
                                || (ready && enter_pressed(ui, ignore_keys))
                            {
                                start = Some(None);
                            }
                            // Writes unopened files without undo: drawn as a risky action.
                            if ui
                                .add_enabled_ui(ready, |ui| danger_button(ui, l_rep_all))
                                .inner
                                .clicked()
                            {
                                start = Some(Some(replacement.clone()));
                            }
                            if ui.button(l_close).clicked() {
                                close = true;
                            }
                        });
                    });
                if let Some(rep) = start {
                    // Remembered in the same history lists as the find window's searches.
                    Settings::push_history(&mut self.settings.recent_finds, query.clone());
                    if let Some(r) = &rep {
                        Settings::push_history(&mut self.settings.recent_replaces, r.clone());
                    }
                    self.find.query = query.clone();
                    self.start_find_in_files(query.clone(), rep);
                }
            }
            Dialog::TempMacro { script, error } => {
                let l_hint = self.t(
                    "macro.hint",
                    "巨集為 JSON 格式的步驟清單（可由「開始錄製」產生後在此修改）：",
                );
                let (l_run, l_close) = (self.t("macro.run", "執行"), self.t("btn.close", "關閉"));
                let fit = fit_to_window(ctx, egui::vec2(560.0, 300.0), LIST_DIALOG_CHROME_HEIGHT);
                let mut run = false;
                dialog_window(ctx, self.t("dlg.macro", "執行暫存巨集"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, fit.x);
                        hint(ui, form::bare(l_hint));
                        ui.add_space(4.0);
                        // The project's fixed-height multiline box (see
                        // docs/multiline-text-input.md), in the code font, with plain Enter
                        // breaking the line as in any JSON editor.
                        let rows = ((fit.y - 24.0)
                            / ui.text_style_height(&egui::TextStyle::Monospace))
                        .floor()
                        .max(3.0) as usize;
                        let editor_id = ui.make_persistent_id("macro-script");
                        let edit = ui
                            .scope(|ui| {
                                ui.style_mut().override_text_style =
                                    Some(egui::TextStyle::Monospace);
                                form::scrolling_text_edit(
                                    ui,
                                    "macro-script",
                                    editor_id,
                                    script,
                                    "",
                                    rows,
                                    Some(egui::KeyboardShortcut::new(
                                        egui::Modifiers::NONE,
                                        egui::Key::Enter,
                                    )),
                                )
                            })
                            .inner;
                        form::field_border(ui, &edit, error.is_some());
                        // Ready to type on open: focus the box itself once it is drawn.
                        if opened {
                            edit.response.request_focus();
                        }
                        if let Some(e) = error {
                            ui.colored_label(ui.visuals().error_fg_color, e.as_str());
                        }
                        footer(ui, |ui| {
                            run = primary_button(ui, l_run).clicked()
                                || enter_pressed(ui, ignore_keys);
                            if ui.button(l_close).clicked() {
                                close = true;
                            }
                        });
                    });
                if run {
                    match super::macros::from_json(script) {
                        Ok(steps) => {
                            self.play_macro(steps);
                            close = true;
                        }
                        Err(e) => *error = Some(e),
                    }
                }
            }
            Dialog::SourceFormatter => {
                let l_opt = self.t("fmt.options", "AStyle 命令列選項：");
                let l_hint = self.t("fmt.hint", "需要系統已安裝 astyle 執行檔。選項說明請見 https://astyle.sourceforge.net/astyle.html");
                let l_close = self.t("btn.close", "關閉");
                dialog_window(ctx, self.t("dlg.formatter", "原始碼格式化設定（AStyle）"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 480.0));
                        dialog_body(ui, opened, |ui| {
                            form::section(ui, l_opt, |s| {
                                s.body(|ui| {
                                    ui.add(
                                        egui::TextEdit::singleline(
                                            &mut self.settings.astyle_options,
                                        )
                                        .code_editor()
                                        .desired_width(f32::INFINITY),
                                    )
                                });
                                s.note(l_hint);
                            });
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_close).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::PurgeHistories => {
                let l_ask = self.t("hist.ask", "要清除以下歷史紀錄嗎？");
                // Each kind with how much of it there is, so nothing is cleared unseen.
                let st = &self.settings;
                let kinds = [
                    (
                        self.t("dlg.recent", "最近使用的檔案"),
                        st.recent_files.len(),
                    ),
                    (
                        self.t("hist.finds", "搜尋與取代"),
                        st.recent_finds.len() + st.recent_replaces.len(),
                    ),
                    (self.t("hist.dirs", "資料夾"), st.recent_dirs.len()),
                    (self.t("hist.carets", "游標位置"), st.caret_positions.len()),
                ];
                let anything = kinds.iter().any(|(_, n)| *n > 0);
                let l_empty = self.t("hist.empty", "沒有可清除的歷史紀錄。");
                let l_clear = self.t("opt.clear", "清除");
                let l_done = self.t("msg.history_cleared", "已清除歷史紀錄");
                let l_cancel = self.t("btn.cancel", "取消");
                let mut clear = false;
                dialog_window(ctx, self.t("dlg.history", "清除歷史紀錄"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 380.0));
                        dialog_body(ui, opened, |ui| {
                            ui.add(egui::Label::new(l_ask).wrap());
                            form::section(ui, "", |s| {
                                for (label, n) in &kinds {
                                    s.row(label, |ui| {
                                        ui.label(form::row_label(ui, &textops::group_digits(*n)))
                                    });
                                }
                            });
                            if !anything {
                                ui.add_space(form::SECTION_GAP);
                                hint(ui, l_empty);
                            }
                        });
                        footer(ui, |ui| {
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                            clear = ui
                                .add_enabled_ui(anything, |ui| danger_button(ui, l_clear))
                                .inner
                                .clicked();
                        });
                    });
                if clear && anything {
                    self.settings.purge_history();
                    // Written now: history the user cleared must not come back after a crash.
                    self.save_settings();
                    self.set_status(l_done);
                    close = true;
                }
            }
            Dialog::ConvertEncoding { encoding, bom } => {
                let current = self.doc().encoding.name().to_string();
                let current_bom = self.doc().has_bom;
                // The "{q}" template without its value is the row label.
                let l_current = self.tf("enc.current", "目前編碼：{q}", None, Some(""));
                let l_to = self.t("enc.to", "轉換為：");
                let l_bom = self.t("opt.add_bom", "加入 BOM");
                let l_hint = self.t("enc.hint", "轉換編碼會保留文字內容，存檔時改用新編碼寫出。若只是開檔時編碼判斷錯誤，請改用「檢視 → 編碼」重新解碼。");
                let l_convert = self.t("enc.convert", "轉換");
                let l_need = self.t("enc.need_text", "請先切換到文字模式").to_string();
                let l_fail = self.t("enc.fail", "無法轉換編碼").to_string();
                let l_cancel = self.t("btn.cancel", "取消");
                let mut convert = false;
                dialog_window(ctx, self.t("dlg.encoding", "轉換檔案編碼"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 440.0));
                        dialog_body(ui, opened, |ui| {
                            form::section(ui, "", |s| {
                                // A fact about the file, in the label colour: faint text reads
                                // as unavailable.
                                s.row(&l_current, |ui| ui.label(form::row_label(ui, &current)));
                                s.row(l_to, |ui| encoding_combo(ui, "conv-enc", encoding));
                                // Always there, so the dialog keeps its height while choosing;
                                // dimmed for a target that cannot have a BOM.
                                let supports = encoding::encoding_for_name(encoding)
                                    .is_some_and(encoding::supports_bom);
                                s.toggle_if(supports, l_bom, bom);
                            });
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, l_hint);
                        });
                        // Nothing to convert while the target is the file's own encoding and BOM.
                        let target = encoding::encoding_for_name(encoding);
                        let changes = target.is_some_and(|enc| {
                            enc.name() != current
                                || (*bom && encoding::supports_bom(enc)) != current_bom
                        });
                        footer(ui, |ui| {
                            convert = ui
                                .add_enabled_ui(changes, |ui| primary_button(ui, l_convert))
                                .inner
                                .clicked()
                                || (changes && enter_pressed(ui, ignore_keys));
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if convert {
                    if let Some(enc) = encoding::encoding_for_name(encoding) {
                        let r = if self.doc().mode == EditMode::Hex {
                            Err(l_need)
                        } else {
                            self.doc_mut().convert_encoding(enc, *bom)
                        };
                        match r {
                            Ok(()) => {
                                let name = enc.name().to_string();
                                self.set_status(self.tf(
                                    "enc.done",
                                    "已轉換為 {q}，存檔時生效",
                                    None,
                                    Some(&name),
                                ));
                            }
                            Err(e) => self.message(&l_fail, e),
                        }
                    }
                    close = true;
                }
            }
            Dialog::Compare {
                left,
                right,
                binary,
            } => {
                let l_left = self.t("cmp.left", "左側檔案：");
                let l_right = self.t("cmp.right", "右側檔案：");
                let l_browse = self.t("cmp.browse", "選擇檔案");
                let l_tabs = self.t("cmp.from_tabs", "從已開啟的檔案選擇");
                let l_no_tabs = self.t("cmp.no_tabs", "沒有已開啟的檔案");
                // Saved files open in tabs, in tab order, each once.
                let mut open_files: Vec<String> = Vec::new();
                for p in self.tabs.iter().filter_map(|t| t.doc.path.as_deref()) {
                    let p = crate::core::display_path(p);
                    if !open_files.contains(&p) {
                        open_files.push(p);
                    }
                }
                let l_binary = self.t("cmp.as_binary", "以二進位（十六進位）比較");
                let l_hint = self.t("cmp.hint", "已開啟的文字檔以編輯器中的內容（含未儲存的修改）比較；二進位檔或勾選二進位比較時逐位元組比較。移到別處的行或區塊會以另一種顏色標示。");
                let l_compare = self.t("cmp.compare", "比較");
                let l_cancel = self.t("btn.cancel", "取消");
                let l_text = self.t("cmp.text_options", "文字比較");
                let l_files = self.t("cmp.files", "檔案");
                let [l_blank, l_case, l_ws, l_eol] = compare_option_labels(self.ui_lang());
                let mut text = self.compare_text_options();
                let text_before = text;
                let width = dialog_width(ctx, 560.0);
                let field = (width * 0.62).floor();
                let mut start = false;
                dialog_window(ctx, self.t("dlg.compare", "比較檔案"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, width);
                        dialog_body(ui, opened, |ui| {
                            form::section(ui, l_files, |s| {
                                for (label, path) in [(l_left, &mut *left), (l_right, &mut *right)]
                                {
                                    s.row(label, |ui| {
                                        let name = format!("{l_browse} {}", form::bare(label));
                                        if field_button(ui, "…", l_browse, &name).clicked()
                                            && let Some(p) = rfd::FileDialog::new()
                                                .set_title(l_browse)
                                                .pick_file()
                                        {
                                            *path = crate::core::display_path(&p);
                                        }
                                        // Or one of the files already open in tabs.
                                        let tabs_name = format!("{l_tabs} {}", form::bare(label));
                                        let tip = if open_files.is_empty() {
                                            l_no_tabs
                                        } else {
                                            l_tabs
                                        };
                                        let tabs = ui
                                            .add_enabled_ui(!open_files.is_empty(), |ui| {
                                                field_button(ui, "▾", tip, &tabs_name)
                                            })
                                            .inner;
                                        egui::Popup::menu(&tabs).show(|ui| {
                                            for file in &open_files {
                                                let (name, folder) =
                                                    super::compare::name_and_folder(file);
                                                let text = egui::RichText::new(format!(
                                                    "{name}    {folder}"
                                                ));
                                                if ui
                                                    .add(
                                                        egui::Button::new(text)
                                                            .selected(path == file)
                                                            .truncate(),
                                                    )
                                                    .on_hover_text(file.as_str())
                                                    .clicked()
                                                {
                                                    *path = file.clone();
                                                    ui.close();
                                                }
                                            }
                                        });
                                        let edit =
                                            ui.add(egui::TextEdit::singleline(path).desired_width(
                                                field
                                                    - ui.min_rect().width()
                                                    - ui.spacing().item_spacing.x,
                                            ));
                                        // Named by its row, so the hover text below stays a
                                        // description rather than becoming the field's name.
                                        let edit = edit.accessible_name(form::bare(label));
                                        // A long path is cut at the end, where the file name is:
                                        // show it whole on hover.
                                        if !path.is_empty() {
                                            edit.on_hover_text(path.as_str());
                                        }
                                    });
                                }
                                s.toggle(l_binary, binary);
                            });
                            // What a text comparison ignores (not used for binary comparisons).
                            // Its card is the first in this child `Ui`, so it adds no gap itself.
                            ui.add_space(form::SECTION_GAP);
                            ui.add_enabled_ui(!*binary, |ui| {
                                form::section(ui, l_text, |s| {
                                    s.toggle(&l_blank, &mut text.ignore_blank_lines);
                                    s.toggle(&l_case, &mut text.ignore_case);
                                    s.toggle(&l_ws, &mut text.ignore_whitespace);
                                    s.toggle(&l_eol, &mut text.ignore_eol);
                                });
                            });
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, l_hint);
                        });
                        let ready = !left.trim().is_empty() && !right.trim().is_empty();
                        footer(ui, |ui| {
                            start = ui
                                .add_enabled_ui(ready, |ui| primary_button(ui, l_compare))
                                .inner
                                .clicked()
                                || (ready && enter_pressed(ui, ignore_keys));
                            if ui.button(l_cancel).clicked() {
                                close = true;
                            }
                        });
                    });
                if text != text_before {
                    self.set_compare_text_options(text);
                }
                if start {
                    let (l, r, b) = (left.clone(), right.clone(), *binary);
                    close = self.start_compare(&l, &r, b);
                }
            }
            Dialog::WordCount(wc, sel) => {
                let scope = if *sel {
                    self.t("wc.selection", "（選取範圍）")
                } else {
                    self.t("wc.document", "（整份文件）")
                };
                let scope = scope.trim_matches(['（', '）', '(', ')', ' ']);
                // The totals, then what the characters are made of.
                let totals = [
                    (self.t("wc.words", "字數"), wc.words),
                    (self.t("wc.chars", "字元數（不含換行）"), wc.chars),
                    (self.t("wc.lines", "行數"), wc.lines),
                ];
                let l_kinds = self.t("wc.kinds", "字元組成");
                let kinds = [
                    (self.t("wc.spaces", "空白字元"), wc.spaces),
                    (self.t("wc.half", "半形字元"), wc.halfwidth),
                    (self.t("wc.full", "全形字元"), wc.fullwidth),
                    (self.t("wc.cjk", "中日韓文字"), wc.cjk),
                ];
                let l_close = self.t("btn.close", "關閉");
                dialog_window(ctx, self.t("dlg.words", "字數統計"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 360.0));
                        dialog_body(ui, opened, |ui| {
                            for (title, rows) in [(scope, &totals[..]), (l_kinds, &kinds[..])] {
                                form::section(ui, title, |s| {
                                    for (label, value) in rows {
                                        s.row(label, |ui| {
                                            ui.label(
                                                RichText::new(textops::group_digits(*value))
                                                    .monospace()
                                                    .strong(),
                                            )
                                        });
                                    }
                                });
                            }
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_close).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                        });
                    });
            }
            Dialog::WindowList { filter } => {
                let mut go = None;
                let mut close_ids = Vec::new();
                let l_close_one = self.t("btn.close", "關閉");
                let l_close_list = self.t("btn.close_list", "關閉清單");
                let filter_hint = form::bare(self.t("font.filter", "篩選：")).to_string();
                let l_no_match = self.t("recent.none", "沒有符合的檔案");
                let fit = fit_to_window(ctx, egui::vec2(520.0, 300.0), LIST_DIALOG_CHROME_HEIGHT);
                dialog_window(ctx, self.t("dlg.windows", "視窗清單"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, fit.x);
                        // The same filter as the other list dialogs, ready to type on open.
                        let field = form::search_field(ui, filter, &filter_hint);
                        if opened {
                            field.request_focus();
                        }
                        ui.add_space(6.0);
                        let f = filter.to_lowercase();
                        let folder_of = |t: &super::Tab| {
                            t.doc
                                .path
                                .as_ref()
                                .and_then(|p| p.parent())
                                .map(tilde_path)
                                .unwrap_or_default()
                        };
                        let matches = |t: &super::Tab| {
                            f.is_empty()
                                || t.doc.display_name().to_lowercase().contains(&f)
                                || folder_of(t).to_lowercase().contains(&f)
                        };
                        list_card(ui, "windows", fit.y, |ui| {
                            if !self.tabs.iter().any(&matches) {
                                empty_list(ui, l_no_match);
                            }
                            for (i, t) in self.tabs.iter().enumerate().filter(|(_, t)| matches(t)) {
                                let size = egui::vec2(ui.available_width(), 28.0);
                                ui.allocate_ui_with_layout(
                                    size,
                                    egui::Layout::right_to_left(egui::Align::Center),
                                    |ui| {
                                        // Named like the tab bar's close buttons; the file name tells the rows apart.
                                        let close_name =
                                            format!("{l_close_one} {}", t.doc.display_name());
                                        if form::remove_button(ui, l_close_one, &close_name)
                                            .clicked()
                                        {
                                            close_ids.push(t.doc.id);
                                        }
                                        let name = format!(
                                            "{}{}",
                                            t.doc.display_name(),
                                            if t.doc.is_modified() { " *" } else { "" }
                                        );
                                        let folder = folder_of(t);
                                        if form::list_row(
                                            ui,
                                            egui::Role::Button,
                                            i == self.active,
                                            &name,
                                            &folder,
                                        )
                                        .clicked()
                                        {
                                            go = Some(i);
                                        }
                                    },
                                );
                            }
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_close_list).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                        });
                    });
                if let Some(i) = go {
                    self.activate(i);
                }
                if !close_ids.is_empty() {
                    self.request_close(close_ids, false);
                }
            }
            Dialog::About { copied_at } => {
                let version = env!("CARGO_PKG_VERSION");
                let repo = env!("CARGO_PKG_REPOSITORY");
                let platform = format!("{} / {}", std::env::consts::OS, std::env::consts::ARCH);
                let settings_path = Settings::path()
                    .map(|p| tilde_path(&p))
                    .unwrap_or_else(|| "—".into());
                let now = ctx.input(|i| i.time);
                let copied = copied_at.is_some_and(|t| now - t < COPIED_SECONDS);
                if let Some(t) = *copied_at
                    && copied
                {
                    ctx.request_repaint_after(std::time::Duration::from_secs_f64(
                        COPIED_SECONDS - (now - t),
                    ));
                }
                let l_version = self.tf("about.version", "版本 {q}", None, Some(version));
                let l_tag = self.t(
                    "about.tagline",
                    "以 Rust 與 egui 重製的文字／十六進位編輯器。",
                );
                let l_platform = self.t("about.platform", "平台");
                let l_built = self.t("about.built_with", "使用技術");
                let l_settings = self.t("about.settings", "設定檔");
                let l_project = self.t("about.project", "專案網頁");
                // One sentence per line, so a wrap never strands part of one.
                let l_credit = self
                    .t(
                        "about.credit",
                        "原版 MadEdit 由 Alston Chen 開發。\\nMadEdit-Mod 由 Minggang Li 維護，以 GPL 授權。",
                    )
                    .replace("\\n", "\n");
                let l_assets = self.t("about.assets", "工具列圖示、簡繁對照表與拼字字典取自原版。");
                let l_copied = self.t("about.copied", "已複製");
                let l_copy_info = self.t("about.copy_info", "複製資訊");
                let l_copy = if copied { l_copied } else { l_copy_info };
                let l_keys = plain_label(&self.cmd_text(C::KeyboardShortcuts));
                let l_ok = self.t("btn.ok", "確定");
                // Plain-text summary for bug reports.
                let info = format!("MadEdit {version}\n{platform}\n{settings_path}");
                let icon = self.icons.get("app").map(|(t, _)| t.id());
                dialog_window(ctx, self.t("about.title", "關於 MadEdit"))
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, dialog_width(ctx, 440.0));
                        dialog_body(ui, opened, |ui| {
                            ui.horizontal(|ui| {
                                if let Some(id) = icon {
                                    ui.add(egui::Image::new((id, egui::vec2(56.0, 56.0))));
                                }
                                ui.vertical(|ui| {
                                    ui.label(RichText::new("MadEdit").size(24.0).strong());
                                    ui.label(RichText::new(&l_version).weak());
                                    ui.label(l_tag);
                                });
                            });
                            // The same card rows as the other dialogs, values at the right;
                            // `section` leaves the usual gap above the card.
                            form::section(ui, "", |s| {
                                s.row(l_platform, |ui| ui.label(&platform));
                                s.row(l_built, |ui| {
                                    ui.label("Rust · egui / eframe · syntect · encoding_rs")
                                });
                                s.row(l_settings, |ui| {
                                    // A long path is cut short, whole on hover; the label keeps
                                    // its room at the left.
                                    let max = ui.available_width() * 0.7;
                                    ui.scope(|ui| {
                                        ui.set_max_width(max);
                                        ui.add(egui::Label::new(&settings_path).truncate())
                                            .on_hover_text(&settings_path)
                                    })
                                    .inner
                                });
                                s.row(l_project, |ui| {
                                    ui.hyperlink_to(repo.trim_start_matches("https://"), repo)
                                });
                            });
                            ui.add_space(form::SECTION_GAP);
                            hint(ui, &l_credit);
                            // Apart from the credit, so the two notes do not read as one.
                            ui.add_space(6.0);
                            hint(ui, l_assets);
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_ok).clicked() || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                            // Secondary actions start at the left edge.
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    // As wide as its longer label, so the button beside it
                                    // stays put while "Copied" shows.
                                    let text_w = [l_copy_info, l_copied]
                                        .iter()
                                        .map(|l| {
                                            egui::WidgetText::from(*l)
                                                .into_galley(
                                                    ui,
                                                    Some(egui::TextWrapMode::Extend),
                                                    f32::INFINITY,
                                                    egui::TextStyle::Button,
                                                )
                                                .size()
                                                .x
                                        })
                                        .fold(0.0, f32::max);
                                    let min_w = text_w + 2.0 * ui.spacing().button_padding.x;
                                    if ui
                                        .add(
                                            egui::Button::new(l_copy)
                                                .min_size(egui::vec2(min_w, 0.0)),
                                        )
                                        .clicked()
                                    {
                                        ui.ctx().copy_text(info.clone());
                                        *copied_at = Some(now);
                                    }
                                    if ui.button(&l_keys).clicked() {
                                        switch_to = Some(Dialog::Shortcuts {
                                            filter: String::new(),
                                        });
                                    }
                                },
                            );
                        });
                    });
            }
            Dialog::Shortcuts { filter } => {
                let title = plain_label(&self.cmd_text(C::KeyboardShortcuts));
                let filter_hint = form::bare(self.t("opt.filter", "篩選：")).to_string();
                let l_none = self.t("keys.none", "沒有符合的快捷鍵");
                let l_customize = self.t("keys.customize", "自訂快捷鍵…");
                let l_close = self.t("btn.close", "關閉");
                let titles: Vec<String> = COMMAND_SECTIONS
                    .iter()
                    .map(|&(_, key, zh)| plain_label(self.t(key, zh)))
                    .collect();
                // Each menu with its (command name, keys one per line) rows, in menu order. The
                // filter also matches the spelled-out key names, so "ctrl" or "cmd" finds "⌘F".
                let f = filter.to_lowercase();
                let mut sections: Vec<(&str, Vec<(String, String)>)> =
                    titles.iter().map(|t| (t.as_str(), Vec::new())).collect();
                for (&c, s) in commands::ALL.iter().zip(command_sections()) {
                    let bound: Vec<&egui::KeyboardShortcut> = self
                        .bindings
                        .iter()
                        .filter(|(_, b)| *b == c)
                        .map(|(sc, _)| sc)
                        .collect();
                    if bound.is_empty() {
                        continue;
                    }
                    let name = plain_label(&self.cmd_text(c));
                    let keys: Vec<String> =
                        bound.iter().map(|sc| ctx.format_shortcut(sc)).collect();
                    let hit = f.is_empty()
                        || name.to_lowercase().contains(&f)
                        || bound.iter().zip(&keys).any(|(sc, shown)| {
                            let names = egui::ModifierNames::NAMES;
                            [
                                shown.clone(),
                                sc.format(&names, true),
                                sc.format(&names, false),
                            ]
                            .iter()
                            .any(|k| k.to_lowercase().contains(&f))
                        });
                    if hit {
                        sections[s].1.push((name, keys.join("\n")));
                    }
                }
                // The compare window's own keys: fixed, not rebindable, so not in the command table.
                let compare_title = plain_label(self.t("keys.compare", "比較視窗"));
                let mut compare_rows = Vec::new();
                let undo = ctx.format_shortcut(&egui::KeyboardShortcut::new(
                    egui::Modifiers::COMMAND,
                    egui::Key::Z,
                ));
                for (name, keys) in compare_window_keys(self.ui_lang(), &undo) {
                    let shown: Vec<String> =
                        keys.iter().map(|sc| ctx.format_shortcut(sc)).collect();
                    let names = egui::ModifierNames::NAMES;
                    let hit = f.is_empty()
                        || compare_title.to_lowercase().contains(&f)
                        || name.to_lowercase().contains(&f)
                        || keys.iter().zip(&shown).any(|(sc, s)| {
                            [s.clone(), sc.format(&names, true), sc.format(&names, false)]
                                .iter()
                                .any(|k| k.to_lowercase().contains(&f))
                        });
                    if hit {
                        compare_rows.push((name, shown.join("\n")));
                    }
                }
                sections.push((compare_title.as_str(), compare_rows));
                sections.retain(|(_, rows)| !rows.is_empty());
                // Height in lines: a command with several shortcuts takes one line per key, and
                // a menu title about two.
                let heights: Vec<usize> = sections
                    .iter()
                    .map(|(_, rows)| {
                        rows.iter()
                            .map(|(_, keys)| keys.lines().count())
                            .sum::<usize>()
                            + 2
                    })
                    .collect();
                let size = fit_to_window(ctx, SHORTCUTS_SIZE, SHORTCUTS_CHROME_HEIGHT);
                let two_columns = size.x >= SHORTCUTS_TWO_COLUMN_WIDTH;
                let split = if two_columns {
                    column_split(&heights)
                } else {
                    sections.len()
                };
                let (left, right) = sections.split_at(split);
                let show_column = |ui: &mut egui::Ui, column: &[(&str, Vec<(String, String)>)]| {
                    // Names and headings sit this far inside the striped rows.
                    const ROW_PAD: f32 = 6.0;
                    // Space between the key caps of a command with several shortcuts.
                    const CAP_GAP: f32 = 2.0;
                    let name_width = (ui.available_width() * 0.58).floor();
                    // A key cap is a monospace line inside a 1 pt margin and a 1 pt border.
                    let cap_h = ui.text_style_height(&egui::TextStyle::Monospace) + 4.0;
                    let body_h = ui.text_style_height(&egui::TextStyle::Body);
                    // The first key cap is centered in a one-line row, and the name is level
                    // with it; a command with several keys grows downward by the same inset.
                    let cap_top = ((ui.spacing().interact_size.y - cap_h) / 2.0).max(0.0);
                    let name_top = (cap_top + (cap_h - body_h) / 2.0).max(0.0);
                    let gap = ui.spacing().item_spacing.y;
                    for (i, (title, rows)) in column.iter().enumerate() {
                        // Like `form::section`: a menu's heading sits well clear of the menu
                        // above it and close to its own rows.
                        ui.add_space(if i == 0 { 4.0 } else { form::SECTION_GAP - gap });
                        ui.spacing_mut().item_spacing.y = 0.0;
                        ui.horizontal(|ui| {
                            ui.add_space(ROW_PAD);
                            ui.label(RichText::new(*title).strong());
                        });
                        ui.add_space(2.0);
                        ui.spacing_mut().item_spacing.y = gap;
                        egui::Grid::new(("keys", *title))
                            .num_columns(2)
                            .striped(true)
                            .min_col_width(ui.available_width() - name_width - 8.0)
                            .show(ui, |ui| {
                                for (cmd, keys) in rows {
                                    // Both cells are as tall as the key cap stack: the grid
                                    // centers each cell in its row, so equal heights keep the
                                    // name level with the first key cap.
                                    let n = keys.lines().count().max(1) as f32;
                                    let keys_h = 2.0 * cap_top + n * cap_h + (n - 1.0) * CAP_GAP;
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.set_width(name_width);
                                        ui.set_min_height(keys_h);
                                        ui.add_space(name_top);
                                        // A margin, not a horizontal row: that would take the
                                        // full control height and push the name down.
                                        egui::Frame::new()
                                            .inner_margin(egui::Margin {
                                                left: ROW_PAD as i8,
                                                ..Default::default()
                                            })
                                            .show(ui, |ui| {
                                                ui.add(egui::Label::new(cmd.as_str()).wrap());
                                            });
                                    });
                                    ui.vertical(|ui| {
                                        ui.spacing_mut().item_spacing.y = 0.0;
                                        ui.set_min_height(keys_h);
                                        ui.add_space(cap_top);
                                        for (i, key) in keys.lines().enumerate() {
                                            if i > 0 {
                                                ui.add_space(CAP_GAP);
                                            }
                                            form::keycap(ui, key);
                                        }
                                    });
                                    ui.end_row();
                                }
                            });
                    }
                };
                dialog_window(ctx, title)
                    .open(&mut open)
                    .resizable(false)
                    .show(ctx, |ui| {
                        begin_dialog(ui, size.x);
                        let field = form::search_field(ui, filter, &filter_hint);
                        if opened {
                            field.request_focus();
                        }
                        ui.add_space(6.0);
                        // In a card like the other list dialogs, so a row cut off at the bottom
                        // reads as the list's edge. Its fixed height keeps filtering from
                        // resizing the window.
                        let spacing_y = ui.spacing().item_spacing.y;
                        list_card(ui, "shortcuts", size.y, |ui| {
                            // `list_card` packs list rows tight; these rows keep the
                            // dialog's spacing.
                            ui.spacing_mut().item_spacing.y = spacing_y;
                            if sections.is_empty() {
                                empty_list(ui, l_none);
                            }
                            if two_columns {
                                // A clear gap, so the striped rows of the two columns do
                                // not read as one band.
                                let spacing = ui.spacing().item_spacing.x;
                                ui.spacing_mut().item_spacing.x = 16.0;
                                ui.columns(2, |cols| {
                                    for col in cols.iter_mut() {
                                        col.spacing_mut().item_spacing.x = spacing;
                                    }
                                    show_column(&mut cols[0], left);
                                    show_column(&mut cols[1], right);
                                });
                            } else {
                                show_column(ui, left);
                            }
                        });
                        footer(ui, |ui| {
                            if primary_button(ui, l_close).clicked()
                                || enter_pressed(ui, ignore_keys)
                            {
                                close = true;
                            }
                            ui.with_layout(
                                egui::Layout::left_to_right(egui::Align::Center),
                                |ui| {
                                    if ui.button(l_customize).clicked() {
                                        let options = OptionsState {
                                            tab: OPTIONS_KEYS_TAB,
                                            ..Default::default()
                                        };
                                        switch_to = Some(Dialog::Options(Box::new(options)));
                                    }
                                },
                            );
                        });
                    });
            }
            Dialog::Update => self.update_dialog(ctx, opened, ignore_keys, &mut open, &mut close),
        }
        if let Some(next) = switch_to {
            self.dialog = Some(next);
        } else if open && !close {
            self.dialog = Some(dlg);
        } else if self.dialog.is_none() {
            // Back to the document, unless an action replaced this dialog with another.
            self.focus_editor = true;
            if matches!(dlg, Dialog::Options(_)) {
                ctx.request_repaint();
            }
        }
        // The kind drawn this frame, not a replacement set meanwhile (About handing over to
        // Keyboard Shortcuts), so the replacement counts as opened on its first frame.
        self.shown_dialog = self.dialog.as_ref().map(|_| kind);
    }

    /// 插入遞增數字：列塊選取時每行一個，否則自游標處起逐行插入
    fn insert_numbers(&mut self) {
        let opts = self.settings.numbers.clone();
        let doc = self.doc_mut();
        let sel = doc.editor.selection;
        if sel.is_block() {
            let b = sel.visual_bounds(&doc.editor);
            let nums = textops::incremental_numbers(b.max_line - b.min_line + 1, &opts);
            let hint = doc.selection_hint();
            doc.edit(EditKind::Other, hint, |ed| {
                ed.delete_selection();
                for (k, l) in (b.min_line..=b.max_line).enumerate() {
                    let line_v = crate::core::editor::char_col_to_visual_col(
                        &ed.lines[l],
                        ed.line_char_count(l),
                    );
                    if line_v < b.min_vcol {
                        ed.lines[l].push_str(&" ".repeat(b.min_vcol - line_v));
                    }
                    let col = crate::core::editor::visual_col_to_char_col(&ed.lines[l], b.min_vcol);
                    let byte = crate::core::editor::char_to_byte(&ed.lines[l], col);
                    ed.lines[l].insert_str(byte, &nums[k]);
                }
                ed.clamp_caret();
            });
        } else {
            let nums = textops::incremental_numbers(opts.total.max(1), &opts);
            let head = sel.head;
            let hint = head.line..doc.editor.lines.len();
            doc.edit(EditKind::Other, hint, |ed| {
                let vcol =
                    crate::core::editor::char_col_to_visual_col(&ed.lines[head.line], head.col);
                for (k, n) in nums.iter().enumerate() {
                    let l = head.line + k;
                    if l >= ed.lines.len() {
                        ed.lines.push(String::new());
                    }
                    let line_v = crate::core::editor::char_col_to_visual_col(
                        &ed.lines[l],
                        ed.line_char_count(l),
                    );
                    if line_v < vcol {
                        ed.lines[l].push_str(&" ".repeat(vcol - line_v));
                    }
                    let col = crate::core::editor::visual_col_to_char_col(&ed.lines[l], vcol);
                    let byte = crate::core::editor::char_to_byte(&ed.lines[l], col);
                    ed.lines[l].insert_str(byte, n);
                }
                ed.clamp_caret();
            });
        }
    }

    fn theme_editor_ui(
        &self,
        ui: &mut egui::Ui,
        dark: &mut bool,
        draft: &mut Settings,
        preview: &mut syntax::SyntaxCache,
    ) {
        let choices = [
            (false, self.t("opt.theme_light", "淺色")),
            (true, self.t("opt.theme_dark", "深色")),
        ];
        let mut reset = false;
        let mut following = draft.use_plasma_colors && self.plasma_palette.is_some();
        form::section(ui, self.t("opt.sec.appearance", "外觀"), |s| {
            if self.plasma_colors_available() || draft.use_plasma_colors {
                let label = self.t("theme.use_plasma", "使用 KDE Plasma 色彩配置");
                s.row(label, |ui| {
                    form::switch(ui, &mut draft.use_plasma_colors, label);
                });
                following = draft.use_plasma_colors && self.plasma_palette.is_some();
                if draft.use_plasma_colors && !following {
                    s.note(self.t("theme.plasma_unavailable", "目前無法讀取 Plasma 色彩配置。"));
                }
            }
            let preset_label = self.t("theme.preset", "預設配色");
            s.row(preset_label, |ui| {
                if following {
                    ui.disable();
                }
                let current = draft.preset();
                let default = self.t("theme.default_preset", "MadEdit 預設");
                let width = (ui.available_width() * 0.6).min(200.0);
                let combo = egui::ComboBox::from_id_salt("theme-preset")
                    .width(width)
                    .height(240.0)
                    .truncate()
                    .selected_text(current.map_or(default, |p| p.name.as_str()))
                    .show_ui(ui, |ui| {
                        let default_clicked =
                            ui.selectable_label(current.is_none(), default).clicked();
                        let mut selection = default_clicked.then_some("");
                        for preset in theme_presets() {
                            let selected = current.is_some_and(|p| p.name == preset.name);
                            if ui.selectable_label(selected, &preset.name).clicked() {
                                selection = Some(&preset.name);
                            }
                        }
                        if let Some(name) = selection.filter(|&name| name != draft.theme_preset) {
                            draft.select_preset(name);
                        }
                    });
                ui.ctx()
                    .accesskit_node_builder(combo.response.id, |node| node.set_label(preset_label));
            });
            // A settings row centers the label and both controls vertically.
            s.row(self.t("md.preview_title", "預覽"), |ui| {
                if following {
                    ui.disable();
                }
                reset = ui.button(self.t("theme.reset", "還原預設色彩")).clicked();
                form::segmented(ui, dark, &choices);
            });
        });
        if reset {
            draft.select_preset("");
        }
        if following {
            return;
        }
        let preset = draft.preset();
        let syntax = preset.map_or("", |preset| preset.name.as_str());
        let base = preset.map_or_else(ThemeColors::default, |preset| {
            if *dark { preset.dark } else { preset.light }
        });
        let colors = if *dark {
            &mut draft.theme_colors_dark
        } else {
            &mut draft.theme_colors_light
        };
        let mut defaults = if *dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        super::apply_theme_colors(&mut defaults, &base);
        theme_color_section(
            ui,
            self.t("theme.surfaces", "背景與邊框"),
            [
                (
                    self.t("theme.panel", "面板背景"),
                    &mut colors.panel,
                    defaults.panel_fill,
                ),
                (
                    self.t("theme.window", "視窗背景"),
                    &mut colors.window,
                    defaults.window_fill,
                ),
                (
                    self.t("theme.view", "檢視背景"),
                    &mut colors.view_background,
                    defaults.text_edit_bg_color(),
                ),
                (
                    self.t("theme.view_alt", "交替背景"),
                    &mut colors.view_background_alt,
                    defaults.faint_bg_color,
                ),
                (
                    self.t("theme.border", "邊框"),
                    &mut colors.border,
                    defaults.window_stroke.color,
                ),
            ],
        );
        theme_color_section(
            ui,
            self.t("theme.controls", "控制項狀態"),
            [
                (
                    self.t("theme.control", "按鈕背景"),
                    &mut colors.control,
                    defaults.widgets.inactive.weak_bg_fill,
                ),
                (
                    self.t("theme.control_hover", "按鈕停留背景"),
                    &mut colors.control_hover,
                    defaults.widgets.hovered.weak_bg_fill,
                ),
                (
                    self.t("theme.control_pressed", "按鈕按下背景"),
                    &mut colors.control_pressed,
                    defaults.widgets.active.weak_bg_fill,
                ),
                (
                    self.t("theme.focus_outline", "鍵盤焦點外框"),
                    &mut colors.focus_outline,
                    defaults.widgets.active.bg_stroke.color,
                ),
                (
                    self.t("theme.hover_outline", "滑鼠停留外框"),
                    &mut colors.hover_outline,
                    defaults.widgets.hovered.bg_stroke.color,
                ),
            ],
        );
        theme_color_section(
            ui,
            self.t("theme.foregrounds", "文字與選取"),
            [
                (
                    self.t("theme.text", "介面文字"),
                    &mut colors.text,
                    defaults.text_color(),
                ),
                (
                    self.t("theme.view_text", "檢視文字"),
                    &mut colors.view_text,
                    base.view_text.map_or_else(
                        || defaults.text_color(),
                        |[r, g, b]| egui::Color32::from_rgb(r, g, b),
                    ),
                ),
                (
                    self.t("theme.control_text", "按鈕文字"),
                    &mut colors.control_text,
                    base.control_text
                        .map_or(defaults.widgets.inactive.fg_stroke.color, |[r, g, b]| {
                            egui::Color32::from_rgb(r, g, b)
                        }),
                ),
                (
                    self.t("theme.text_dim", "次要文字"),
                    &mut colors.text_dim,
                    defaults.weak_text_color(),
                ),
                (
                    self.t("theme.selection", "選取背景"),
                    &mut colors.selection,
                    defaults.selection.bg_fill,
                ),
                (
                    self.t("theme.text_selected", "控制項的選取文字"),
                    &mut colors.text_selected,
                    defaults.selection.stroke.color,
                ),
                (
                    self.t("theme.link", "連結文字"),
                    &mut colors.link,
                    defaults.hyperlink_color,
                ),
            ],
        );
        theme_color_section(
            ui,
            self.t("theme.status_colors", "狀態顏色"),
            [
                (
                    self.t("theme.warning", "警告文字"),
                    &mut colors.warning,
                    defaults.warn_fg_color,
                ),
                (
                    self.t("theme.danger", "錯誤文字"),
                    &mut colors.danger,
                    defaults.error_fg_color,
                ),
            ],
        );
        super::apply_theme_colors(&mut defaults, &base.with_overrides(*colors));
        ui.add_space(form::SECTION_GAP);
        let editor = syntax::theme_colors(syntax, *dark);
        let rgb = |(r, g, b)| egui::Color32::from_rgb(r, g, b);
        // Same outer shape and edges as the setting cards above; the panel color shows as the
        // card's fill around a rounded window sample.
        egui::Frame::new()
            .fill(defaults.panel_fill)
            .stroke(defaults.widgets.noninteractive.bg_stroke)
            .corner_radius(8.0)
            .inner_margin(6)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                egui::Frame::new()
                    .fill(defaults.window_fill)
                    .stroke(defaults.window_stroke)
                    .corner_radius(6.0)
                    .inner_margin(6)
                    .show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.horizontal_wrapped(|ui| {
                            ui.colored_label(
                                defaults.text_color(),
                                self.t("md.preview_title", "預覽"),
                            );
                            ui.label(
                                RichText::new(self.t("theme.selection", "選取背景"))
                                    .background_color(defaults.selection.bg_fill)
                                    .color(defaults.selection.stroke.color),
                            );
                        });
                        egui::Frame::new()
                            .fill(super::view::text_background(
                                &defaults,
                                syntax,
                                editor.background,
                            ))
                            .corner_radius(4.0)
                            .inner_margin(4)
                            .show(ui, |ui| {
                                ui.set_min_width(ui.available_width());
                                let font = egui::FontId::new(
                                    draft.font_size,
                                    egui::FontFamily::Name(super::fonts::EDITOR_FAMILY.into()),
                                );
                                let sample = [r#"let name = "MadEdit"; // 123"#.into()];
                                let spans =
                                    preview.highlight_full(&sample, 0, 1, "Rust", syntax, *dark);
                                let mut job = egui::text::LayoutJob::default();
                                if let Some(line) = spans.first() {
                                    for span in line.iter() {
                                        job.append(
                                            &span.text,
                                            0.0,
                                            egui::TextFormat::simple(
                                                font.clone(),
                                                rgb(span.color_rgb),
                                            ),
                                        );
                                    }
                                }
                                ui.label(job);
                            });
                    });
            });
    }

    fn options_dialog(&mut self, ctx: &egui::Context, st: &mut OptionsState, open: &mut bool) {
        if st.draft.is_none() {
            st.base = Some(self.settings.clone());
        }
        let draft = st.draft.get_or_insert_with(|| self.settings.clone());
        // Untouched fields follow changes made through the menus while Options is open.
        if let Some(base) = &mut st.base {
            macro_rules! follow_live {
                ($($field:ident),+ $(,)?) => {
                    $(if draft.$field == base.$field {
                        base.$field = self.settings.$field.clone();
                        draft.$field = base.$field.clone();
                    })+
                };
            }
            follow_live!(
                theme,
                use_plasma_colors,
                ui_language,
                font_family,
                ui_font_family,
                font_size,
                ui_font_size
            );
        }
        let previous_editor_size = draft.font_size;
        let previous_preset = draft.theme_preset.clone();
        let mut apply = false;
        let mut ok = false;
        let mut cancel = false;
        // 擷取快捷鍵
        if let Some(c) = st.capturing {
            let pressed = ctx.input(|i| {
                i.events.iter().find_map(|e| match e {
                    egui::Event::Key {
                        key,
                        pressed: true,
                        modifiers,
                        ..
                    } if !matches!(key, Key::Escape) => {
                        Some(egui::KeyboardShortcut::new(*modifiers, *key))
                    }
                    _ => None,
                })
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                st.capturing = None;
            } else if let Some(mut sc) = pressed.filter(commands::is_bindable) {
                // 只保留邏輯修飾鍵（macOS 的 ⌘ 視為 Ctrl）
                sc.modifiers = egui::Modifiers {
                    mac_cmd: false,
                    ..sc.modifiers
                };
                let text = commands::shortcut_to_string(&sc);
                let list = draft
                    .key_bindings
                    .entry(c.id().to_string())
                    .or_insert_with(|| {
                        c.default_keys()
                            .split('|')
                            .filter(|k| !k.is_empty())
                            .map(str::to_string)
                            .collect()
                    });
                if !list.contains(&text) {
                    list.push(text);
                }
                st.capturing = None;
            }
        }
        let lang = self.ui_lang();
        let tabs = [
            self.t("opt.general", "一般"),
            self.t("opt.edit", "編輯"),
            self.t("opt.new", "新文件"),
            self.t("opt.print", "列印"),
            self.t("opt.keys", "按鍵"),
            self.t("opt.spell", "拼字檢查"),
            self.t("opt.theme_editor", "主題編輯器"),
            self.t("opt.toolbar", "工具列"),
        ];
        let l_open = self.t("opt.open_mode", "開檔模式：");
        let l_auto = self.t("opt.open_auto", "自動（二進位檔用十六進位）");
        let l_text = self.t("opt.open_text", "文字模式");
        let l_column = self.t("opt.open_column", "列塊模式");
        let l_hex = self.t("opt.open_hex", "十六進位模式");
        // "every {n} minutes" around the auto-save interval field, in the language's own order.
        let (every_before, every_after) = self
            .t("opt.autosave_interval", "每 {n} 分鐘")
            .split_once("{n}")
            .unwrap_or(("", ""));
        let l_remove = self.t("btn.remove", "移除");
        let font_auto = self.tf(
            "opt.font_auto",
            "自動（{q}）",
            None,
            Some(super::fonts::BUNDLED_EDITOR_FAMILY),
        );
        let ui_font_auto = self.t("opt.ui_font_auto", "自動（預設）");
        let ui_fonts = self.fonts.families.clone();
        // Fixed size: the window used to shrink and grow with each page's content.
        dialog_window(ctx, self.t("dlg.options", "選項")).open(open).resizable(false).show(ctx, |ui| {
            let size = fit_to_window(ui.ctx(), OPTIONS_SIZE, OPTIONS_CHROME_HEIGHT);
            begin_dialog(ui, size.x);
            let nav_width = (size.x * 0.24).clamp(110.0, 172.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(nav_width, size.y), egui::Layout::top_down(egui::Align::LEFT), |ui| {
                    ui.set_min_size(egui::vec2(nav_width, size.y));
                    ui.spacing_mut().item_spacing.y = 2.0;
                    egui::ScrollArea::vertical().id_salt("options-nav").max_height(size.y).show(ui, |ui| {
                        for (i, name) in tabs.iter().enumerate() {
                            if form::nav_item_with_icon(ui, st.tab == i, name, |painter, rect| {
                                paint_options_tab_icon(painter, rect, i);
                            })
                            .clicked()
                                && st.tab != i
                            {
                                st.tab = i;
                                // A pending key capture would silently bind the next shortcut.
                                st.capturing = None;
                            }
                        }
                    });
                });
                // Sized separator: a plain one would take all the height on offer and the
                // auto-sized window would grow every frame.
                ui.add_sized([8.0, size.y], egui::Separator::default().vertical());
                let area = egui::ScrollArea::vertical().id_salt(st.tab).auto_shrink([false, false]).min_scrolled_height(size.y).max_height(size.y);
                // Right margin keeps the cards clear of the floating scroll bar.
                let page_margin = egui::Margin { left: 4, right: 12, top: 0, bottom: 0 };
                ui.vertical(|ui| area.show(ui, |ui| egui::Frame::new().inner_margin(page_margin).show(ui, |ui| match st.tab {
                    0 => {
                        form::section(ui, self.t("opt.sec.appearance", "外觀"), |s| {
                            s.row(self.t("opt.ui_language", "介面語言："), |ui| {
                                let current = i18n::language_choice_label(lang, draft.ui_language);
                                egui::ComboBox::from_id_salt("ui-lang").selected_text(current).width(200.0).show_ui(ui, |ui| {
                                    for choice in UiLanguage::ALL {
                                        ui.selectable_value(&mut draft.ui_language, choice, i18n::language_choice_label(lang, choice));
                                    }
                                });
                            });
                            let themes = [
                                (ThemeChoice::System, self.t("opt.theme_system", "跟隨系統")),
                                (ThemeChoice::Light, self.t("opt.theme_light", "淺色")),
                                (ThemeChoice::Dark, self.t("opt.theme_dark", "深色")),
                            ];
                            s.row(self.t("opt.theme", "介面主題："), |ui| form::segmented(ui, &mut draft.theme, &themes));
                            let toolbar_icon_label = |choice: ToolbarIconTheme| match choice {
                                ToolbarIconTheme::Aqua => self.t("opt.toolbar_icons_aqua", "經典 Aqua 3D（預設）"),
                                ToolbarIconTheme::Enamel => self.t("opt.toolbar_icons_enamel", "寶石琺瑯 3D"),
                                ToolbarIconTheme::Aluminum => self.t("opt.toolbar_icons_aluminum", "鋁合金深色玻璃 3D"),
                                ToolbarIconTheme::Classic => self.t("opt.toolbar_icons_classic", "經典像素"),
                            };
                            s.row(self.t("opt.toolbar_icons", "工具列圖示："), |ui| {
                                let current = toolbar_icon_label(draft.toolbar_icon_theme);
                                egui::ComboBox::from_id_salt("toolbar-icons").selected_text(current).width(200.0).show_ui(ui, |ui| {
                                    for choice in ToolbarIconTheme::ALL {
                                        ui.selectable_value(&mut draft.toolbar_icon_theme, choice, toolbar_icon_label(choice));
                                    }
                                });
                            });
                            let toolbar_sizes = [
                                (ToolbarIconSize::Small, self.t("opt.toolbar_size_small", "小")),
                                (ToolbarIconSize::Medium, self.t("opt.toolbar_size_medium", "中")),
                                (ToolbarIconSize::Large, self.t("opt.toolbar_size_large", "大")),
                                (ToolbarIconSize::ExtraLarge, self.t("opt.toolbar_size_xlarge", "特大")),
                            ];
                            s.row(self.t("opt.toolbar_size", "工具列大小："), |ui| form::segmented(ui, &mut draft.toolbar_icon_size, &toolbar_sizes));
                            let app_icon_label = |choice: AppIconTheme| match choice {
                                AppIconTheme::Stationery => self.t("opt.app_icon_stationery", "皮革記事本 3D（預設）"),
                                AppIconTheme::MadTeeth => self.t("opt.app_icon_mad_teeth", "經典咬牙 3D"),
                                AppIconTheme::Instrument => self.t("opt.app_icon_instrument", "鋁合金儀表 3D"),
                                AppIconTheme::Classic => self.t("opt.app_icon_classic", "經典原版"),
                            };
                            s.row(self.t("opt.app_icon", "應用程式圖示："), |ui| {
                                let current = app_icon_label(draft.app_icon_theme);
                                egui::ComboBox::from_id_salt("app-icon").selected_text(current).width(200.0).show_ui(ui, |ui| {
                                    for choice in AppIconTheme::ALL {
                                        ui.selectable_value(&mut draft.app_icon_theme, choice, app_icon_label(choice));
                                    }
                                });
                            });
                            for (label, id, auto, family) in [
                                (self.t("opt.ui_font", "介面字型："), "ui-font", ui_font_auto, &mut draft.ui_font_family),
                                (self.t("opt.editor_font", "編輯區字型："), "editor-font", font_auto.as_str(), &mut draft.font_family),
                            ] {
                                s.row(label, |ui| {
                                    let current = if family.is_empty() { auto.to_string() } else { family.clone() };
                                    let width = (ui.available_width() * 0.5).min(200.0);
                                    // `width` is only a minimum: cap the space too, so a long font
                                    // name is cut with "…" and the box lines up with the others.
                                    let size = egui::vec2(width, ui.available_height());
                                    ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                        egui::ComboBox::from_id_salt(id).selected_text(&current).truncate().width(width).show_ui(ui, |ui| {
                                            ui.selectable_value(family, String::new(), auto);
                                            for name in &ui_fonts {
                                                ui.selectable_value(family, name.clone(), name);
                                            }
                                        })
                                        .response
                                        .on_hover_text(current);
                                    });
                                });
                            }
                            for (label, reset, size, range, default) in [
                                (self.t("opt.ui_font_size", "介面字型大小："), self.t("opt.reset_ui_font_size", "重設介面字型大小"), &mut draft.ui_font_size, 10.0..=18.0, DEFAULT_UI_FONT_SIZE),
                                (self.t("opt.editor_font_size", "編輯區字型大小："), self.t("opt.reset_editor_font_size", "重設編輯區字型大小"), &mut draft.font_size, 6.0..=72.0, DEFAULT_EDITOR_FONT_SIZE),
                            ] {
                                s.row(label, |ui| {
                                    if form::icon_button(ui, egui::Button::new("↺"), reset, reset).clicked() {
                                        *size = default;
                                    }
                                    let response = form::number_field(ui, egui::DragValue::new(size).range(range).speed(0.5));
                                    ui.ctx().accesskit_node_builder(response.id, |node| node.set_label(form::bare(label)));
                                });
                            }
                        });
                        form::section(ui, self.t("opt.sec.graphics", "圖形"), |s| {
                            // macOS only uses Metal (the platform default), so hide the
                            // backend row there instead of showing a single-option control.
                            #[cfg(not(target_os = "macos"))]
                            {
                                #[cfg(windows)]
                                let default_backend_label = self.t("opt.backend_directx", "DirectX 12（預設）");
                                #[cfg(not(windows))]
                                let default_backend_label = self.t("opt.backend_auto", "自動（預設）");
                                let backends = [
                                    (GraphicsBackend::Auto, default_backend_label),
                                    (GraphicsBackend::Vulkan, self.t("opt.backend_vulkan", "Vulkan")),
                                    (GraphicsBackend::OpenGL, self.t("opt.backend_opengl", "OpenGL")),
                                ];
                                s.row(self.t("opt.graphics_backend", "圖形後端："), |ui| {
                                    form::segmented(ui, &mut draft.graphics_backend, &backends)
                                });
                            }
                            #[cfg(windows)]
                            s.toggle(
                                self.t("opt.graphics_software_fallback", "使用軟體繪製（備援）"),
                                &mut draft.graphics_software_fallback,
                            );
                            #[cfg(windows)]
                            let software_fallback = draft.graphics_software_fallback;
                            #[cfg(not(windows))]
                            let software_fallback = false;
                            let prefs = [
                                (GpuPreference::System, self.t("opt.gpu_pref_system", "跟隨系統（預設）")),
                                (GpuPreference::PowerSaving, self.t("opt.gpu_pref_saving", "省電")),
                                (GpuPreference::HighPerformance, self.t("opt.gpu_pref_high", "高效能")),
                            ];
                            s.row(self.t("opt.gpu_preference", "GPU 偏好："), |ui| {
                                let selected: &str = prefs.iter().find(|(v, _)| *v == draft.gpu_preference).map(|(_, l)| *l).unwrap_or("");
                                // A drop-down instead of a segmented control: in Spanish or
                                // French the segment labels are too wide and squeeze the row
                                // label into an ellipsis. As wide as the other drop-downs; a
                                // longer choice is cut with "…" (full text on hover).
                                let size = egui::vec2(200.0, ui.available_height());
                                ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.add_enabled_ui(!software_fallback, |ui| {
                                        egui::ComboBox::from_id_salt("gpu-pref").selected_text(selected).truncate().width(200.0).show_ui(ui, |ui| {
                                            for (value, label) in &prefs {
                                                ui.selectable_value(&mut draft.gpu_preference, *value, *label);
                                            }
                                        })
                                        .response
                                        .on_hover_text(selected);
                                    });
                                });
                            });
                            let gpu = match &self.gpu {
                                Some(g) => format!("{} ({}) - {}", g.name, g.device_type, g.backend),
                                None => self.t("opt.gpu_unknown", "（無法取得）").to_owned(),
                            };
                            s.note(&self.tf("opt.gpu_current", "目前 GPU：{q}", None, Some(&gpu)));
                            s.note(self.t("opt.gpu_hint", "建議使用連接顯示器的顯示卡；雙顯示卡筆記型電腦通常選「跟隨系統」或「省電」。"));
                            s.note(self.t("opt.graphics_restart", "變更圖形後端或 GPU 偏好後，重新啟動程式才會生效。"));
                        });
                        form::section(ui, self.t("opt.sec.open", "開啟檔案"), |s| {
                            s.row(self.t("opt.default_enc", "預設編碼："), |ui| encoding_combo(ui, "def-enc", &mut draft.default_encoding));
                            s.row(self.t("opt.fallback_enc", "備援編碼（非 UTF-8 時）："), |ui| encoding_combo(ui, "fallback-enc", &mut draft.fallback_encoding));
                            s.toggle(self.t("opt.enforce_enc", "一律使用預設編碼開檔（不自動偵測）"), &mut draft.enforce_default_encoding);
                            s.row(l_open, |ui| {
                                let open_label = match draft.open_view_mode {
                                    OpenViewMode::Auto => l_auto,
                                    OpenViewMode::Text => l_text,
                                    OpenViewMode::Column => l_column,
                                    OpenViewMode::Hex => l_hex,
                                };
                                // As wide as the other drop-downs: a longer choice is cut with "…"
                                // (full text on hover) instead of widening the box.
                                let size = egui::vec2(200.0, ui.available_height());
                                ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    egui::ComboBox::from_id_salt("open-mode").selected_text(open_label).truncate().width(200.0).show_ui(ui, |ui| {
                                        ui.selectable_value(&mut draft.open_view_mode, OpenViewMode::Auto, l_auto);
                                        ui.selectable_value(&mut draft.open_view_mode, OpenViewMode::Text, l_text);
                                        ui.selectable_value(&mut draft.open_view_mode, OpenViewMode::Column, l_column);
                                        ui.selectable_value(&mut draft.open_view_mode, OpenViewMode::Hex, l_hex);
                                    })
                                    .response
                                    .on_hover_text(open_label);
                                });
                            });
                            s.row(self.t("opt.max_mb", "文字模式檔案大小上限（MB）："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.max_text_file_mb).range(1..=4096)));
                            s.toggle(self.t("opt.auto_preview", "開啟檔案時自動顯示預覽（Markdown、SVG、圖片）"), &mut draft.auto_preview);
                        });
                        form::section(ui, self.t("opt.sec.session", "工作階段與存檔"), |s| {
                            s.toggle(self.t("opt.reload_startup", "啟動時重新開啟上次的檔案"), &mut draft.reload_files_on_startup);
                            s.toggle(self.t("opt.restore_caret", "開檔時還原上次的游標位置"), &mut draft.restore_caret_position);
                            s.toggle(self.t("opt.auto_reload", "其他程式修改時自動重新載入"), &mut draft.auto_reload_external);
                            s.note(self.t("opt.auto_reload_note", "僅在檔案沒有未儲存的修改時自動載入；有未儲存修改時仍會顯示提示。"));
                            s.toggle_with(self.t("opt.autosave_label", "自動儲存"), &mut draft.auto_save, |ui| {
                                form::number_field(ui, egui::DragValue::new(&mut draft.auto_save_minutes).range(1..=120).prefix(every_before).suffix(every_after));
                            });
                            s.toggle(self.t("opt.backup", "存檔時保留備份（檔名.bak）"), &mut draft.auto_backup);
                            s.toggle(self.t("opt.purge_exit", "結束時清除歷史紀錄"), &mut draft.purge_history_on_exit);
                        });
                        form::section(ui, self.t("opt.sec.search", "搜尋"), |s| {
                            s.row(self.t("opt.search_chars", "搜尋結果每行最多字元："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.max_search_result_chars).range(20..=1000)));
                        });
                        form::section(ui, self.t("opt.sec.updates", "線上更新"), |s| {
                            s.toggle(self.t("updates.auto", "自動檢查更新（每日）"), &mut draft.auto_check_updates);
                            let channels = [
                                (UpdateChannel::Stable, self.t("opt.update_channel_stable", "正式版（建議）")),
                                (UpdateChannel::Prerelease, self.t("opt.update_channel_prerelease", "包含預覽版")),
                            ];
                            s.row(self.t("opt.update_channel", "更新通道："), |ui| {
                                let selected: &str = channels
                                    .iter()
                                    .find(|(v, _)| *v == draft.update_channel)
                                    .map(|(_, l)| *l)
                                    .unwrap_or("");
                                let size = egui::vec2(200.0, ui.available_height());
                                ui.allocate_ui_with_layout(size, egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    egui::ComboBox::from_id_salt("update-channel")
                                        .selected_text(selected)
                                        .truncate()
                                        .width(200.0)
                                        .show_ui(ui, |ui| {
                                            for (value, label) in &channels {
                                                ui.selectable_value(&mut draft.update_channel, *value, *label);
                                            }
                                        })
                                        .response
                                        .on_hover_text(selected);
                                });
                            });
                            s.note(self.t("opt.update_channel_note", "正式版僅接收穩定發行；預覽版可能包含尚未穩定的新功能。"));
                        });
                    }
                    1 => {
                        form::section(ui, self.t("opt.sec.layout", "排版與縮排"), |s| {
                            s.row(self.t("opt.tab_size", "Tab 欄數："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.tab_size).range(1..=16)));
                            s.row(self.t("opt.indent", "縮排欄數："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.indent_size).range(1..=16)));
                            s.toggle(self.t("opt.spaces_for_tab", "以空白取代 Tab"), &mut draft.insert_spaces_for_tab);
                            s.toggle(self.t("opt.auto_indent", "自動縮排"), &mut draft.auto_indent);
                            s.row(self.t("opt.wrap_col", "依欄數換行的欄數："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.wrap_column).range(10..=1000)));
                            s.row(self.t("opt.guide", "欄位提示線位置："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.col_hint_position).range(1..=1000)));
                            s.row(self.t("opt.spacing", "行距（%）："), |ui| form::number_field(ui, egui::DragValue::new(&mut draft.line_spacing).range(100..=250)));
                            s.toggle(self.t("opt.fixed", "等寬模式"), &mut draft.fixed_width);
                            s.toggle(self.t("opt.typewriter", "打字機模式（游標保持在畫面中央）"), &mut draft.typewriter_mode);
                            s.toggle(self.t("opt.code_folding", "啟用代碼折疊（C/C++、Java、JS、Squirrel 等的 { } 區塊）"), &mut draft.code_folding);
                        });
                        form::section(ui, self.t("opt.sec.typing", "輸入"), |s| {
                            s.toggle(self.t("opt.auto_pair", "自動補全成對字元（括號、引號）"), &mut draft.auto_complete_pair);
                            s.toggle(self.t("opt.wrap_pair", "有選取時以成對字元包住選取內容"), &mut draft.wrap_selection_with_pair);
                            s.toggle(self.t("opt.fill_paste", "列塊貼上時以空白補齊短行"), &mut draft.auto_fill_column_paste);
                            s.row(self.t("opt.datetime", "日期時間格式："), |ui| ui.add(egui::TextEdit::singleline(&mut draft.date_time_format).desired_width(200.0)));
                            let preview = chrono::Local::now().format(&draft.date_time_format).to_string();
                            s.note(&self.tf("opt.date_preview", "日期預覽：{q}", None, Some(&preview)));
                        });
                        form::section(ui, self.t("opt.sec.mouse", "滑鼠"), |s| {
                            s.toggle(self.t("opt.auto_copy", "滑鼠選取後自動複製"), &mut draft.auto_copy_mouse_selection);
                            s.toggle(self.t("opt.middle_paste", "滑鼠中鍵貼上"), &mut draft.middle_click_paste);
                            s.toggle(self.t("opt.double_click", "雙擊時標示相同字詞"), &mut draft.double_click_highlight);
                        });
                    }
                    2 => {
                        form::section(ui, self.t("opt.sec.new_defaults", "新文件預設值"), |s| {
                            s.row(self.t("opt.encoding", "編碼："), |ui| encoding_combo(ui, "new-enc", &mut draft.new_doc_encoding));
                            s.toggle(self.t("opt.add_bom", "加入 BOM"), &mut draft.new_doc_bom);
                            let newlines = ["CRLF", "LF", "CR"].map(|n| (n.to_string(), n));
                            s.row(self.t("opt.newline", "換行字元："), |ui| form::segmented(ui, &mut draft.new_doc_newline, &newlines));
                            s.row(self.t("opt.syntax", "語法："), |ui| {
                                egui::ComboBox::from_id_salt("new-syntax").selected_text(draft.new_doc_syntax.as_str()).width(200.0).show_ui(ui, |ui| {
                                    egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
                                        for s in syntax::syntax_names() {
                                            ui.selectable_value(&mut draft.new_doc_syntax, s.clone(), s);
                                        }
                                    });
                                });
                            });
                        });
                    }
                    3 => print_options_ui(ui, &mut draft.print, lang),
                    4 => {
                        let hint = form::bare(self.t("opt.filter", "篩選：")).to_string();
                        form::search_field(ui, &mut st.filter, &hint);
                        ui.add_space(8.0);
                        let list_height = (size.y - 44.0).max(80.0);
                        let list_width = (ui.available_width() * 0.58).floor();
                        let column = egui::Layout::top_down(egui::Align::LEFT);
                        ui.horizontal_top(|ui| {
                            ui.allocate_ui_with_layout(egui::vec2(list_width, list_height), column, |ui| {
                                list_card(ui, "cmd-list", list_height - 8.0, |ui| {
                                    let f = st.filter.to_lowercase();
                                    for &c in commands::ALL {
                                        let label = self.cmd_text(c);
                                        if f.is_empty() || label.to_lowercase().contains(&f) || c.id().to_lowercase().contains(&f) {
                                            let keys = draft.key_bindings.get(c.id()).map(|v| v.join(", ")).unwrap_or_else(|| c.default_keys().replace('|', ", "));
                                            if form::key_row(ui, egui::Role::Button, st.selected == Some(c), &plain_label(&label), &keys).clicked() && st.selected != Some(c) {
                                                st.selected = Some(c);
                                                st.capturing = None;
                                            }
                                        }
                                    }
                                });
                            });
                            ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), list_height), column, |ui| {
                                form::card(ui, egui::Margin::same(12), |ui| {
                                    ui.set_min_height(list_height - 24.0);
                                    let Some(c) = st.selected else {
                                        ui.label(RichText::new(self.t("opt.pick_command", "請在左側選擇命令")).weak());
                                        return;
                                    };
                                    ui.label(RichText::new(plain_label(&self.cmd_text(c))).strong().size(15.0));
                                    ui.label(RichText::new(c.id()).small().weak());
                                    ui.add_space(8.0);
                                    let list: Vec<String> = draft
                                        .key_bindings
                                        .get(c.id())
                                        .cloned()
                                        .unwrap_or_else(|| c.default_keys().split('|').filter(|k| !k.is_empty()).map(str::to_string).collect());
                                    if list.is_empty() {
                                        ui.label(RichText::new(self.t("opt.no_keys", "沒有快捷鍵")).weak());
                                    }
                                    let mut remove = None;
                                    for (i, k) in list.iter().enumerate() {
                                        ui.horizontal(|ui| {
                                            form::keycap(ui, k);
                                            if form::remove_button(ui, l_remove, &format!("{l_remove} {k}")).clicked() {
                                                remove = Some(i);
                                            }
                                        });
                                    }
                                    if let Some(i) = remove {
                                        let mut l = list.clone();
                                        l.remove(i);
                                        draft.key_bindings.insert(c.id().to_string(), l);
                                    }
                                    ui.add_space(8.0);
                                    if st.capturing == Some(c) {
                                        ui.add(egui::Label::new(RichText::new(self.t("opt.press_key", "請按下新的快捷鍵（需含 Ctrl／⌘／Alt，F 鍵除外；Esc 取消）…")).color(ui.visuals().warn_fg_color)).wrap());
                                    } else {
                                        ui.horizontal_wrapped(|ui| {
                                            if ui.button(self.t("btn.add_shortcut", "新增快捷鍵…")).clicked() {
                                                st.capturing = Some(c);
                                            }
                                            if ui.button(self.t("btn.restore", "還原預設")).clicked() {
                                                draft.key_bindings.remove(c.id());
                                            }
                                        });
                                    }
                                    // 衝突提示。{n} 是另一個命令的名稱，不是數字
                                    for k in &list {
                                        for &other in commands::ALL {
                                            if other == c {
                                                continue;
                                            }
                                            let okeys: Vec<String> = draft.key_bindings.get(other.id()).cloned().unwrap_or_else(|| other.default_keys().split('|').map(str::to_string).collect());
                                            if okeys.iter().any(|o| o == k) {
                                                let name = self.cmd_text(other);
                                                let msg = self.t("opt.conflict", "{q} 也指派給「{n}」").replace("{q}", k).replace("{n}", &name);
                                                ui.add(egui::Label::new(RichText::new(msg).color(ui.visuals().error_fg_color)).wrap());
                                            }
                                        }
                                    }
                                });
                            });
                        });
                    }
                    OPTIONS_THEME_TAB => {
                        // Show the current appearance until the switch is used; only a choice
                        // made there overrides it, so the System theme keeps following the OS.
                        let mut dark = st.theme_preview_dark.unwrap_or_else(|| App::is_dark(ctx));
                        let before = dark;
                        self.theme_editor_ui(ui, &mut dark, draft, &mut st.syntax_preview);
                        if dark != before {
                            st.theme_preview_dark = Some(dark);
                        }
                    }
                    OPTIONS_TOOLBAR_TAB => {
                        let total: usize = super::menus::TOOLBAR_GROUPS.iter().map(|g| g.items.len()).sum();
                        let shown: usize = super::menus::TOOLBAR_GROUPS
                            .iter()
                            .flat_map(|g| g.items.iter())
                            .filter(|e| super::menus::toolbar_item_enabled(&draft.toolbar_items, e.id()))
                            .count();
                        form::section(ui, self.t("opt.tb.sec.quick", "快速配置"), |s| {
                            s.body(|ui| {
                                ui.horizontal_wrapped(|ui| {
                                    let summary = self
                                        .t("opt.tb.count", "已顯示 {n} / {q} 個項目")
                                        .replace("{n}", &shown.to_string())
                                        .replace("{q}", &total.to_string());
                                    ui.label(RichText::new(summary).weak());
                                    if ui.button(self.t("opt.tb.compact", "精簡常用")).clicked() {
                                        draft.toolbar_items = Some(super::menus::compact_toolbar_ids());
                                    }
                                    if ui.button(self.t("opt.tb.reset", "重設為預設")).clicked() {
                                        draft.toolbar_items = None;
                                    }
                                });
                            });
                        });
                        let is_dark = ui.visuals().dark_mode;
                        for group in super::menus::TOOLBAR_GROUPS {
                            let group_title = self.t(group.key, group.fallback);
                            form::section(ui, group_title, |s| {
                                if group.items.len() > 1 {
                                    let all_on = group
                                        .items
                                        .iter()
                                        .all(|e| super::menus::toolbar_item_enabled(&draft.toolbar_items, e.id()));
                                    s.body(|ui| {
                                        ui.horizontal(|ui| {
                                            let btn_text = if all_on {
                                                self.t("opt.tb.uncheck_group", "全部取消")
                                            } else {
                                                self.t("opt.tb.check_group", "全選此群組")
                                            };
                                            if ui.small_button(btn_text).clicked() {
                                                for entry in group.items {
                                                    super::menus::set_toolbar_item_enabled(
                                                        &mut draft.toolbar_items,
                                                        entry.id(),
                                                        !all_on,
                                                    );
                                                }
                                            }
                                        });
                                    });
                                }
                                for entry in group.items {
                                    let label = match *entry {
                                        super::menus::ToolbarEntry::Cmd { cmd, .. } => {
                                            super::commands::plain_label(&self.cmd_text(cmd))
                                        }
                                        super::menus::ToolbarEntry::EditModes => self
                                            .t("opt.tb.edit_modes", "文字 / 列塊 / 十六進位模式")
                                            .to_string(),
                                    };
                                    let mut enabled = super::menus::toolbar_item_enabled(
                                        &draft.toolbar_items,
                                        entry.id(),
                                    );
                                    let tex = self
                                        .icons
                                        .get(entry.icon())
                                        .map(|(l, d)| if is_dark { d.id() } else { l.id() });
                                    s.body(|ui| {
                                        ui.horizontal(|ui| {
                                            if ui.checkbox(&mut enabled, "").changed() {
                                                super::menus::set_toolbar_item_enabled(
                                                    &mut draft.toolbar_items,
                                                    entry.id(),
                                                    enabled,
                                                );
                                            }
                                            if let Some(tid) = tex {
                                                ui.add(egui::Image::new((tid, egui::vec2(16.0, 16.0))));
                                            }
                                            if ui
                                                .add(egui::Label::new(&label).sense(egui::Sense::click()))
                                                .clicked()
                                            {
                                                super::menus::set_toolbar_item_enabled(
                                                    &mut draft.toolbar_items,
                                                    entry.id(),
                                                    !enabled,
                                                );
                                            }
                                        });
                                    });
                                }
                            });
                        }
                    }
                    _ => {
                        form::section(ui, self.t("opt.sec.dictionary", "字典"), |s| {
                            s.row(self.t("opt.spell_lang", "字典語言："), |ui| {
                                egui::ComboBox::from_id_salt("spell-lang").selected_text(draft.spell_language.as_str()).width(200.0).show_ui(ui, |ui| {
                                    for l in spell::available_languages() {
                                        ui.selectable_value(&mut draft.spell_language, l.clone(), l);
                                    }
                                });
                            });
                            if let Some(e) = &self.spell_error {
                                s.body(|ui| ui.add(egui::Label::new(RichText::new(e).color(ui.visuals().error_fg_color)).wrap()));
                            }
                            if let Some(dir) = spell::dictionary_dirs().first() {
                                let path = tilde_path(dir);
                                s.note(&self.tf("opt.dict_dir", "可將其他語言的 Hunspell 字典（.aff 與 .dic）放到：{q}", None, Some(&path)));
                            }
                        });
                        let mut remove = None;
                        form::section(ui, self.t("opt.personal", "個人字典："), |s| {
                            if draft.personal_dictionary.is_empty() {
                                s.body(|ui| ui.label(RichText::new(self.t("opt.personal_empty", "尚未加入任何單字")).weak()));
                            }
                            for (i, w) in draft.personal_dictionary.iter().enumerate() {
                                s.row(w, |ui| {
                                    if form::remove_button(ui, l_remove, &format!("{l_remove} {w}")).clicked() {
                                        remove = Some(i);
                                    }
                                });
                            }
                        });
                        if let Some(i) = remove {
                            draft.personal_dictionary.remove(i);
                        }
                    }
                })));
            });
            footer(ui, |ui| {
                ok = primary_button(ui, self.t("btn.ok", "確定")).clicked();
                cancel = ui.button(self.t("btn.cancel", "取消")).clicked();
                apply = ui.button(self.t("btn.apply", "套用")).clicked();
            });
        });
        if ok || apply {
            let (Some(base), Some(draft)) = (&st.base, &st.draft) else {
                return;
            };
            let new = self.settings.with_edits(base, draft);
            let spell_changed = new.spell_language != self.settings.spell_language
                || new.personal_dictionary != self.settings.personal_dictionary;
            let channel_changed = new.update_channel != self.settings.update_channel;
            // A previewed editor family may already be installed. Check fixed-width
            // compatibility once the family becomes a saved preference.
            let editor_font_saved = new.font_family != self.settings.font_family;
            self.fonts_changed |= editor_font_saved;
            self.editor_font_changed |= editor_font_saved;
            self.settings = new;
            if channel_changed {
                self.updates.clear_for_channel_change();
            }
            self.rebuild_bindings();
            if spell_changed && self.settings.spell_check {
                self.load_spell();
            }
            self.save_settings();
            // Later edits are measured from what was just applied.
            st.base = Some(self.settings.clone());
            st.draft = Some(self.settings.clone());
        }
        if st.draft.as_ref().is_some_and(|draft| {
            previous_editor_size != draft.font_size || previous_preset != draft.theme_preset
        }) || self.fonts_changed
        {
            ctx.request_repaint();
        }
        if ok || cancel {
            *open = false;
        }
    }

    pub fn show_confirm(&mut self, ctx: &egui::Context) {
        let Some(confirm) = self.confirm.take() else {
            self.shown_confirm = None;
            return;
        };
        let kind = std::mem::discriminant(&confirm);
        let opened = self.shown_confirm != Some(kind);
        if opened
            && self.shown_confirm.is_none()
            && let Some(focused) = ctx.memory(|m| m.focused())
        {
            // The confirmation takes the keyboard: typing and Enter must not stay in
            // a focused input behind it, and `enter_pressed` requires no widget focus.
            ctx.memory_mut(|m| m.surrender_focus(focused));
        }
        let mut keep = true;
        let modal = egui::Modal::new(egui::Id::unique("confirm"));
        match &confirm {
            Confirm::Message { title, text } => {
                modal.show(ctx, |ui| {
                    confirm_body(ui, opened, title, &[text]);
                    // Keys are ignored on the first frame: the Enter that opened a missing recent
                    // file would otherwise dismiss its error before it is ever drawn.
                    let key = !opened
                        && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Escape));
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.ok", "確定")).clicked() || key {
                            keep = false;
                        }
                    });
                });
            }
            Confirm::ProportionalFont => {
                let mut choice = None;
                modal.show(ctx, |ui| {
                    let body = self.t("confirm.proportional_body", "目前字型為比例字型，建議關閉等寬模式。等寬模式下，m、W 等較寬的字母會與相鄰的字重疊。");
                    confirm_body(ui, opened, self.t("confirm.proportional_title", "比例字型"), &[body]);
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.fixed_off", "關閉等寬模式")).clicked()
                            || enter_pressed(ui, opened)
                        {
                            choice = Some(true);
                        }
                        if ui.button(self.t("btn.keep_fixed", "保持等寬模式")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            choice = Some(false);
                        }
                    });
                });
                if let Some(off) = choice {
                    keep = false;
                    if off {
                        self.settings.fixed_width = false;
                        self.save_settings();
                    }
                }
            }
            Confirm::Close { ids, exit } => {
                let id = ids[0];
                let Some(idx) = self.index_of(id) else {
                    let rest: Vec<u64> = ids[1..].to_vec();
                    self.confirm = if rest.is_empty() {
                        None
                    } else {
                        Some(Confirm::Close {
                            ids: rest,
                            exit: *exit,
                        })
                    };
                    if rest_empty_and_exit(&self.confirm, *exit) {
                        self.allow_close = true;
                    }
                    return;
                };
                let name = self.tabs[idx].doc.display_name();
                let mut choice = None;
                let ask = self.tf(
                    "confirm.save_ask",
                    "「{q}」已修改，要儲存嗎？",
                    None,
                    Some(&name),
                );
                modal.show(ctx, |ui| {
                    confirm_body(ui, opened, self.t("confirm.unsaved", "尚未儲存"), &[&ask]);
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.save", "儲存")).clicked()
                            || enter_pressed(ui, opened)
                        {
                            choice = Some(0);
                        }
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(2);
                        }
                        if danger_button(ui, self.t("btn.dont_save", "不儲存")).clicked() {
                            choice = Some(1);
                        }
                    });
                });
                match choice {
                    Some(0) => {
                        self.activate(idx);
                        self.active = idx;
                        if self.save_tab(idx, false) {
                            if !*exit {
                                self.close_now(id);
                            }
                            self.continue_close(ids, *exit);
                        } else if self.confirm.is_some() {
                            // 存檔需要再確認：記下關閉流程，確認後存檔成功再接續關閉
                            self.pending_close = Some((ids.clone(), *exit));
                        }
                        // 否則為使用者取消另存對話框：中止關閉
                        return;
                    }
                    Some(1) => {
                        if !*exit {
                            self.close_now(id);
                        }
                        self.continue_close(ids, *exit);
                        return;
                    }
                    Some(_) => keep = false,
                    None => {}
                }
            }
            Confirm::StopScript { name, ids, exit } => {
                // Closing while a script is running. The destructive action is
                // never the Enter default: both Enter and Escape cancel. The
                // script name was captured when the confirmation was raised.
                let text = self.tf(
                    "confirm.stop_script_text",
                    "腳本「{q}」仍在執行。關閉 MadEdit 時會先終止它，以及它啟動的所有子程序。",
                    None,
                    Some(name),
                );
                let question = self.t(
                    "confirm.stop_script_question",
                    "要停止腳本並關閉 MadEdit 嗎？",
                );
                let mut choice = None;
                modal.show(ctx, |ui| {
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.stop_script_title", "腳本仍在執行"),
                        &[&text, question],
                    );
                    footer(ui, |ui| {
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || enter_pressed(ui, opened)
                            || (!opened && ui.input(|i| i.key_pressed(Key::Escape)))
                        {
                            choice = Some(false);
                        }
                        if danger_button(
                            ui,
                            self.t("confirm.stop_script_confirm", "停止腳本並關閉"),
                        )
                        .clicked()
                        {
                            choice = Some(true);
                        }
                    });
                });
                if let Some(stop) = choice {
                    keep = false;
                    if stop {
                        // Stop only a still-running process: the script may
                        // have finished on its own while the dialog was open.
                        if self.runner.is_running() {
                            self.runner.stop();
                        }
                        let (ids, exit) = (ids.clone(), *exit);
                        self.request_close_inner(ids, exit);
                        return;
                    }
                }
            }
            Confirm::SaveLossy { id, path } => {
                let mut choice = None;
                modal.show(ctx, |ui| {
                    let body = self.t("confirm.lossy_body", "這份文件含有無法以目前編碼解碼的位元組（顯示為 �）。直接存檔會以 U+FFFD 取代，原始位元組將永久遺失。");
                    confirm_body(ui, opened, self.t("confirm.lossy_title", "存檔可能遺失資料"), &[body]);
                    hint(ui, self.t("confirm.lossy_hint", "建議先以「檢視 → 編碼」選擇正確的編碼重新解碼。"));
                    footer(ui, |ui| {
                        if ui.button(self.t("btn.cancel", "取消")).clicked() || ui.input(|i| i.key_pressed(Key::Escape)) {
                            choice = Some(false);
                        }
                        if danger_button(ui, self.t("btn.save_anyway", "仍要存檔")).clicked() {
                            choice = Some(true);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    if c {
                        let (id, path) = (*id, path.clone());
                        self.save_and_continue_close(id, path, true);
                        return;
                    }
                }
            }
            Confirm::SaveUnmappable { id, path, message } => {
                let mut choice = None;
                modal.show(ctx, |ui| {
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.unmappable_title", "無法以目前編碼存檔"),
                        &[message],
                    );
                    hint(
                        ui,
                        self.t(
                            "confirm.unmappable_hint",
                            "可改用 UTF-8 存檔，或取消後修改內容。",
                        ),
                    );
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.save_utf8", "改用 UTF-8 存檔")).clicked()
                            || enter_pressed(ui, opened)
                        {
                            choice = Some(true);
                        }
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(false);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    if c && let Some(i) = self.index_of(*id) {
                        let bom = self.tabs[i].doc.has_bom;
                        if self.tabs[i]
                            .doc
                            .convert_encoding(encoding_rs::UTF_8, bom)
                            .is_ok()
                        {
                            let (id, path) = (*id, path.clone());
                            self.save_and_continue_close(id, path, false);
                            return;
                        }
                    }
                }
            }
            Confirm::OverwriteExternal { id, path } => {
                let mut choice = None;
                modal.show(ctx, |ui| {
                    let body = self.t(
                        "confirm.external_body",
                        "磁碟上的檔案在開啟後已被修改。覆寫會遺失其他程式所做的變更。",
                    );
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.external_title", "檔案已被其他程式修改"),
                        &[body],
                    );
                    footer(ui, |ui| {
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(2);
                        }
                        if danger_button(
                            ui,
                            self.t("btn.reload_discard", "重新載入（放棄我的修改）"),
                        )
                        .clicked()
                        {
                            choice = Some(1);
                        }
                        if danger_button(ui, self.t("btn.overwrite", "覆寫")).clicked() {
                            choice = Some(0);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    let (id, path) = (*id, path.clone());
                    match c {
                        0 => {
                            self.save_and_continue_close(id, path, false);
                            return;
                        }
                        1 => self.reload_tab(id),
                        _ => {}
                    }
                }
            }
            Confirm::ReloadModified { id } => {
                let mut choice = None;
                modal.show(ctx, |ui| {
                    let body = self.t(
                        "confirm.reload_body",
                        "重新載入會放棄目前未存檔的修改，確定嗎？",
                    );
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.reload_title", "重新載入"),
                        &[body],
                    );
                    footer(ui, |ui| {
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(false);
                        }
                        if danger_button(ui, self.t("btn.reload", "重新載入")).clicked() {
                            choice = Some(true);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    if c {
                        self.reload_tab(*id);
                    }
                }
            }
            Confirm::CreateNew { path } => {
                let mut choice = None;
                let name = crate::core::display_path(path);
                let body = self.tf(
                    "confirm.create_body",
                    "「{q}」不存在，是否要建立新的檔案？",
                    None,
                    Some(&name),
                );
                modal.show(ctx, |ui| {
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.create_title", "檔案不存在"),
                        &[&body],
                    );
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.create", "建立")).clicked()
                            || enter_pressed(ui, opened)
                        {
                            choice = Some(true);
                        }
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(false);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    if c {
                        self.create_new_file(path.clone());
                    }
                    // 已詢問的路徑移出佇列，其餘的稍後繼續詢問
                    if let Some(pos) = self.pending_create.iter().position(|p| p == path) {
                        self.pending_create.remove(pos);
                    }
                }
            }
            Confirm::LargeCompare { paths, binary, big } => {
                let mut choice = None;
                let name = crate::core::display_path(big);
                let body = self.tf(
                    "confirm.large_compare_body",
                    "「{q}」超過 10 MiB，比較可能需要較長的時間，將在背景進行。仍要比較嗎？",
                    None,
                    Some(&name),
                );
                modal.show(ctx, |ui| {
                    confirm_body(
                        ui,
                        opened,
                        self.t("confirm.large_compare_title", "檔案較大"),
                        &[&body],
                    );
                    footer(ui, |ui| {
                        if primary_button(ui, self.t("btn.compare_anyway", "仍要比較")).clicked()
                            || enter_pressed(ui, opened)
                        {
                            choice = Some(true);
                        }
                        if ui.button(self.t("btn.cancel", "取消")).clicked()
                            || ui.input(|i| i.key_pressed(Key::Escape))
                        {
                            choice = Some(false);
                        }
                    });
                });
                if let Some(c) = choice {
                    keep = false;
                    if c {
                        self.start_compare_job(paths.clone(), *binary);
                    }
                }
            }
        }
        if keep && self.confirm.is_none() {
            self.confirm = Some(confirm);
        } else if !keep && self.confirm.is_none() {
            // 確認視窗已關閉且沒有後續確認（取消、重新載入或存檔失敗）：中止暫存的關閉流程
            self.pending_close = None;
            // 取消關閉流程時，收藏群組的「取代開啟」也不進行
            self.pending_open_group = None;
            // 還有其他等待詢問是否建立的檔案時，繼續問下一個
            if let Some(next) = self.pending_create.first() {
                self.confirm = Some(Confirm::CreateNew { path: next.clone() });
            }
        }
        self.shown_confirm = self.confirm.as_ref().map(|_| kind);
    }

    /// The modal shown while a large comparison runs in the background (see
    /// `App::start_compare_job`). Returns true when it is cancelled: its Cancel button, Escape,
    /// or a click outside it.
    pub(super) fn compare_progress(&self, ctx: &egui::Context, names: &str) -> bool {
        let mut cancel = false;
        let resp = egui::Modal::new(egui::Id::unique("compare-progress")).show(ctx, |ui| {
            confirm_body(ui, false, self.t("cmp.running", "比較中…"), &[names]);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(self.t("cmp.running_hint", "正在背景比較檔案，請稍候"));
            });
            footer(ui, |ui| {
                cancel = ui.button(self.t("btn.cancel", "取消")).clicked();
            });
        });
        cancel || resp.should_close()
    }

    /// 存檔；若關閉流程正等待這份文件存檔，成功後接續關閉
    fn save_and_continue_close(
        &mut self,
        id: u64,
        path: Option<std::path::PathBuf>,
        allow_lossy: bool,
    ) {
        if !self.save_with(id, path, allow_lossy) {
            return;
        }
        if let Some((ids, exit)) = self.pending_close.take_if(|(ids, _)| ids[0] == id) {
            if !exit {
                self.close_now(id);
            }
            self.continue_close(&ids, exit);
        }
    }

    /// 處理完一份文件後，繼續詢問下一份；全部處理完且為結束程式時允許關閉
    fn continue_close(&mut self, ids: &[u64], exit: bool) {
        let rest: Vec<u64> = ids[1..].to_vec();
        if rest.is_empty() {
            if exit {
                self.allow_close = true;
            }
        } else {
            self.confirm = Some(Confirm::Close { ids: rest, exit });
        }
    }
}

fn rest_empty_and_exit(next: &Option<Confirm>, exit: bool) -> bool {
    next.is_none() && exit
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `COMMAND_SECTIONS` relies on the command table being ordered by menu; a command added
    /// above a section's first entry would silently land in the previous menu.
    #[test]
    fn test_commands_fall_into_their_menu() {
        let sections = command_sections();
        let section_of = |c: C| sections[commands::ALL.iter().position(|&a| a == c).unwrap()];
        let expected = [
            (C::Save, 0),
            (C::Paste, 1),
            (C::Replace, 2),
            (C::HexMode, 3),
            (C::PlayRecMacro, 4),
            (C::WordCount, 5),
            (C::WindowList, 6),
            (C::SwitchLastTab, 6),
            (C::About, 7),
        ];
        for (c, s) in expected {
            assert_eq!(
                section_of(c),
                s,
                "{c:?} is listed under {}",
                COMMAND_SECTIONS[section_of(c)].2
            );
        }
        for (i, &(first, _, _)) in COMMAND_SECTIONS.iter().enumerate() {
            assert_eq!(section_of(first), i, "{first:?} must start its own section");
        }
    }

    #[test]
    fn test_column_split_balances_whole_blocks() {
        assert_eq!(column_split(&[10, 10, 10, 10]), 2);
        assert_eq!(column_split(&[30, 5, 5, 5, 5]), 1);
        assert_eq!(column_split(&[5, 5, 5, 5, 30]), 4);
        assert_eq!(
            column_split(&[50, 1]),
            1,
            "the left column always gets a block"
        );
        assert_eq!(column_split(&[7]), 1);
        assert_eq!(column_split(&[]), 0);
    }

    #[test]
    fn test_tilde_path_hides_the_home_directory() {
        let Some(home) = dirs::home_dir() else { return };
        let shown = tilde_path(&home.join("cfg").join("settings.json"));
        assert!(
            shown.starts_with('~') && shown.ends_with("settings.json"),
            "{shown}"
        );
        assert!(!shown.contains(&*home.to_string_lossy()));
        let elsewhere = std::path::Path::new("/opt/madedit/settings.json");
        assert_eq!(tilde_path(elsewhere), elsewhere.display().to_string());
    }
}
