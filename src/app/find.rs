//! 搜尋／取代列與跳行列：文字模式以行為單位比對（Regex），十六進位模式比對位元組

use std::hash::{Hash, Hasher};

use eframe::egui::{self, Key, RichText, Role, WidgetInfo};

use super::commands::{C, plain_label};
use super::{App, Confirm, form};
use crate::core::document::EditKind;
use crate::core::editor::TextPosition;
use crate::core::encoding;
use crate::core::fold::FoldRange;
use crate::core::model::EditMode;
use crate::core::search::{self, RegexFlavor, SearchError, SearchOptions, SearchRegex};
use crate::core::settings::SearchScope;

/// 「只在選取範圍內」缺少一般選取範圍時的提示（繁體中文原文；譯文鍵 `find.in_selection_need_range`）
const NEED_RANGE: &str = "「只在選取範圍內」需要先選取文字（不支援欄位選取）";

/// The regex flavor combo's items: proper nouns, so they are not translated.
fn flavor_label(f: RegexFlavor) -> &'static str {
    match f {
        RegexFlavor::UltraEdit => "UltraEdit",
        RegexFlavor::Perl => "Perl",
        RegexFlavor::Unix => "Unix",
    }
}

#[derive(Default)]
pub struct FindBar {
    pub visible: bool,
    pub replace: bool,
    pub query: String,
    pub replacement: String,
    /// 以十六進位位元組搜尋
    pub hex: bool,
    pub focus: bool,
    pub info: Option<String>,
    /// 「正則產生器」彈層是否展開（查找框／取代框各一）
    pub find_generator_open: bool,
    pub replace_generator_open: bool,
    /// 下一幀套用的產生器插入：(true＝插入取代框, 插入的文字)。
    /// 產生器列被點擊時記下，於下一幀繪製輸入框「之前」插到游標處（繪製後不插文本）。
    pub(crate) pending_generator: Option<(bool, String)>,
    /// 兩個輸入框上一幀的 id（套用插入與定位游標用）
    pub(crate) query_edit_id: Option<egui::Id>,
    pub(crate) replace_edit_id: Option<egui::Id>,
    /// 「過濾行」已套用的狀態：(文件 id, counts_key, Show 方向, 光標行)。
    /// key 變化（含移動游標）即重算；關閉過濾／關閉視窗時還原該分頁的摺疊狀態。
    pub(crate) filter_applied: Option<(u64, u64, bool, usize)>,
    /// The selection the user made when "Selected text" scope began being used,
    /// tagged with the document id and version it was made in: the first search
    /// after a new user selection (a left-click selection in the text or
    /// gutter, or Select All) re-arms the scope from the live selection, and
    /// any document change (an edit bumps the version; another tab has another
    /// id) forgets it so a stale range is never applied. A replacement inside
    /// the scope resizes the remembered end so the range keeps covering the
    /// remaining unreplaced matches; when no match remains inside it the scope
    /// is dropped entirely.
    pub(crate) selection_scope: Option<(u64, u64, TextPosition, TextPosition)>,
    /// The match last selected by a search in the "Selected text" scope: the
    /// `scope_itself` start rule needs it, so a scope that happens to equal
    /// one match does not rest on that match forever. Written by
    /// `select_found`, cleared when a scope is armed or finished; it no longer
    /// takes part in arming (see `arm_scope_from_selection`).
    pub(crate) selection_scope_last_match: Option<(TextPosition, TextPosition)>,
    /// 搜尋／取代歷史下拉是否展開
    pub history_open: bool,
    pub replace_history_open: bool,
    /// 標題欄快速搜尋框的歷史下拉是否展開
    pub quick_history_open: bool,
    /// 「選項」齒輪展開的底部選項區
    pub options_open: bool,
    /// 記憶位置是否已在本輪彈出時應用過（只應用一次，否則會和拖動互相搶位置）
    pub pos_applied: bool,
    pub(crate) live: LiveSearch,
}

/// 歷史下拉的選擇結果
pub(super) enum HistAction {
    None,
    /// 選了某一筆歷史
    Pick(String),
    /// 移除某一筆歷史
    Remove(String),
    /// 清空全部歷史
    Clear,
}

/// `text` on one line for display, with line breaks written as `\n`: a history entry or a
/// query inside a message must never break the row it is drawn on.
pub(super) fn shown_one_line(text: &str) -> String {
    text.replace("\r\n", "\\n")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}

/// A query for a status message: on one line, and no longer than a few dozen characters.
fn short_query(query: &str) -> String {
    const MAX_CHARS: usize = 60;
    let flat = shown_one_line(query);
    if flat.chars().count() <= MAX_CHARS {
        return flat;
    }
    flat.chars()
        .take(MAX_CHARS)
        .chain(std::iter::once('…'))
        .collect()
}

/// 歷史下拉彈層：錨定觸發鈕（標籤列右端的時鐘鈕，仿 UE）向下展開；
/// 每列右端 hover 紅色「×」移除單筆，底部「清空」。選取、移除或清空後自動收起。
pub(super) fn history_dropdown(
    ui: &egui::Ui,
    trigger: &egui::Response,
    open: &mut bool,
    entries: &[String],
    remove_label: &str,
    clear_label: &str,
) -> HistAction {
    history_popup(
        ui,
        trigger,
        open,
        None,
        HISTORY_WIDTH,
        entries,
        remove_label,
        clear_label,
    )
}

/// 單行輸入框（標題欄快速查找）的歷史下拉：細線 chevron 疊在框內右端，彈層與框同寬。
pub(super) fn history_chevron_dropdown(
    ui: &mut egui::Ui,
    id_salt: &str,
    field: egui::Rect,
    open: &mut bool,
    entries: &[String],
    tooltip: &str,
    remove_label: &str,
    clear_label: &str,
) -> HistAction {
    use egui::{Pos2, Shape, Stroke};
    let chev_rect = egui::Rect::from_center_size(
        egui::pos2(field.right() - 14.0, field.center().y),
        egui::vec2(22.0, field.height()),
    );
    let resp = ui
        .interact(chev_rect, ui.scope_id().with(id_salt), egui::Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let hovered = resp.hovered();
    let clicked = resp.clicked();
    resp.clone()
        .widget_info(|| WidgetInfo::labeled(Role::Button, true, tooltip));
    resp.clone().on_hover_text(tooltip);
    let weak = ui.visuals().widgets.noninteractive.text_color();
    let strong = ui.visuals().text_color();
    let stroke = Stroke::new(1.5, if hovered { strong } else { weak });
    let (cx, cy) = (chev_rect.center().x, chev_rect.center().y);
    ui.painter().add(Shape::line_segment(
        [Pos2::new(cx - 4.0, cy - 2.0), Pos2::new(cx, cy + 2.0)],
        stroke,
    ));
    ui.painter().add(Shape::line_segment(
        [Pos2::new(cx, cy + 2.0), Pos2::new(cx + 4.0, cy - 2.0)],
        stroke,
    ));
    if clicked {
        *open = !*open;
    }
    history_popup(
        ui,
        &resp,
        open,
        Some(field),
        field.width() - 8.0,
        entries,
        remove_label,
        clear_label,
    )
}

/// The popup of a history dropdown, anchored to `trigger` and `width` points wide; with an
/// `anchor` field it also takes that field's width limit and a compact frame. A history
/// without entries never opens, and any action closes it.
fn history_popup(
    ui: &egui::Ui,
    trigger: &egui::Response,
    open: &mut bool,
    anchor: Option<egui::Rect>,
    width: f32,
    entries: &[String],
    remove_label: &str,
    clear_label: &str,
) -> HistAction {
    if !*open || entries.is_empty() {
        if entries.is_empty() {
            *open = false;
        }
        return HistAction::None;
    }
    let mut popup = egui::Popup::from_toggle_button_response(trigger)
        .open_bool(open)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside);
    if let Some(field) = anchor {
        popup = popup.anchor(field).frame(
            egui::Frame::popup(&ui.ctx().global_style())
                .inner_margin(egui::Margin::symmetric(4, 5)),
        );
    }
    let action = popup
        .show(|ui| {
            ui.set_min_width(width);
            if anchor.is_some() {
                ui.set_max_width(width);
            }
            history_list(ui, width, entries, remove_label, clear_label)
        })
        .map(|r| r.inner)
        .unwrap_or(HistAction::None);
    if !matches!(action, HistAction::None) {
        *open = false;
    }
    action
}

/// The rows of a history dropdown, `width` points wide: one row per entry, a red "×" at the
/// right end while the row is hovered to remove that entry, and a "clear" row at the bottom.
/// 紅 × 樣式拷貝自收藏列表的移除鈕。
fn history_list(
    ui: &mut egui::Ui,
    width: f32,
    entries: &[String],
    remove_label: &str,
    clear_label: &str,
) -> HistAction {
    let mut action = HistAction::None;
    let body = egui::TextStyle::Body.resolve(ui.style());
    const CLOSE_W: f32 = 20.0;
    for entry in entries {
        let (rect, response) =
            ui.allocate_exact_size(egui::vec2(width, HISTORY_ROW_HEIGHT), egui::Sense::click());
        response.widget_info(|| WidgetInfo::labeled(Role::Button, true, entry));
        // 指標在整行範圍內即整行 hover：文字與「×」一起亮（× 的熱區疊在行內，不能只看 response.hovered）
        let row_hovered = ui.rect_contains_pointer(rect);
        let mut removed = false;
        if ui.is_rect_visible(rect) {
            if row_hovered {
                ui.painter()
                    .rect_filled(rect, 4.0, ui.visuals().widgets.hovered.weak_bg_fill);
            }
            let shown = shown_one_line(entry);
            let mut layout = egui::text::LayoutJob {
                wrap: egui::text::TextWrapping::truncate_at_width(
                    (rect.width() - CLOSE_W - 16.0).max(0.0),
                ),
                ..Default::default()
            };
            layout.append(
                &shown,
                0.0,
                egui::TextFormat::simple(body.clone(), ui.visuals().text_color()),
            );
            let galley = ui.painter().layout_job(layout);
            let gp = egui::pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0);
            ui.painter().galley(gp, galley, ui.visuals().text_color());
            if row_hovered {
                // 列尾獨立熱區的紅「×」：無按鈕底，只有字符變紅
                let x_rect = egui::Rect::from_min_size(
                    egui::pos2(rect.right() - 4.0 - CLOSE_W, rect.top()),
                    egui::vec2(CLOSE_W, rect.height()),
                );
                let r2 = ui.interact(x_rect, response.id.with("remove"), egui::Sense::click());
                r2.widget_info(|| WidgetInfo::labeled(Role::Button, true, remove_label));
                removed = r2.clicked();
                r2.clone().on_hover_text(remove_label);
                let tint = if r2.hovered() {
                    REMOVE_HOVER
                } else {
                    ui.visuals().weak_text_color()
                };
                ui.painter().text(
                    x_rect.center(),
                    egui::Align2::CENTER_CENTER,
                    "×",
                    egui::FontId::proportional(13.0),
                    tint,
                );
            }
        }
        // 點「×」不算選中該列
        if removed {
            action = HistAction::Remove(entry.clone());
        } else if response.clicked() {
            action = HistAction::Pick(entry.clone());
        }
    }
    ui.separator();
    let clear = ui.add_sized(
        [width, 20.0],
        egui::Button::selectable(false, RichText::new(clear_label).weak().size(body.size)),
    );
    if clear.clicked() {
        action = HistAction::Clear;
    }
    action
}

// Sizes of the find window in points at 1x zoom. They carry its compact UltraEdit-style
// layout (tab strip, 4-row boxes, stacked buttons); change them together.
/// Lines visible in the search and replace boxes; longer text scrolls inside the box.
const BOX_ROWS: usize = 4;
/// Size of one stacked action button under the boxes.
const BUTTON_SIZE: (f32, f32) = (104.0, 26.0);
/// Vertical gap between the stacked buttons.
const BUTTON_GAP: f32 = 4.0;
/// Space between the button column and the free area to its left.
const COLUMN_GAP: f32 = 8.0;
/// Width of the history dropdown under the clock buttons.
const HISTORY_WIDTH: f32 = 240.0;
const HISTORY_ROW_HEIGHT: f32 = 22.0;
/// The red of a "remove" glyph while it is hovered, shared with the lists' remove buttons.
const REMOVE_HOVER: egui::Color32 = form::REMOVE_HOVER;

/// Focus a text box and select all of `text` in it, ready to be replaced by typing.
fn focus_select_all(ctx: &egui::Context, id: egui::Id, text: &str) {
    if let Some(mut state) = egui::TextEdit::load_state(ctx, id) {
        state
            .cursor
            .set_char_range(Some(egui::text::CCursorRange::two(
                egui::text::CCursor::new(0),
                egui::text::CCursor::new(text.chars().count()),
            )));
        state.store(ctx, id);
    }
}

/// One multiline box of the find window, as drawn by [`multiline_field`].
struct MultilineField {
    response: egui::Response,
    /// A plain Enter in the focused box: `true` with Shift. A plain Enter never breaks the
    /// line; Ctrl+Enter does, and the edit handles that itself.
    enter: Option<bool>,
}

/// One multiline box of the find window: a fixed-height scrolling text box (see
/// `form::scrolling_text_edit`) whose wheel steps the caret line by line and whose plain
/// Enter is reported instead of doing anything to the text.
fn multiline_field(
    ui: &mut egui::Ui,
    id_salt: &'static str,
    text: &mut String,
    hint: &str,
    invalid: bool,
) -> MultilineField {
    let id = ui.scope_id().with(id_salt);
    // Windows 慣例：Ctrl+Enter 才插入換行。換行交給輸入框自己的 return_key：egui 移動游標並
    // 把游標行捲入視野。繪製後手動插入曾讓視口留在原地、游標跑出視野。
    let edit = form::scrolling_text_edit(
        ui,
        id_salt,
        id,
        text,
        hint,
        BOX_ROWS,
        Some(egui::KeyboardShortcut::new(
            egui::Modifiers::CTRL,
            Key::Enter,
        )),
    );
    form::field_border(ui, &edit, invalid);
    let resp = &edit.response;
    // 滾輪：游標整行步進（滾輪上＝往上、滾輪下＝往下；egui 自動把游標行捲入視野）。
    // egui smooths one wheel notch over several frames, so the delta is accumulated and the
    // caret moves one line per row height scrolled, not at least one line every frame.
    // Only the focused box steps its caret; an unfocused one scrolls like any scroll area.
    let dy = ui.input(|i| i.smooth_scroll_delta.y);
    if dy != 0.0
        && resp.has_focus()
        && ui.rect_contains_pointer(edit.rect)
        && let Some(mut st) = egui::TextEdit::load_state(ui.ctx(), resp.id)
    {
        let row = ui.text_style_height(&egui::TextStyle::Body).max(1.0);
        let lines = ui.data_mut(|d| {
            let acc = d.get_temp_mut_or_default::<f32>(id.with("wheel"));
            *acc += dy;
            let lines = (*acc / row).trunc();
            *acc -= lines * row;
            lines as isize
        });
        let char_idx = st
            .cursor
            .char_range()
            .map(|r| r.primary.index.0.min(r.secondary.index.0))
            .unwrap_or(0);
        let (cur_l, cur_c) = char_index_to_line_col(text, char_idx);
        // split('\n') counts the empty line after a trailing newline, which lines() drops.
        let last_line = text.split('\n').count().saturating_sub(1);
        let new_l = (cur_l as isize - lines).clamp(0, last_line as isize) as usize;
        let line_len = text
            .split('\n')
            .nth(new_l)
            .map(|l| l.chars().count())
            .unwrap_or(0);
        let new_idx = line_col_to_char_index(text, new_l, cur_c.min(line_len));
        if new_l != cur_l {
            st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
                egui::text::CCursor::new(new_idx),
            )));
            st.store(ui.ctx(), resp.id);
        }
    }
    // 只有持有焦點的輸入框回應純 Enter（替換頁兩個框同時顯示，各自處理自己的按鍵）；
    // 修飾鍵的判斷與輸入框的 return_key 相同，插入換行的那一下不算「純 Enter」。
    let enter = (resp.has_focus()
        && ui.input(|i| {
            i.key_pressed(Key::Enter) && !i.modifiers.matches_logically(egui::Modifiers::CTRL)
        }))
    .then(|| ui.input(|i| i.modifiers.shift_only()));
    MultilineField {
        response: edit.response,
        enter,
    }
}

/// What the user pressed in the action row under the boxes.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FindAction {
    None,
    Previous,
    Next,
    Replace,
    ReplaceAll,
}

/// One stacked button of the action row.
struct ActionButton<'a> {
    label: &'a str,
    /// Shown while hovering the enabled button; "" for none.
    tip: &'a str,
    action: FindAction,
    enabled: bool,
    /// Why it is unavailable, shown while hovering the disabled button; "" for none.
    disabled_tip: &'a str,
    /// The default action (what Enter in the box does), drawn like a dialog's primary button.
    primary: bool,
}

/// The "Options" gear at the bottom-left: it folds the option section out and in.
fn options_gear(ui: &mut egui::Ui, label: &str, options_open: &mut bool) {
    ui.horizontal(|ui| {
        if form::icon_button(ui, egui::Button::new("⚙").frame(false), label, label).clicked() {
            *options_open = !*options_open;
        }
    });
}

/// 齒輪固定在操作排底緣上方 5px（兩個頁籤一致，不受左欄高度差影響）
fn options_gear_bottom(ui: &mut egui::Ui, label: &str, options_open: &mut bool) {
    const GEAR_H: f32 = 13.0;
    let rest = ui.max_rect().bottom() - 5.0 - GEAR_H - ui.cursor().top();
    if rest > 0.0 {
        ui.add_space(rest);
    }
    options_gear(ui, label, options_open);
}

/// The row under the boxes: a column of stacked buttons at the right edge of the content and
/// the area to its left for `left` to fill. The column gets an explicit rectangle: a
/// right-to-left child layout would not see the remaining width and squeeze next to `left`.
fn action_row(
    ui: &mut egui::Ui,
    salt: &'static str,
    full: egui::Rect,
    buttons: &[ActionButton<'_>],
    left_height: f32,
    left: impl FnOnce(&mut egui::Ui),
) -> FindAction {
    let (w, h) = BUTTON_SIZE;
    let height = (h * buttons.len() as f32 + BUTTON_GAP * buttons.len().saturating_sub(1) as f32)
        .max(left_height);
    let row = egui::Rect::from_min_size(
        egui::pos2(full.left(), ui.cursor().top()),
        egui::vec2(full.width(), height),
    );
    ui.allocate_exact_size(row.size(), egui::Sense::hover());
    let column = egui::Rect::from_min_max(egui::pos2(row.right() - w, row.top()), row.max);
    let free = egui::Rect::from_min_max(
        row.min,
        egui::pos2(column.left() - COLUMN_GAP, row.bottom()),
    );
    let mut left_ui = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(format!("{salt}-left"))
            .max_rect(free)
            .layout(egui::Layout::top_down(egui::Align::LEFT)),
    );
    left(&mut left_ui);
    let mut col = ui.new_child(
        egui::UiBuilder::new()
            .id_salt(salt)
            .max_rect(column)
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    col.spacing_mut().item_spacing.y = BUTTON_GAP;
    let mut pressed = FindAction::None;
    // add_sized 走置中布局，文字居中
    for button in buttons {
        let response = col
            .add_enabled_ui(button.enabled, |ui| {
                let b = if button.primary {
                    egui::Button::new(RichText::new(button.label).color(egui::Color32::WHITE))
                        .fill(form::ACCENT)
                        .stroke(egui::Stroke::NONE)
                } else {
                    egui::Button::new(button.label)
                };
                ui.add_sized([w, h], b)
            })
            .inner;
        if response.clicked() {
            pressed = button.action;
        }
        if button.enabled {
            if !button.tip.is_empty() {
                response.on_hover_text(button.tip);
            }
        } else if !button.disabled_tip.is_empty() {
            response.on_disabled_hover_text(button.disabled_tip);
        }
    }
    pressed
}

/// The find window's live result: the regex and the per-line match counts belong to the pattern
/// and the document version, so moving the selection or pressing Find Next only relocates
/// `current` within the cached counts instead of rescanning the whole document.
#[derive(Default)]
pub(crate) struct LiveSearch {
    /// Changes with the document id, version and pattern; recomputes the counts when it does.
    pub(crate) counts_key: u64,
    /// Changes with the query and its options only, so the editor's match cache survives edits.
    pub(crate) pattern_id: u64,
    /// Match count for every line; empty for hex documents, an empty query or a bad pattern.
    pub(crate) counts: Vec<usize>,
    /// Cached sum of `counts`.
    pub(crate) total: usize,
    /// Which match (1-based) the selection covers exactly.
    pub(crate) current: Option<usize>,
    /// The selection the cached `current` was computed for.
    pub(crate) current_key: Option<u64>,
    pub(crate) regex: Option<SearchRegex>,
    pub(crate) error: Option<SearchError>,
    /// The document joined into one text, for a pattern that crosses line breaks, with the key
    /// of the document version it was built for. It outlives query and option changes.
    pub(crate) joined: Option<(u64, search::JoinedText)>,
    /// Byte ranges of the cross-line matches in `joined`, in document order.
    pub(crate) spans: Vec<(usize, usize)>,
    /// Key of the scoped count: changes with the pattern key and the remembered scope.
    scope_key: u64,
    /// Matches inside the remembered "Selected text" scope; `None` when no scope is remembered.
    pub(crate) scope_total: Option<usize>,
    /// Rank (1-based) of the current match among the scoped matches, when the selection covers
    /// one exactly.
    pub(crate) scope_current: Option<usize>,
    /// Character-column spans (line, start col, end col) of the matches inside the remembered
    /// scope, in document order.
    scope_spans: Vec<(usize, usize, usize)>,
}

/// Identity of the search pattern: the query, the hex flag, the search options and the
/// document encoding (hex queries are decoded through it).
fn pattern_key(query: &str, hex: bool, opts: SearchOptions, encoding: &str) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (query, hex, opts, encoding).hash(&mut h);
    h.finish()
}

/// Identity of the per-line counts: one document version of one document under one pattern.
fn counts_key(doc_id: u64, doc_version: u64, pattern_id: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (doc_id, doc_version, pattern_id).hash(&mut h);
    h.finish()
}

/// Identity of the joined document: one version of one document, whatever the pattern.
fn joined_key(doc_id: u64, doc_version: u64) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    (doc_id, doc_version).hash(&mut h);
    h.finish()
}

/// Identity of the selection endpoints.
fn selection_key(s: TextPosition, e: TextPosition) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    ((s.line, s.col), (e.line, e.col)).hash(&mut h);
    h.finish()
}

#[derive(Default)]
pub struct GotoBar {
    pub visible: bool,
    /// 依位置（位元組位移）跳轉，而非行號
    pub by_position: bool,
    pub input: String,
    pub focus: bool,
    pub error: Option<String>,
    /// The document's size in bytes for the position placeholder, by (document id, version):
    /// measuring encodes every line, so it is redone only after an edit.
    byte_size: Option<(u64, u64, usize)>,
}

/// 多行文字裡的字元索引 →（行, 行內字元欄）
fn char_index_to_line_col(text: &str, char_idx: usize) -> (usize, usize) {
    let mut seen = 0usize;
    for (li, line) in text.split('\n').enumerate() {
        let len = line.chars().count();
        if char_idx <= seen + len {
            return (li, char_idx - seen);
        }
        seen += len + 1; // 換行符
    }
    let lines: Vec<&str> = text.split('\n').collect();
    (
        lines.len().saturating_sub(1),
        lines.last().map(|l| l.chars().count()).unwrap_or(0),
    )
}

/// （行, 行內字元欄）→ 字元索引
fn line_col_to_char_index(text: &str, line: usize, col: usize) -> usize {
    let mut idx = 0usize;
    for (li, l) in text.split('\n').enumerate() {
        if li == line {
            return idx + col.min(l.chars().count());
        }
        idx += l.chars().count() + 1;
    }
    idx
}

/// Style for the controls inside the find / replace and go-to bars: outlined fields and
/// slightly taller controls than the compact toolbar, so the small option chips are easy targets.
fn bar_style(ui: &mut egui::Ui) {
    form::outline_fields(ui);
    let spacing = ui.spacing_mut();
    spacing.interact_size.y = 24.0;
    spacing.button_padding = egui::vec2(8.0, 3.0);
}

/// Rounded, outlined panel of the Go To bar above the editor.
fn bar_frame(ui: &egui::Ui) -> egui::Frame {
    let visuals = ui.visuals();
    egui::Frame::new()
        .inner_margin(egui::Margin::symmetric(8, 6))
        .fill(visuals.faint_bg_color)
        .stroke(visuals.widgets.noninteractive.bg_stroke)
        .corner_radius(8.0)
        // Clear of the window edge, the tab strip above and the ruler below.
        .outer_margin(egui::Margin {
            left: 6,
            right: 6,
            top: 4,
            bottom: 4,
        })
}

/// A search failure as the interface shows it: a translated title, and the regex engine's
/// own reason on one line when there is one.
struct SearchErrorText {
    title: String,
    reason: Option<String>,
}

/// The regex engine's explanation on one line: its last non-empty message names the actual
/// problem (`error: unclosed group`), without the `error: ` prefix.
fn reason_line(msg: &str) -> String {
    msg.lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or_default()
        .trim_start_matches("error: ")
        .to_string()
}

impl App {
    /// 有效的查找範圍：十六進位文件只有當前文件（選定文字與所有打開文件僅適用文字模式）
    fn effective_scope(&self) -> SearchScope {
        if self.doc().mode == EditMode::Hex {
            SearchScope::CurrentFile
        } else {
            self.settings.search_scope
        }
    }

    /// Bounds of the "Selected text" scope. The memory is tagged with the
    /// document id and version: an entry from another document or an older
    /// version is forgotten so a stale range is never applied. Any user input
    /// that changed the selection (the user-selection flag) RESETS the range —
    /// selecting is the first step of an edit — and a new range is armed from
    /// the live selection only when the user starts a search (see
    /// `arm_scope_from_selection`). A replacement resizes the remembered end
    /// so the range follows the shrinking (or growing) unreplaced text.
    /// Returns `None` when no usable scope is remembered (no scope, block
    /// selection, or a stale entry).
    fn selection_scope_bounds(&mut self) -> Option<(TextPosition, TextPosition)> {
        // Consume the user-selection flag first, on EVERY path: a block
        // selection is user input too, and a flag left unconsumed here would
        // leak into a later programmatic selection (a Find result, for
        // example) and wrongly arm the scope from it.
        let by_user = std::mem::take(&mut self.tab_mut().view.user_selected);
        let doc_id = self.doc().id;
        let doc_version = self.doc().version;
        // Staleness first: an entry from another document or an older version
        // (any edit bumps the version) must never be applied. `last_match` is
        // kept: it suppresses the `scope_itself` start rule and guards arming.
        if let Some((id, ver, _, _)) = self.find.selection_scope
            && (id, ver) != (doc_id, doc_version)
        {
            self.find.selection_scope = None;
        }
        let sel = self.doc().editor.selection;
        if sel.is_block() {
            // A block (column) selection is not a usable scope (replace_all
            // rejects it too): drop the memory and report not found later.
            self.finish_selection_scope();
            self.find.selection_scope_last_match = None;
            return None;
        }
        // Selecting is the first step of an edit: any user input that changes the
        // selection resets the highlighted range. The flag also arms the next
        // search: the FIRST search after a user selection action (left-click
        // selection in the text or gutter, or Select All) takes the live
        // selection as the new range — see `arm_scope_from_selection`.
        if by_user {
            self.finish_selection_scope();
            self.find.selection_scope_last_match = None;
            self.tab_mut().view.scope_arm_pending = true;
        }
        let mut bounds = self.find.selection_scope.map(|(_, _, s, e)| (s, e));
        if let Some((s, e)) = bounds {
            // Second guard: the entry fits the current line count.
            let line_count = self.doc().editor.lines.len();
            if s.line >= line_count || e.line >= line_count {
                self.find.selection_scope = None;
                self.find.selection_scope_last_match = None;
                bounds = None;
            }
        }
        bounds
    }

    /// The search has run through the whole "Selected text" range: drop the highlighted
    /// scope so the yellow goes away, until the user selects a new block.
    fn finish_selection_scope(&mut self) {
        self.find.selection_scope = None;
    }

    /// Arm the "Selected text" scope from the live selection — but only when a
    /// user selection action (a left-click selection in the text or gutter, or
    /// Select All) happened since the last search: `scope_arm_pending` is set
    /// exactly then, wherever the user-selection flag is consumed. Anything
    /// else that leaves a selection — Find/Replace results, line commands,
    /// undo/redo, keyboard selection changes — never sets the flag, so such a
    /// selection can never become the scope. A stream selection only; a block
    /// selection or no selection consumes the pending flag and arms nothing.
    fn arm_scope_from_selection(&mut self) -> Option<(TextPosition, TextPosition)> {
        if !self.tab_mut().view.scope_arm_pending {
            return None;
        }
        self.tab_mut().view.scope_arm_pending = false;
        let sel = self.doc().editor.selection;
        if sel.is_empty() || sel.is_block() {
            return None;
        }
        let (s, e) = (sel.start(), sel.end());
        let (id, ver) = (self.doc().id, self.doc().version);
        self.find.selection_scope = Some((id, ver, s, e));
        self.find.selection_scope_last_match = None;
        Some((s, e))
    }

    /// Read-only view of the remembered scope for painting: no flag
    /// consumption, no mutation. The version tag makes an entry from another
    /// document or after an edit stale, so it paints nothing then.
    fn selection_scope_bounds_readonly(&self) -> Option<(TextPosition, TextPosition)> {
        let (id, ver) = (self.doc().id, self.doc().version);
        match self.find.selection_scope {
            Some((id0, ver0, s, e)) if (id0, ver0) == (id, ver) => Some((s, e)),
            _ => None,
        }
    }

    /// The range whose matches are highlighted under the "Selected text" scope: the remembered
    /// scope or, before the first search, the user's selection that search would arm.
    fn highlight_range(&self) -> Option<(TextPosition, TextPosition)> {
        self.selection_scope_bounds_readonly().or_else(|| {
            let sel = self.doc().editor.selection;
            (self.tabs[self.active].view.scope_arm_pending && !sel.is_empty() && !sel.is_block())
                .then(|| (sel.start(), sel.end()))
        })
    }

    /// "Selected text" scope search: only matches that fall completely inside the range
    /// are accepted; `wrap` cycles within the range only. Returns the match plus whether
    /// it came from the wrap pass (`true` means every match inside the range has now
    /// been seen).
    fn find_next_in_selection(
        &self,
        re: &SearchRegex,
        (s0, e0): (TextPosition, TextPosition),
        from: TextPosition,
        backward: bool,
        wrap: bool,
    ) -> Result<Option<((TextPosition, TextPosition), bool)>, SearchError> {
        let inside = |m: (TextPosition, TextPosition)| m.0 >= s0 && m.1 <= e0;
        let run =
            |mut cur: TextPosition| -> Result<Option<(TextPosition, TextPosition)>, SearchError> {
                loop {
                    let Some(m) =
                        search::find_in_lines(&self.doc().editor, re, cur, backward, false)?
                    else {
                        return Ok(None);
                    };
                    if inside(m) {
                        return Ok(Some(m));
                    }
                    cur = if backward { m.0 } else { m.1 };
                    // 已越過選區邊界：這一輪沒有結果
                    let exhausted = if backward { m.0 < s0 } else { m.1 > e0 };
                    if exhausted {
                        return Ok(None);
                    }
                }
            };
        if let Some(m) = run(from)? {
            return Ok(Some((m, false)));
        }
        if wrap {
            let start = if backward { e0 } else { s0 };
            return Ok(run(start)?.map(|m| (m, true)));
        }
        Ok(None)
    }

    /// Scan the other text-mode tabs in tab order (no wrap). Forward starts at
    /// each tab's own caret with `from_caret`, or at the document start
    /// otherwise; backward always starts at the end of the tab's document (a
    /// never-visited tab's caret sits at (0,0), so searching backward from the
    /// caret would miss every match in it). On a hit: activate the tab, select
    /// the match, report it in the status bar and return the tab index.
    fn find_in_other_tabs(
        &mut self,
        re: &SearchRegex,
        backward: bool,
        from_caret: bool,
    ) -> Result<Option<usize>, SearchError> {
        let active = self.active;
        let n = self.tabs.len();
        // 依分頁順序找其他文字模式文件（不回繞）；找到即切換過去
        let mut order: Vec<usize> = (0..n).collect();
        if backward {
            order.reverse();
        }
        let start_i = order.iter().position(|&i| i == active).unwrap_or(0);
        let others: Vec<usize> = (1..n)
            .filter_map(|k| order.get((start_i + k) % n).copied())
            .collect();
        for ti in others {
            let found = {
                let tab = &self.tabs[ti];
                (tab.doc.mode == EditMode::Text).then(|| {
                    let start = if backward {
                        TextPosition::new(usize::MAX, usize::MAX)
                    } else if from_caret {
                        tab.doc.editor.selection.start()
                    } else {
                        TextPosition::default()
                    };
                    search::find_in_lines(&tab.doc.editor, re, start, backward, false)
                })
            };
            if let Some(Some(m)) = found.transpose()? {
                self.activate(ti);
                self.select_found(m, backward, m.0);
                let q = self.tabs[ti].doc.display_name();
                self.set_status(self.tf("find.found_in_file", "在「{q}」找到", None, Some(&q)));
                return Ok(Some(ti));
            }
        }
        Ok(None)
    }

    /// "All open files" scope search: start at the current file, then walk the
    /// tab order through the text-mode tabs; with `wrap` the current file is
    /// rescanned from its other end and, for forward search only, the other
    /// tabs are rescanned from their starts too (backward already scanned every
    /// other tab from its end above). A hit in another file switches to that tab.
    fn find_next_in_open_files(
        &mut self,
        re: &SearchRegex,
        backward: bool,
        wrap: bool,
    ) -> Result<bool, SearchError> {
        let from = {
            let sel = self.doc().editor.selection;
            if backward { sel.start() } else { sel.end() }
        };
        // 當前文件先找（不回繞）
        if let Some(m) = search::find_in_lines(&self.doc().editor, re, from, backward, false)? {
            self.select_found(m, backward, from);
            return Ok(true);
        }
        // Scan the other text-mode tabs in tab order (no wrap here); switch to
        // the first hit.
        if self.find_in_other_tabs(re, backward, true)?.is_some() {
            return Ok(true);
        }
        // wrap: rescan the current file from its other end; forward also
        // rescans the other tabs from their starts (backward skips this pass).
        if wrap {
            let start = if backward {
                TextPosition::new(usize::MAX, usize::MAX)
            } else {
                TextPosition::default()
            };
            if let Some(m) = search::find_in_lines(&self.doc().editor, re, start, backward, false)?
            {
                self.select_found(m, backward, start);
                return Ok(true);
            }
            // Backward already scanned every other tab from its end above, so
            // the edge pass only adds anything for forward search.
            if !backward && self.find_in_other_tabs(re, backward, false)?.is_some() {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// 套用找到的匹配：選取並跳到可見（`from` 供回繞判定）
    fn select_found(
        &mut self,
        m: (TextPosition, TextPosition),
        backward: bool,
        from: TextPosition,
    ) {
        let (s, e) = m;
        let doc = self.doc_mut();
        let head = doc.editor.selection.head;
        doc.record_jump(head);
        if backward {
            doc.editor.select_range(e, s);
        } else {
            doc.editor.select_range(s, e);
        }
        self.tab_mut().view.ensure_visible = true;
        // Only the "Selected text" scope needs to remember the last selected match.
        if self.effective_scope() == SearchScope::Selection {
            self.find.selection_scope_last_match = Some(m);
        }
        let wrapped = if backward { s > from } else { s < from };
        self.find.info = Some(if wrapped {
            self.t("find.wrapped", "已從另一端繼續搜尋").to_string()
        } else {
            String::new()
        });
    }
    pub fn search_options(&self) -> SearchOptions {
        let mut opts = SearchOptions::new(
            self.settings.search_match_case,
            self.settings.search_whole_word,
            self.settings.search_regex,
        );
        opts.flavor = self.settings.search_regex_flavor;
        opts
    }

    /// 建立文字搜尋用的 Regex（十六進位查詢先依文件編碼解碼成文字）
    fn text_regex(&self) -> Result<SearchRegex, SearchError> {
        let q = &self.find.query;
        if self.find.hex {
            let bytes = search::parse_hex_query(q)?;
            let d = encoding::decode_with(&bytes, self.doc().encoding);
            let opts = SearchOptions::new(true, false, false);
            return search::build_regex(&d.text, &opts);
        }
        search::build_regex(q, &self.search_options())
    }

    /// Whether the query is matched on the joined document instead of line by line.
    fn cross_line(&self) -> bool {
        !self.find.hex
            && search::pattern_may_span_lines(
                &self.find.query,
                self.settings.search_regex,
                self.settings.search_regex_flavor,
            )
    }

    /// A search failure for display. `core::search` reports only the kind of failure; the
    /// text is chosen here, in the interface language.
    fn search_error(&self, e: &SearchError) -> SearchErrorText {
        let (key, zh) = match e {
            SearchError::EmptyQuery => ("find.err_empty_query", "搜尋關鍵字不可為空"),
            SearchError::PatternTooLarge => ("find.err_too_large", "搜尋文字過長，無法建立比對式"),
            SearchError::MatchLimit => ("find.err_match_limit", "正規表達式過於複雜，無法完成比對"),
            SearchError::InvalidRegex(_) => ("find.err_bad_regex", "無效的正規表達式"),
            SearchError::EmptyHexQuery => ("find.err_hex_empty", "搜尋內容不可為空"),
            SearchError::HexDigit(_) => ("find.err_hex_char", "無效的十六進位字元：{q}"),
            SearchError::OddHexLength => ("find.err_hex_odd", "十六進位序列長度必須為偶數"),
        };
        let title = match e {
            SearchError::HexDigit(c) => self.tf(key, zh, None, Some(&c.to_string())),
            _ => self.t(key, zh).to_string(),
        };
        let reason = match e {
            SearchError::InvalidRegex(msg) => Some(reason_line(msg)),
            _ => None,
        };
        SearchErrorText { title, reason }
    }

    /// The same failure as one line, for the status bar and message boxes.
    pub fn search_error_line(&self, e: &SearchError) -> String {
        let text = self.search_error(e);
        match text.reason {
            Some(reason) if !reason.is_empty() => {
                format!("{}{}{}", text.title, self.t("find.err_sep", "："), reason)
            }
            _ => text.title,
        }
    }

    /// UE「In:」三選一：當前文件／選定文字／所有打開文件（第三個另起一行，避免窄欄截斷）
    fn scope_radios(ui: &mut egui::Ui, scope: &mut SearchScope, labels: &(String, String, String)) {
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            ui.horizontal(|ui| {
                ui.radio_value(scope, SearchScope::CurrentFile, &labels.0);
                ui.radio_value(scope, SearchScope::Selection, &labels.1);
            });
            ui.horizontal(|ui| {
                ui.radio_value(scope, SearchScope::AllOpenFiles, &labels.2);
            });
        });
    }
    /// 找下一個或上一個；回傳是否找到
    pub fn find_next(&mut self, backward: bool) -> bool {
        self.find_next_impl(backward, false)
    }

    /// `after_replace` marks the automatic Find Next that a Replace runs at
    /// its end: a not-found there only clears the yellow and reports in the
    /// status — it must NOT pop the not-found message box. The box is for the
    /// user's own presses (Next / Previous / Replace / Replace All).
    /// Shows a search failure in the find window and the status bar.
    fn report_search_error(&mut self, e: &SearchError) {
        let msg = self.search_error_line(e);
        self.find.info = Some(msg.clone());
        self.set_status(msg);
    }

    fn find_next_impl(&mut self, backward: bool, after_replace: bool) -> bool {
        if self.find.query.is_empty() {
            self.find.visible = true;
            self.find.focus = true;
            return false;
        }
        crate::core::settings::Settings::push_history(
            &mut self.settings.recent_finds,
            self.find.query.clone(),
        );
        if self.macros.recording {
            let step = super::macros::MacroStep::Find {
                query: self.find.query.clone(),
                hex: self.find.hex,
                match_case: self.settings.search_match_case,
                whole_word: self.settings.search_whole_word,
                regex: self.settings.search_regex,
                flavor: self.settings.search_regex_flavor,
                backward,
            };
            self.macros.record(step);
        }
        let wrap = self.settings.search_wrap_around;
        // Leaving the "Selected text" scope drops the remembered bounds, and a
        // pending arming from a click-selected block is superseded by the
        // other scope's whole-file result.
        if self.effective_scope() != SearchScope::Selection {
            self.find.selection_scope = None;
            self.find.selection_scope_last_match = None;
            self.tab_mut().view.scope_arm_pending = false;
            self.tab_mut().view.find_scope = None;
        }
        if self.doc().mode == EditMode::Hex {
            return self.find_bytes(backward, wrap);
        }
        // "Selected text" scope: search only inside the remembered bounds (no
        // cross-line matching or hex). With no usable scope remembered — and
        // none that may be armed — the search reports NOT FOUND: it never
        // falls back to the whole file, and the live selection is not armed
        // as a scope unless the first search after a user selection action
        // runs (see `arm_scope_from_selection`).
        if self.effective_scope() == SearchScope::Selection {
            // No remembered scope (or just reset by a user selection): arm it
            // from the live selection — the block the user has just selected.
            let bounds = match self.selection_scope_bounds() {
                Some(b) => Some(b),
                None => self.arm_scope_from_selection(),
            };
            let Some((s0, e0)) = bounds else {
                // No range and none may be armed: not found, with a message
                // box (UltraEdit does the same) in addition to the status.
                self.find.info = Some(self.t("find.not_found", "找不到符合的文字").to_string());
                let q = short_query(&self.find.query);
                self.set_status(self.tf("find.not_found_q", "找不到「{q}」", None, Some(&q)));
                self.message(
                    self.t("find.window_title", "尋找和取代"),
                    self.tf(
                        "find.not_found_msg",
                        "找不到搜尋字串「{q}」",
                        None,
                        Some(&q),
                    ),
                );
                self.tab_mut().view.find_scope = None;
                return false;
            };
            {
                let re = match self.text_regex() {
                    Ok(r) => r,
                    Err(e) => {
                        let msg = self.search_error_line(&e);
                        self.find.info = Some(msg.clone());
                        self.set_status(msg);
                        return false;
                    }
                };
                let (ss, se) = {
                    let sel = self.doc().editor.selection;
                    (sel.start(), sel.end())
                };
                // When the live selection is still the scope itself (the user has just selected
                // it and not searched yet), start from the near edge of the scope so that, even
                // with wrap-around off, Next lands on the scope's first match and Previous on
                // its last. The `last_match` guard keeps a scope that happens to equal one
                // match from resting on itself forever: the second press takes the normal path.
                // A selection that lies OUTSIDE the range (the caret was moved or a
                // keyboard selection was made elsewhere) also starts from the near
                // edge: the search lands on the range's first/last match instead of
                // reporting a wrap, so the range survives.
                let scope_itself =
                    (ss, se) == (s0, e0) && self.find.selection_scope_last_match != Some((s0, e0));
                let outside = !(s0 <= ss && se <= e0);
                let from = if scope_itself || outside {
                    if backward { e0 } else { s0 }
                } else {
                    // 起點夾進選區內（游標可能已停在選區外）
                    let caret = if backward { ss } else { se };
                    if backward {
                        caret.min(e0)
                    } else {
                        caret.max(s0)
                    }
                };
                return match self.find_next_in_selection(&re, (s0, e0), from, backward, wrap) {
                    Err(e) => {
                        self.report_search_error(&e);
                        false
                    }
                    Ok(Some((m, wrapped))) => {
                        self.select_found(m, backward, from);
                        if wrapped {
                            // The press wrapped inside the range: the user has now seen
                            // every match in it, so the highlighted scope is done.
                            self.finish_selection_scope();
                        }
                        // Keep the painted yellow in step with the remembered scope even
                        // when no frame runs between two searches.
                        self.tab_mut().view.find_scope = self.selection_scope_bounds_readonly();
                        true
                    }
                    Ok(None) => {
                        self.find.info =
                            Some(self.t("find.not_found", "找不到符合的文字").to_string());
                        let q = short_query(&self.find.query);
                        self.set_status(self.tf(
                            "find.not_found_q",
                            "找不到「{q}」",
                            None,
                            Some(&q),
                        ));
                        // Not found inside the range (wrap off: the range is exhausted;
                        // wrap on: it contains no match at all): the scope is done. A
                        // message box reports it — but not for the automatic Find Next
                        // that a Replace runs at its end (the box would pop after every
                        // replacement of the last match).
                        self.finish_selection_scope();
                        self.tab_mut().view.find_scope = None;
                        if !after_replace {
                            self.message(
                                self.t("find.window_title", "尋找和取代"),
                                self.tf(
                                    "find.not_found_msg",
                                    "找不到搜尋字串「{q}」",
                                    None,
                                    Some(&q),
                                ),
                            );
                        }
                        false
                    }
                };
            }
        }
        // 「所有打開文件」範圍：當前文件找完依分頁順序找其他文字文件
        if self.effective_scope() == SearchScope::AllOpenFiles {
            let re = match self.text_regex() {
                Ok(r) => r,
                Err(e) => {
                    let msg = self.search_error_line(&e);
                    self.find.info = Some(msg.clone());
                    self.set_status(msg);
                    return false;
                }
            };
            match self.find_next_in_open_files(&re, backward, wrap) {
                Ok(true) => return true,
                Ok(false) => {}
                Err(e) => {
                    self.report_search_error(&e);
                    return false;
                }
            }
            self.find.info = Some(self.t("find.not_found", "找不到符合的文字").to_string());
            let q = short_query(&self.find.query);
            self.set_status(self.tf("find.not_found_q", "找不到「{q}」", None, Some(&q)));
            return false;
        }
        let from = {
            let sel = self.doc().editor.selection;
            if backward { sel.start() } else { sel.end() }
        };
        // A pattern that can match a line break is matched on the joined document through the
        // live match index (see `update_live_search`); every other pattern line by line.
        let found = if self.cross_line() {
            self.update_live_search();
            if let Some(e) = self.find.live.error.clone() {
                let msg = self.search_error_line(&e);
                self.find.info = Some(msg.clone());
                self.set_status(msg);
                return false;
            }
            let live = &self.find.live;
            live.joined.as_ref().and_then(|(_, joined)| {
                let from_b = joined.pos_to_byte(&self.doc().editor.lines, from);
                search::find_in_spans(&live.spans, from_b, backward, wrap)
                    .map(|(s, e)| (joined.byte_to_pos(s), joined.byte_to_pos(e)))
            })
        } else {
            match self
                .text_regex()
                .and_then(|re| search::find_in_lines(&self.doc().editor, &re, from, backward, wrap))
            {
                Ok(found) => found,
                Err(e) => {
                    let msg = self.search_error_line(&e);
                    self.find.info = Some(msg.clone());
                    self.set_status(msg);
                    return false;
                }
            }
        };
        match found {
            Some((s, e)) => {
                let doc = self.doc_mut();
                let from_pos = doc.editor.selection.head;
                doc.record_jump(from_pos);
                if backward {
                    doc.editor.select_range(e, s);
                } else {
                    doc.editor.select_range(s, e);
                }
                self.tab_mut().view.ensure_visible = true;
                let wrapped = if backward { s > from } else { s < from };
                self.find.info = Some(if wrapped {
                    self.t("find.wrapped", "已從另一端繼續搜尋").to_string()
                } else {
                    String::new()
                });
                true
            }
            None => {
                self.find.info = Some(self.t("find.not_found", "找不到符合的文字").to_string());
                let q = short_query(&self.find.query);
                self.set_status(self.tf("find.not_found_q", "找不到「{q}」", None, Some(&q)));
                false
            }
        }
    }

    /// 十六進位模式：在位元組中尋找
    fn find_bytes(&mut self, backward: bool, wrap: bool) -> bool {
        let pattern = if self.find.hex {
            match search::parse_hex_query(&self.find.query) {
                Ok(p) => p,
                Err(e) => {
                    self.find.info = Some(self.search_error_line(&e));
                    return false;
                }
            }
        } else {
            match encoding::encode_text(&self.find.query, self.doc().encoding, false) {
                Ok(b) => b,
                Err(_) => {
                    self.find.info = Some(
                        self.t("find.bad_encoding", "目前編碼無法表示搜尋文字")
                            .to_string(),
                    );
                    return false;
                }
            }
        };
        let Some(hb) = self.doc_mut().hex.as_mut() else {
            return false;
        };
        let len = hb.len();
        let caret = hb.caret;
        let found = if backward {
            let before = hb.selection().map(|(s, _)| s).unwrap_or(caret);
            hb.data.rfind(&pattern, before).or_else(|| {
                if wrap {
                    hb.data.rfind(&pattern, len)
                } else {
                    None
                }
            })
        } else {
            let from = hb.selection().map(|(_, e)| e).unwrap_or(caret);
            hb.data.find(&pattern, from, len).or_else(|| {
                if wrap {
                    hb.data.find(&pattern, 0, len)
                } else {
                    None
                }
            })
        };
        match found {
            Some(off) => {
                hb.move_to(off, false);
                hb.move_to(off + pattern.len() - 1, true);
                let rows = 8;
                hb.top_row = (off / crate::core::hexbuf::BYTES_PER_ROW).saturating_sub(rows);
                self.find.info =
                    Some(self.tf("find.offset", "位移 {q}", None, Some(&format!("{off:X}h"))));
                true
            }
            None => {
                self.find.info = Some(self.t("find.no_bytes", "找不到符合的資料").to_string());
                false
            }
        }
    }

    /// Brings `find.live` up to date. Hex-mode documents have no live count: their bytes are
    /// searched only on Find Next. The regex and the per-line counts are recomputed only when
    /// the pattern or the document version changes; a selection move (arrow keys, dragging,
    /// Find Next) only relocates `current` within the cached counts.
    ///
    /// A pattern that can match a line break is matched on the joined document. That copy
    /// follows the document version alone: it is rebuilt after an edit, never for a new
    /// pattern, and never per key press or Find Next.
    fn update_live_search(&mut self) {
        let (doc_id, doc_version, hex_doc) = {
            let doc = self.doc();
            (doc.id, doc.version, doc.mode == EditMode::Hex)
        };
        let opts = self.search_options();
        let pattern_id = pattern_key(
            &self.find.query,
            self.find.hex,
            opts,
            self.doc().encoding.name(),
        );
        let counts_key = counts_key(doc_id, doc_version, pattern_id);
        let query_empty = self.find.query.is_empty();
        if self.find.live.counts_key != counts_key {
            let mut live = LiveSearch {
                counts_key,
                pattern_id,
                ..Default::default()
            };
            if !query_empty && !hex_doc {
                match self.text_regex() {
                    Ok(re) => {
                        if self.cross_line() {
                            let key = joined_key(doc_id, doc_version);
                            live.joined = match self.find.live.joined.take() {
                                Some((k, joined)) if k == key => Some((k, joined)),
                                _ => Some((key, search::JoinedText::new(&self.doc().editor.lines))),
                            };
                            if let Some((_, joined)) = &live.joined {
                                match search::text_match_spans(&re, &joined.text) {
                                    Ok(spans) => {
                                        live.counts = search::spans_per_line(joined, &spans);
                                        live.spans = spans;
                                    }
                                    Err(e) => live.error = Some(e),
                                }
                            }
                        } else {
                            match search::count_matches_per_line(&self.doc().editor.lines, &re) {
                                Ok(counts) => live.counts = counts,
                                Err(e) => live.error = Some(e),
                            }
                        }
                        // A failed match leaves no counts and no regex: the error is cached
                        // under the same key, so it is not retried every frame.
                        live.total = live.counts.iter().sum();
                        if live.total > 0 {
                            live.regex = Some(re);
                        }
                    }
                    Err(e) => live.error = Some(e),
                }
            }
            self.find.live = live;
        }
        // A selection change only relocates `current`: the per-line counts rank the match
        // without rescanning the lines before the cursor.
        let (s, e) = {
            let sel = self.doc().editor.selection;
            (sel.start(), sel.end())
        };
        let key = selection_key(s, e);
        if self.find.live.current_key != Some(key) {
            let current = if s == e {
                None
            } else if let Some((_, joined)) = &self.find.live.joined {
                // A cross-line match covers a selection that spans lines.
                let lines = &self.doc().editor.lines;
                search::span_index(
                    &self.find.live.spans,
                    joined.pos_to_byte(lines, s),
                    joined.pos_to_byte(lines, e),
                )
                .map(|i| i + 1)
            } else {
                let re = self.find.live.regex.clone();
                match search::selected_match_index(
                    &self.doc().editor,
                    &self.find.live.counts,
                    re.as_ref(),
                    s,
                    e,
                ) {
                    Ok(current) => current,
                    Err(e) => {
                        self.find.live.error = Some(e);
                        None
                    }
                }
            };
            self.find.live.current_key = Some(key);
            self.find.live.current = current;
        }
        // Under the "Selected text" scope the live count must cover only the matches inside
        // the remembered scope. The key contains just the pattern/doc key and the scope
        // bounds, so caret movement and Find Next never trigger a rescan.
        let scope = match self.find.selection_scope {
            Some((id, ver, s0, e0))
                if id == doc_id
                    && ver == doc_version
                    && self.effective_scope() == SearchScope::Selection =>
            {
                Some((s0, e0))
            }
            _ => None,
        };
        let scope_key = match scope {
            Some((s0, e0)) => {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (counts_key, s0.line, s0.col, e0.line, e0.col).hash(&mut h);
                h.finish()
            }
            None => 0,
        };
        let need_recompute = match scope {
            Some(_) => scope_key != self.find.live.scope_key,
            None => self.find.live.scope_total.is_some(),
        };
        if need_recompute {
            match (scope, self.find.live.regex.as_ref()) {
                (Some((s0, e0)), Some(re)) => {
                    let lines = &self.doc().editor.lines;
                    let mut spans = Vec::new();
                    let mut failed = None;
                    'lines: for li in s0.line..=e0.line.min(lines.len().saturating_sub(1)) {
                        let line_spans = match re.char_spans(&lines[li]) {
                            Ok(line_spans) => line_spans,
                            Err(e) => {
                                failed = Some(e);
                                break 'lines;
                            }
                        };
                        for (a, b) in line_spans {
                            if (li, a) >= (s0.line, s0.col) && (li, b) <= (e0.line, e0.col) {
                                spans.push((li, a, b));
                            }
                        }
                    }
                    if let Some(e) = failed {
                        // Unknown count: keep the range; the error shows in the window.
                        self.find.live.error = Some(e);
                        self.find.live.scope_total = None;
                        self.find.live.scope_spans.clear();
                    } else {
                        self.find.live.scope_total = Some(spans.len());
                        self.find.live.scope_spans = spans;
                    }
                }
                (Some(_), None) => {
                    // No compiled regex. An empty or an invalid query cannot
                    // produce a scoped count: report "unknown" so the range
                    // survives while the user is still typing. A valid query
                    // with zero matches in the whole file also has none inside
                    // the range: count zero, which drops the range.
                    if self.find.query.is_empty() || self.find.live.error.is_some() {
                        self.find.live.scope_total = None;
                    } else {
                        self.find.live.scope_total = Some(0);
                    }
                    self.find.live.scope_spans.clear();
                }
                (None, _) => {
                    self.find.live.scope_total = None;
                    self.find.live.scope_spans.clear();
                }
            }
            self.find.live.scope_key = scope_key;
        }
        if self.find.live.scope_total == Some(0) {
            // The regex compiled and nothing is left to find inside the
            // range: the search is over, the highlighted range goes away
            // (UltraEdit does the same). A scope only exists once a search
            // has armed it, so this never drops a block the user has not
            // searched yet.
            self.finish_selection_scope();
        }
        // Rank the selection among the scoped spans: cheap, so it runs on every call
        // instead of being folded into the key. `scope_spans` is built in document order
        // (lines ascending, `char_spans` yields ranges in order), so binary search works.
        self.find.live.scope_current = match (&scope, self.find.live.scope_spans.as_slice()) {
            (Some(_), spans) => {
                let sel = self.doc().editor.selection;
                let (s, e) = (sel.start(), sel.end());
                if s.line == e.line {
                    spans
                        .binary_search(&(s.line, s.col, e.col))
                        .ok()
                        .map(|i| i + 1)
                } else {
                    None
                }
            }
            (None, _) => None,
        };
        // 「過濾行」：依最新的每行匹配數套用／還原過濾摺疊
        self.update_filter_lines(counts_key);
    }

    /// 「過濾行」Show／Hide 的隱藏區間：連續隱藏行合成一個摺疊區間
    /// （首行與游標所在行豁免，避免視圖頂端與游標被藏掉）。
    fn filter_runs(counts: &[usize], show: bool, caret_line: usize) -> Vec<FoldRange> {
        let hide = |c: usize| if show { c == 0 } else { c > 0 };
        let mut runs = Vec::new();
        let mut start: Option<usize> = None;
        for (li, c) in counts.iter().enumerate() {
            let h = hide(*c) && li != 0 && li != caret_line;
            match (start, h) {
                (None, true) => start = Some(li),
                (Some(s), false) => {
                    runs.push(FoldRange::new(s - 1, li - 1));
                    start = None;
                }
                _ => {}
            }
        }
        if let Some(s) = start {
            runs.push(FoldRange::new(s - 1, counts.len() - 1));
        }
        runs
    }

    /// 套用／還原「過濾行」摺疊：查詢、文件或光標行變化時重算，換分頁時還原舊分頁
    fn update_filter_lines(&mut self, counts_key: u64) {
        let tab = self.active;
        let show = self.settings.find_filter_show;
        let caret_line = self.doc().editor.selection.head.line;
        let want = self.settings.find_filter_lines
            && self.find.visible
            && !self.find.hex
            && !self.find.query.is_empty()
            && self.find.live.error.is_none()
            && !self.find.live.counts.is_empty();
        if !want {
            self.restore_filtered_folds();
            return;
        }
        let id = self.doc().id;
        let state = (id, counts_key, show, caret_line);
        if self.find.filter_applied == Some(state) {
            return;
        }
        // 換分頁：先還原舊分頁的摺疊狀態
        if self.find.filter_applied.is_some_and(|(old, ..)| old != id) {
            self.restore_filtered_folds();
        }
        let runs = Self::filter_runs(&self.find.live.counts, show, caret_line);
        let t = &mut self.tabs[tab];
        t.view.apply_filter(Some(runs), &t.doc.editor);
        self.find.filter_applied = Some(state);
    }

    /// Ends the line filter: its document, if still open, gets back the folds it had before.
    fn restore_filtered_folds(&mut self) {
        if let Some((id, ..)) = self.find.filter_applied.take()
            && let Some(i) = self.index_of(id)
        {
            let t = &mut self.tabs[i];
            t.view.apply_filter(None, &t.doc.editor);
        }
    }

    /// 取代目前選取的符合文字，並找下一個
    pub fn replace_once(&mut self) {
        if self.doc().read_only || self.doc().mode == EditMode::Hex {
            return;
        }
        let re = match self.text_regex() {
            Ok(r) => r,
            Err(e) => {
                self.find.info = Some(self.search_error_line(&e));
                return;
            }
        };
        let rep = self.find.replacement.clone();
        crate::core::settings::Settings::push_history(
            &mut self.settings.recent_replaces,
            rep.clone(),
        );
        let opts = self.search_options();
        // The remembered "Selected text" scope, if any, so it can be re-armed with the new
        // end after the replacement shifts the text behind the match.
        let in_sel_scope = self.effective_scope() == SearchScope::Selection;
        let scope_bounds = if in_sel_scope {
            // A replacement uses the scope: the first search after a user
            // selection action arms it from the live selection.
            self.selection_scope_bounds()
                .or_else(|| self.arm_scope_from_selection())
        } else {
            None
        };
        if in_sel_scope && scope_bounds.is_none() {
            // No range and none may be armed: not found — the replace never
            // falls back to the whole file and does not touch the text.
            self.find.info = Some(self.t("find.not_found", "找不到符合的文字").to_string());
            let q = short_query(&self.find.query);
            self.set_status(self.tf("find.not_found_q", "找不到「{q}」", None, Some(&q)));
            self.message(
                self.t("find.window_title", "尋找和取代"),
                self.tf(
                    "find.not_found_msg",
                    "找不到搜尋字串「{q}」",
                    None,
                    Some(&q),
                ),
            );
            self.tab_mut().view.find_scope = None;
            return;
        }
        let doc = self.doc_mut();
        // The live selection's bounds: `ms`/`me` are the start and end of
        // `doc.editor.selection`, the same selection `selected_text` reads.
        let ms = doc.editor.selection.start();
        let me = doc.editor.selection.end();
        // The live selection is replaceable only when it lies fully inside the
        // remembered scope: a keyboard selection made elsewhere (outside the
        // armed range) must not be replaced, and the end-shift below must not
        // be computed from its out-of-range end (which could even invert the
        // scope). When it lies outside, nothing is replaced here and the
        // `find_next` below selects the next match inside the scope instead.
        let inside = match scope_bounds {
            Some((s0, e0)) => (s0 <= ms) && (me <= e0),
            None => true,
        };
        let selected = if inside {
            doc.editor.selected_text()
        } else {
            String::new()
        };
        let new_text = if selected.is_empty() {
            None
        } else {
            match re.replace_if_whole_match(&selected, &rep, &opts) {
                Ok(new_text) => new_text,
                Err(e) => {
                    self.report_search_error(&e);
                    return;
                }
            }
        };
        let doc = self.doc_mut();
        let mut scope_rearm: Option<(u64, u64, TextPosition, TextPosition)> = None;
        if let Some(new_text) = new_text {
            let hint = doc.selection_hint();
            doc.edit(EditKind::Other, hint, |ed| ed.insert_text(&new_text));
            let end = doc.editor.selection.end();
            let (id, ver) = (doc.id, doc.version);
            if let Some((s0, e0)) = scope_bounds {
                // The text between the match's end and the scope's end moved as a rigid
                // block: `insert_text` leaves the caret exactly at the start of that
                // tail, so the new end is the caret plus the old tail's (line, column)
                // extent.
                let tail_lines = e0.line.saturating_sub(me.line);
                let new_end = if tail_lines == 0 {
                    TextPosition::new(end.line, end.col + (e0.col.saturating_sub(me.col)))
                } else {
                    TextPosition::new(end.line + tail_lines, e0.col)
                };
                scope_rearm = Some((id, ver, s0, new_end));
            }
        }
        if let Some((id, ver, s0, e)) = scope_rearm {
            self.find.selection_scope = Some((id, ver, s0, e));
            // The live selection after the replace is an empty caret, so
            // nothing re-arms from it; leave the last-match record to the
            // Find Next that follows this replace.
            self.find.selection_scope_last_match = None;
        }
        self.find_next_impl(false, true);
    }

    /// 全部取代（在選取範圍內或整份文件）
    pub fn replace_all(&mut self) {
        if self.doc().read_only || self.doc().mode == EditMode::Hex {
            return;
        }
        let re = match self.text_regex() {
            Ok(r) => r,
            Err(e) => {
                self.find.info = Some(self.search_error_line(&e));
                return;
            }
        };
        let rep = self.find.replacement.clone();
        crate::core::settings::Settings::push_history(
            &mut self.settings.recent_replaces,
            rep.clone(),
        );
        let scope = self.effective_scope();
        // Leaving the "Selected text" scope drops the remembered bounds (and a
        // pending arming is superseded by the whole-file replacement); inside
        // the scope, take the remembered bounds (an earlier search may have
        // replaced the selection with a match).
        let sel_bounds = if scope == SearchScope::Selection {
            // A replacement uses the scope (see `replace_once`): the first
            // search after a user selection action arms it from the live
            // selection.
            self.selection_scope_bounds()
                .or_else(|| self.arm_scope_from_selection())
        } else {
            self.find.selection_scope = None;
            self.find.selection_scope_last_match = None;
            self.tab_mut().view.scope_arm_pending = false;
            self.tab_mut().view.find_scope = None;
            None
        };
        if scope == SearchScope::Selection && sel_bounds.is_none() {
            // No range and none may be armed: not found — the replace never
            // falls back to the whole file (macros replay through here too).
            self.find.info = Some(self.t("find.not_found", "找不到符合的文字").to_string());
            let q = short_query(&self.find.query);
            self.set_status(self.tf("find.not_found_q", "找不到「{q}」", None, Some(&q)));
            self.message(
                self.t("find.window_title", "尋找和取代"),
                self.tf(
                    "find.not_found_msg",
                    "找不到搜尋字串「{q}」",
                    None,
                    Some(&q),
                ),
            );
            self.tab_mut().view.find_scope = None;
            return;
        }
        if self.macros.recording {
            // 巨集只記錄「選定文字」；「所有打開文件」重播時退回當前文件
            self.macros.record(super::macros::MacroStep::ReplaceAll {
                query: self.find.query.clone(),
                replacement: rep.clone(),
                match_case: self.settings.search_match_case,
                whole_word: self.settings.search_whole_word,
                regex: self.settings.search_regex,
                in_selection: scope == SearchScope::Selection,
                flavor: self.settings.search_regex_flavor,
            });
        }
        let cross_line = self.cross_line();
        let multiline = cross_line || rep.contains('\n');
        let opts = self.search_options();
        let doc = self.doc_mut();
        let in_sel = scope == SearchScope::Selection;
        let count = if scope == SearchScope::AllOpenFiles {
            // 所有打開文件：逐個文字模式文件整份取代（唯讀與十六進位略過）
            let mut total = 0usize;
            let mut files = 0usize;
            for ti in 0..self.tabs.len() {
                let doc = &mut self.tabs[ti].doc;
                if doc.read_only || doc.mode != EditMode::Text {
                    continue;
                }
                let hint = doc.whole_hint();
                // A failure leaves this document untouched; the tabs already replaced keep
                // their changes, which their own undo reverts.
                let c = if multiline {
                    doc.edit(EditKind::Other, hint, |ed| {
                        search::replace_all_multiline(ed, &re, &rep, &opts)
                    })
                } else {
                    let all = 0..doc.editor.lines.len();
                    doc.edit(EditKind::Other, hint, |ed| {
                        search::replace_all_lines(ed, &re, &rep, &opts, all)
                    })
                };
                let c = match c {
                    Ok(c) => c,
                    Err(e) => {
                        let msg = format!(
                            "{}{}{}",
                            self.search_error_line(&e),
                            self.t("find.err_sep", "："),
                            self.tf(
                                "find.replace_stopped",
                                "已在 {q} 個檔案取代 {n} 處後停止",
                                Some(total),
                                Some(&files.to_string()),
                            )
                        );
                        self.find.info = Some(msg.clone());
                        self.set_status(msg);
                        return;
                    }
                };
                if c > 0 {
                    files += 1;
                }
                total += c;
            }
            self.find.info = Some(
                self.tf(
                    "find.replaced_files",
                    "已取代 {n} 處（{q} 個檔案）",
                    Some(total),
                    Some(&files.to_string()),
                )
                .to_string(),
            );
            self.set_status(self.find.info.clone().unwrap_or_default());
            return;
        } else if multiline && !in_sel {
            // 跨行取代：整份文字一次取代，書籤依淨行數位移
            let hint = doc.whole_hint();
            doc.edit(EditKind::Other, hint, |ed| {
                search::replace_all_multiline(ed, &re, &rep, &opts)
            })
        } else if in_sel {
            // Replace only inside the selection: process the selected text as a
            // whole, using insert_text to keep the bookmarks;
            // Re-select the remembered range first (simple and correct: keeps
            // the existing selected_text limits).
            let before = doc.editor.selection;
            if let Some((s0, e0)) = sel_bounds {
                doc.editor.select_range(s0, e0);
            }
            let text = doc.editor.selected_text();
            let replaced = if cross_line {
                search::replace_in_text(&text, &re, &rep, &opts)
            } else {
                search::replace_in_each_line(&text, &re, &rep, &opts)
            };
            match &replaced {
                Ok((new_text, n)) if *n > 0 => {
                    let hint = doc.selection_hint();
                    doc.edit(EditKind::Other, hint, |ed| ed.replace_selection(new_text));
                }
                Ok(_) => {}
                // A failure leaves the selection where the user had it.
                Err(_) => doc.editor.selection = before,
            }
            replaced.map(|(_, n)| n)
        } else {
            let hint = doc.whole_hint();
            let all = 0..doc.editor.lines.len();
            doc.edit(EditKind::Other, hint, |ed| {
                search::replace_all_lines(ed, &re, &rep, &opts, all)
            })
        };
        // Nothing was replaced: the document is unchanged and no count is shown.
        let count = match count {
            Ok(count) => count,
            Err(e) => {
                self.report_search_error(&e);
                return;
            }
        };
        let doc = self.doc_mut();
        // After a Selection-scope replacement keep the remembered bounds: the
        // selection left behind is the resized block (Replace All rewrote the
        // whole remembered range), so the scope survives and stays yellow.
        if in_sel {
            if let Some((s0, _)) = sel_bounds {
                // Replace All rewrote the whole block: the selection it left behind is the
                // new block, so the scope becomes exactly that.
                let end = doc.editor.selection.end();
                let (id, ver) = (doc.id, doc.version);
                self.find.selection_scope = Some((id, ver, s0, end));
                // No user-selection flag is set here: the replacement's
                // selection is programmatic, so only the remembered bounds
                // keep the scope alive. If nothing is left inside, the scoped
                // zero-count drop ends it; if matches remain, the live
                // selection still counts as the scope itself so Find Next
                // (wrap off included) starts from the block's first match.
                self.find.selection_scope_last_match = None;
                // Keep the painted yellow in step without waiting for a frame.
                self.tab_mut().view.find_scope = self.selection_scope_bounds_readonly();
            }
        }
        let msg = self.tf("find.replaced", "已取代 {n} 處", Some(count), None);
        self.find.info = Some(msg.clone());
        self.set_status(msg);
    }

    /// 「正則產生器」的一列：插入碼與其說明（說明的 i18n 鍵與繁中原文）
    fn generator_items(
        flavor: RegexFlavor,
        replace: bool,
    ) -> Vec<(&'static str, &'static str, &'static str)> {
        let mut v: Vec<(&'static str, &'static str, &'static str)> = Vec::new();
        if replace {
            // 取代框：標記引用＋換行／定位碼（依方言）
            for n in 1..=9 {
                let code: &'static str = match flavor {
                    RegexFlavor::UltraEdit => match n {
                        1 => "^1",
                        2 => "^2",
                        3 => "^3",
                        4 => "^4",
                        5 => "^5",
                        6 => "^6",
                        7 => "^7",
                        8 => "^8",
                        _ => "^9",
                    },
                    RegexFlavor::Unix => match n {
                        1 => "\\1",
                        2 => "\\2",
                        3 => "\\3",
                        4 => "\\4",
                        5 => "\\5",
                        6 => "\\6",
                        7 => "\\7",
                        8 => "\\8",
                        _ => "\\9",
                    },
                    RegexFlavor::Perl => match n {
                        1 => "$1",
                        2 => "$2",
                        3 => "$3",
                        4 => "$4",
                        5 => "$5",
                        6 => "$6",
                        7 => "$7",
                        8 => "$8",
                        _ => "$9",
                    },
                };
                v.push((code, "find.gen.ref", "標記引用"));
            }
            let codes: &[(&str, &str, &str)] = match flavor {
                RegexFlavor::UltraEdit => &[
                    ("^t", "find.gen.tab", "定位點"),
                    ("^p", "find.gen.crlf", "換行（CR/LF）"),
                    ("^r", "find.gen.cr", "回車（CR）"),
                    ("^n", "find.gen.lf", "換行（LF）"),
                    ("^^", "find.gen.caret", "字面 ^"),
                ],
                _ => &[
                    ("\\t", "find.gen.tab", "定位點"),
                    ("\\r\\n", "find.gen.crlf", "換行（CR/LF）"),
                    ("\\r", "find.gen.cr", "回車（CR）"),
                    ("\\n", "find.gen.lf", "換行（LF）"),
                ],
            };
            v.extend_from_slice(codes);
            return v;
        }
        match flavor {
            RegexFlavor::UltraEdit => v.extend_from_slice(&[
                ("%", "find.gen.line_start", "行首"),
                ("$", "find.gen.line_end", "行尾"),
                ("?", "find.gen.any", "任一字元"),
                ("*", "find.gen.atom_any", "前一項＋任意多字元"),
                ("+", "find.gen.one_or_more", "前一項一或多次"),
                ("++", "find.gen.zero_or_more", "前一項零或多次"),
                ("[ ]", "find.gen.char_set", "字元集"),
                ("[~ ]", "find.gen.neg_set", "補集字元集"),
                ("^{A^}^{B^}", "find.gen.either", "A 或 B"),
                ("^( )^", "find.gen.tagged", "標記群組（取代用 ^1–^9）"),
                ("^t", "find.gen.tab", "定位點"),
                ("^n", "find.gen.lf", "換行（LF）"),
                ("^r", "find.gen.cr", "回車（CR）"),
                ("^p", "find.gen.crlf", "換行（CR/LF）"),
                ("^b", "find.gen.pagebreak", "換頁符"),
                ("^1", "find.gen.backref", "反向引用"),
                ("^^", "find.gen.escape_next", "逸出下一字元"),
            ]),
            RegexFlavor::Unix => v.extend_from_slice(&[
                ("^", "find.gen.line_start", "行首"),
                ("$", "find.gen.line_end", "行尾"),
                (".", "find.gen.any", "任一字元"),
                ("*", "find.gen.zero_or_more", "零或多次"),
                ("+", "find.gen.one_or_more", "一或多次"),
                ("[ ]", "find.gen.char_set", "字元集"),
                ("[^ ]", "find.gen.neg_set", "補集字元集"),
                ("( )", "find.gen.tagged", "標記群組（取代用 \\1–\\9）"),
                ("|", "find.gen.either", "或"),
                ("\\d", "find.gen.digit", "數字"),
                ("\\D", "find.gen.nondigit", "非數字"),
                ("\\w", "find.gen.word_char", "文字字元"),
                ("\\W", "find.gen.nonword", "非文字字元"),
                ("\\s", "find.gen.space", "空白（不含換行）"),
                ("\\S", "find.gen.nonspace", "非空白"),
                ("\\t", "find.gen.tab", "定位點"),
                ("\\n", "find.gen.lf", "換行（LF）"),
                ("\\r", "find.gen.cr", "回車（CR）"),
                ("\\f", "find.gen.pagebreak", "換頁符"),
                ("\\v", "find.gen.vtab", "垂直定位"),
                ("\\p", "find.gen.crlf", "換行（CR/LF）"),
            ]),
            RegexFlavor::Perl => v.extend_from_slice(&[
                ("^", "find.gen.line_start", "行首"),
                ("$", "find.gen.line_end", "行尾"),
                (".", "find.gen.any", "任一字元"),
                ("*", "find.gen.zero_or_more", "零或多次"),
                ("*?", "find.gen.lazy_zero", "零或多次（惰性）"),
                ("+", "find.gen.one_or_more", "一或多次"),
                ("+?", "find.gen.lazy_one", "一或多次（惰性）"),
                ("?", "find.gen.zero_or_one", "零或一次"),
                ("??", "find.gen.lazy_zero_one", "零或一次（惰性）"),
                ("{n}", "find.gen.exactly_n", "重複 n 次"),
                ("{n,}", "find.gen.n_or_more", "重複 n 次以上"),
                ("{n,m}", "find.gen.n_to_m", "重複 n 到 m 次"),
                ("[ ]", "find.gen.char_set", "字元集"),
                ("[^ ]", "find.gen.neg_set", "補集字元集"),
                ("( )", "find.gen.group", "群組（取代用 $1–$9）"),
                ("(?: )", "find.gen.noncap", "非捕捉群組"),
                ("|", "find.gen.either", "或"),
                ("\\b", "find.gen.word_boundary", "字詞邊界"),
                ("\\B", "find.gen.non_boundary", "非字詞邊界"),
                ("(?= )", "find.gen.lookahead", "正向環視"),
                ("(?! )", "find.gen.neg_lookahead", "負向環視"),
                ("(?<= )", "find.gen.lookbehind", "正向後顧"),
                ("(?<! )", "find.gen.neg_lookbehind", "負向後顧"),
                ("\\d", "find.gen.digit", "數字"),
                ("\\D", "find.gen.nondigit", "非數字"),
                ("\\w", "find.gen.word_char", "文字字元"),
                ("\\W", "find.gen.nonword", "非文字字元"),
                ("\\s", "find.gen.space", "空白"),
                ("\\S", "find.gen.nonspace", "非空白"),
                ("\\t", "find.gen.tab", "定位點"),
                ("\\n", "find.gen.lf", "換行（LF）"),
                ("\\r", "find.gen.cr", "回車（CR）"),
            ]),
        }
        v
    }

    /// 套用擱置的產生器插入：把文字插到目標輸入框的游標處（於繪製輸入框之前執行）。
    fn apply_generator_insert(
        ctx: &egui::Context,
        edit_id: Option<egui::Id>,
        target: &mut String,
        text: &str,
    ) {
        let Some(id) = edit_id else {
            target.push_str(text);
            return;
        };
        let Some(mut st) = egui::TextEdit::load_state(ctx, id) else {
            target.push_str(text);
            return;
        };
        let caret = st
            .cursor
            .char_range()
            .map(|r| r.primary.index.0)
            .unwrap_or_else(|| target.chars().count());
        let caret = caret.min(target.chars().count());
        let byte = target
            .char_indices()
            .nth(caret)
            .map(|(i, _)| i)
            .unwrap_or(target.len());
        target.insert_str(byte, text);
        let new_caret = caret + text.chars().count();
        st.cursor.set_char_range(Some(egui::text::CCursorRange::one(
            egui::text::CCursor::new(new_caret),
        )));
        st.store(ctx, id);
    }

    /// 正則產生器彈層：兩列對齊（固定寬的等寬插入碼＋說明），整行可點、整行 hover；
    /// 回傳被點選的插入碼。
    fn generator_popup(
        ui: &egui::Ui,
        trigger: &egui::Response,
        open: &mut bool,
        items: &[(String, String)],
    ) -> Option<String> {
        if !*open || items.is_empty() {
            return None;
        }
        const ROW_H: f32 = 24.0;
        const ROW_PAD: f32 = 10.0;
        const CODE_GAP: f32 = 8.0;
        const MAX_LIST_W: f32 = 480.0;
        let mono = egui::TextStyle::Monospace.resolve(ui.style());
        let body = egui::TextStyle::Body.resolve(ui.style());
        let mut picked: Option<String> = None;
        egui::Popup::from_toggle_button_response(trigger)
            .open_bool(open)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show(|ui| {
                // 量出最寬的插入碼與說明，彈層寬度剛好容納（封頂 MAX_LIST_W）
                let mut code_w = 0.0f32;
                let mut desc_w = 0.0f32;
                for (insert, desc) in items {
                    code_w = code_w
                        .max(
                            ui.painter()
                                .layout_no_wrap(
                                    insert.clone(),
                                    mono.clone(),
                                    ui.visuals().text_color(),
                                )
                                .size()
                                .x,
                        )
                        .min(118.0);
                    desc_w = desc_w.max(
                        ui.painter()
                            .layout_no_wrap(desc.clone(), body.clone(), ui.visuals().text_color())
                            .size()
                            .x,
                    );
                }
                let list_w = (ROW_PAD * 2.0 + code_w + CODE_GAP + desc_w).clamp(240.0, MAX_LIST_W);
                ui.set_min_width(list_w);
                ui.set_max_width(list_w);
                egui::ScrollArea::vertical()
                    .max_height(624.0)
                    .show(ui, |ui| {
                        // 行寬填滿彈層內框：捲動軸才會貼著彈層右緣
                        let list_w = ui.available_width();
                        for (insert, desc) in items {
                            let (rect, resp) = ui.allocate_exact_size(
                                egui::vec2(list_w, ROW_H),
                                egui::Sense::click(),
                            );
                            resp.widget_info(|| {
                                WidgetInfo::labeled(Role::Button, true, &format!("{insert} {desc}"))
                            });
                            let hovered = ui.rect_contains_pointer(rect);
                            if hovered {
                                ui.painter().rect_filled(
                                    rect,
                                    4.0,
                                    ui.visuals().widgets.hovered.weak_bg_fill,
                                );
                            }
                            // 插入碼欄寬＝實測最寬插入碼，說明列緊隨其後；說明過長截斷（自動加 …）並以 tooltip 補全文
                            let code_col = code_w.min(rect.width() - ROW_PAD * 2.0);
                            let mut code_job = egui::text::LayoutJob {
                                wrap: egui::text::TextWrapping::truncate_at_width(code_col),
                                ..Default::default()
                            };
                            code_job.append(
                                insert,
                                0.0,
                                egui::TextFormat::simple(mono.clone(), ui.visuals().text_color()),
                            );
                            let code_galley = ui.painter().layout_job(code_job);
                            ui.painter().galley(
                                egui::pos2(
                                    rect.left() + ROW_PAD,
                                    rect.center().y - code_galley.size().y / 2.0,
                                ),
                                code_galley,
                                ui.visuals().text_color(),
                            );
                            let desc_x = rect.left() + ROW_PAD + code_col + CODE_GAP;
                            let mut desc_job = egui::text::LayoutJob {
                                wrap: egui::text::TextWrapping::truncate_at_width(
                                    (rect.right() - desc_x - ROW_PAD).max(0.0),
                                ),
                                ..Default::default()
                            };
                            desc_job.append(
                                desc,
                                0.0,
                                egui::TextFormat::simple(body.clone(), ui.visuals().text_color()),
                            );
                            let desc_galley = ui.painter().layout_job(desc_job);
                            ui.painter().galley(
                                egui::pos2(desc_x, rect.center().y - desc_galley.size().y / 2.0),
                                desc_galley,
                                ui.visuals().text_color(),
                            );
                            if resp.clicked() {
                                picked = Some(insert.clone());
                            }
                            if hovered {
                                resp.on_hover_text(desc);
                            }
                        }
                    });
            });
        if picked.is_some() {
            *open = false;
        }
        picked
    }

    pub fn find_bar(&mut self, ui: &mut egui::Ui) {
        // Matches are highlighted in the editor only while the window is open.
        if self.find.visible {
            self.update_live_search();
        }
        // A user selection or click made since the last frame resets the
        // highlighted range even when no search runs this frame (O(1), no
        // rescan). It also arms the FIRST search that follows: the pending
        // flag set here is what lets `arm_scope_from_selection` take the
        // live selection as the new range when the user presses Next /
        // Previous / Replace. The paint path itself never arms the scope.
        if std::mem::take(&mut self.tab_mut().view.user_selected) {
            self.finish_selection_scope();
            // The click or drag that set the flag replaced the live selection
            // with the user's own one: an old find result no longer describes
            // it, so a later search may arm from it again.
            self.find.selection_scope_last_match = None;
            self.tab_mut().view.scope_arm_pending = true;
        }
        // While the "Selected text" scope is in use, feed the view the user's
        // remembered selection so the painting keeps it visible (read-only).
        self.tab_mut().view.find_scope =
            if self.find.visible && self.effective_scope() == SearchScope::Selection {
                self.selection_scope_bounds_readonly()
            } else {
                None
            };
        // Under that scope only the matches a search can reach are highlighted; without a
        // range there are none.
        let selection_only = self.effective_scope() == SearchScope::Selection;
        let range = if selection_only {
            self.highlight_range()
        } else {
            None
        };
        let highlight = if self.find.visible && (range.is_some() || !selection_only) {
            self.find
                .live
                .regex
                .clone()
                .map(|re| (re, self.find.live.pattern_id))
        } else {
            None
        };
        let view = &mut self.tab_mut().view;
        view.find_regex = highlight;
        view.find_regex_range = range;
        // 上一幀點選的產生器插入：在繪製輸入框之前套用（繪製後不插文本）
        if let Some((replace, text)) = self.find.pending_generator.take() {
            let id = if replace {
                self.find.replace_edit_id
            } else {
                self.find.query_edit_id
            };
            let target = if replace {
                &mut self.find.replacement
            } else {
                &mut self.find.query
            };
            Self::apply_generator_insert(ui.ctx(), id, target, &text);
        }
        if !self.find.visible {
            // 視窗關閉：還原「過濾行」接管前的摺疊狀態
            self.restore_filtered_folds();
            // 關閉後重開時重新應用一次記憶位置
            self.find.pos_applied = false;
            return;
        }
        let mut close = false;
        let mut do_next = None;
        // Whether an action-row BUTTON was clicked this frame (the Enter paths in the
        // boxes never set it).
        let mut button_clicked = false;
        let mut do_replace = false;
        let mut do_replace_all = false;
        // 繪製前的彈層狀態：egui 的 Popup 在自己的 show() 內處理 Esc 並回寫旗標，
        // 幀末檢查時旗標已是 false，必須以繪製前的狀態判斷這一下 Esc 是否歸彈層。
        let dropdown_open = self.find.history_open
            || self.find.replace_history_open
            || self.find.quick_history_open
            || self.find.find_generator_open
            || self.find.replace_generator_open;
        let hex_doc = self.doc().mode == EditMode::Hex;
        let can_replace = !hex_doc && !self.doc().read_only;
        // 「選定文字」範圍需要一般選取範圍；沒有（或為欄位選取）時停用「全部取代」
        let can_replace_all = self.effective_scope() != SearchScope::Selection || {
            let s = self.doc().editor.selection;
            !s.is_empty() && !s.is_block()
        };
        let lbl_need_range = self
            .t("find.in_selection_need_range", NEED_RANGE)
            .to_string();
        let lbl_scope_current = self.t("find.scope_current", "當前文件");
        let lbl_scope_selection = self.t("find.scope_selection", "選定文字");
        let lbl_scope_all = self.t("find.scope_all", "所有打開文件");
        let scope_labels = (
            lbl_scope_current.to_string(),
            lbl_scope_selection.to_string(),
            lbl_scope_all.to_string(),
        );
        // 先取出譯文，避免與下方對欄位的可變借用重疊
        let lbl_find = form::bare(self.t("find.find", "尋找：")).to_string();
        let lbl_hex_hint = self
            .t("find.hex_hint", "十六進位，例如 4D 61 64")
            .to_string();
        let with_keys = |name: String, c: C| match self.shortcut_text(c, ui.ctx()) {
            keys if keys.is_empty() => name,
            keys => format!("{name} ({keys})"),
        };
        let lbl_prev = self.t("find.prev_btn", "上一個");
        let lbl_next = self.t("find.next_btn", "下一個");
        let lbl_prev_tip = with_keys(
            plain_label(&self.cmd_text(C::FindPrevious)),
            C::FindPrevious,
        );
        let lbl_next_tip = with_keys(plain_label(&self.cmd_text(C::FindNext)), C::FindNext);
        let lbl_case = self.t("fif.case", "區分大小寫");
        let lbl_word = self.t("fif.whole_word", "全字比對");
        let lbl_regex = self.t("find.regex_toggle", "使用正則");
        let lbl_hex = self.t("find.hex_hint", "十六進位，例如 4D 61 64");
        let lbl_wrap = self.t("find.wrap", "循環");
        let lbl_find_tip = self.t("find.history", "尋找歷史");
        let lbl_hist_remove = self.t("find.history_remove", "移除此紀錄");
        let lbl_hist_clear = self.t("find.history_clear", "清空搜尋紀錄");
        let lbl_replace = form::bare(self.t("find.replace", "取代：")).to_string();
        let lbl_replace_btn = self.t("find.replace_btn", "取代");
        let lbl_replace_all = self.t("find.replace_all", "全部取代");
        let lbl_not_found = self.t("find.not_found", "找不到符合的文字");
        // The live result: "3 / 12", "12 matches", "No results" or why the query is invalid.
        let live = &self.find.live;
        // The failure's title stands in the status row; the engine's reason is its hover text.
        let error = live.error.as_ref().map(|e| self.search_error(e));
        // Under the "Selected text" scope the status shows the scoped count while a range
        // is armed. Without one — before the first search, or after the search ran through
        // and cleared the range — whole-document numbers would be misleading here, so no
        // count is shown at all until a search arms the range again.
        let scoped = self.effective_scope() == SearchScope::Selection;
        let (cur, total, have_count) = match (live.scope_total, live.scope_current) {
            (Some(n), c) => (c, n, true),
            (None, _) if scoped => (None, 0, false),
            (None, _) => (live.current, live.total, true),
        };
        // The same number the label shows: a remembered scope with zero matches inside
        // marks the query box red even though the whole-document total is nonzero.
        let failed = !self.find.query.is_empty()
            && !hex_doc
            && (live.error.is_some() || have_count && total == 0);
        let status = if self.find.query.is_empty() || hex_doc {
            None
        } else if let Some(e) = &error {
            Some((e.title.clone(), true))
        } else if !have_count {
            // "Selected text" scope without an armed range: no count to show.
            None
        } else if total == 0 {
            Some((self.t("find.no_results", "無結果").to_string(), true))
        } else if let Some(i) = cur {
            Some((format!("{i} / {}", total), false))
        } else {
            Some((
                self.tf("find.count_n", "共 {n} 個符合", Some(total), None),
                false,
            ))
        };
        let error_detail = error.as_ref().and_then(|e| e.reason.clone());
        // Non-modal floating window with the same title bar and close button as the dialogs
        // (dragged by its title); egui remembers where it was moved.
        let ctx = ui.ctx().clone();
        let screen = ctx.content_rect();
        let title_str = self.t("find.window_title", "尋找和取代").to_string();
        let mut window_open = true;
        let mut win = egui::Window::new(title_str.clone())
            .pivot(egui::Align2::RIGHT_TOP)
            .resizable(false)
            .collapsible(false)
            .open(&mut window_open)
            .default_pos(egui::pos2(screen.right() - 16.0, screen.top() + 48.0));
        // 只在彈出的第一幀回到上次位置；若每幀都強制定位，會覆蓋 egui 的拖動增量而拖不動
        if !self.find.pos_applied {
            if let Some((x, y)) = self.settings.find_window_pos {
                win = win.current_pos(egui::pos2(x, y));
            }
            self.find.pos_applied = true;
        }
        let inner = win.show(&ctx, |ui| {
            let full = ui.max_rect();
            let m = ui.style().spacing.window_margin;
            // 統一間距節奏
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 6.0);
            // 查找／替換兩個分頁（取代原本「取代…」摺疊鈕）：Ctrl+F 開查找頁、Ctrl+H 開替換頁。
            // 頁籤樣式復用 File View 停靠欄的 flat_tab（與其完全一致的外觀）。
            let lbl_tab_find = self.t("find.tab_find", "尋找");
            let lbl_tab_replace = self.t("find.tab_replace", "取代");
            // 頁籤條：底色與基線越過窗框 margin 延伸到視窗兩端（封口）；頁籤仍錨定內容區。
            // It also reaches up through the window's top margin to the title bar's divider, so
            // no strip of window background is left between the two.
            let strip_top = ui.cursor().top() - m.top as f32;
            let strip = egui::Rect::from_min_max(
                egui::pos2(full.left() - m.left as f32, strip_top),
                egui::pos2(
                    full.right() + m.right as f32,
                    strip_top + form::TAB_STRIP_HEIGHT,
                ),
            );
            ui.painter().rect_filled(strip, 0, form::tab_strip_bg(ui));
            let tab_rect = egui::Rect::from_min_max(
                egui::pos2(strip.left() + 8.0, strip.top() + 2.0),
                egui::pos2(strip.right() - 8.0, strip.bottom()),
            );
            let mut tab_ui = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt("find-window-tabs")
                    .max_rect(tab_rect)
                    .layout(egui::Layout::left_to_right(egui::Align::Center)),
            );
            tab_ui.spacing_mut().item_spacing.x = 0.0;
            let mut active_rect = None;
            let tabs = [
                (!self.find.replace, &*lbl_tab_find, false, "find-tab-find"),
                (
                    self.find.replace,
                    &*lbl_tab_replace,
                    true,
                    "find-tab-replace",
                ),
            ];
            for (selected, label, to_replace, salt) in tabs {
                let item = form::flat_tab(
                    &mut tab_ui,
                    salt,
                    label,
                    selected,
                    ui.visuals().panel_fill,
                    None,
                );
                if item.body.clicked() && self.find.replace != to_replace {
                    self.find.replace = to_replace;
                    self.find.info = None;
                }
                if selected {
                    active_rect = Some(item.rect);
                }
            }
            form::tab_strip_baseline(ui, strip, active_rect);
            ui.add_space(form::TAB_STRIP_HEIGHT + 2.0 - m.top as f32);
            {
                bar_style(ui);
                // 版面（UE 收起態同構）：整行輸入框 → 下方一排：左齒輪／右操作按鈕 → 選項區
                // 表頭列：「查找：」標籤＋右側歷史時鐘鈕（仿 UE，框外右上）
                let mut hist_clicked = false;
                let hist_btn = std::cell::RefCell::new(None::<egui::Response>);
                let mut gen_clicked = false;
                let gen_btn = std::cell::RefCell::new(None::<egui::Response>);
                let lbl_generator = self.t("find.generator", "正規產生器");
                ui.horizontal(|ui| {
                    ui.label(form::row_label(ui, &lbl_find));
                    // UE 同構：最右是「.*」正則產生器，其次是歷史時鐘
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let g = form::icon_button(
                            ui,
                            egui::Button::new(".*").frame(false),
                            &lbl_generator,
                            &lbl_generator,
                        );
                        gen_clicked = g.clicked();
                        gen_btn.borrow_mut().replace(g);
                        let b = form::icon_button(
                            ui,
                            egui::Button::new("🕘").frame(false),
                            lbl_find_tip,
                            lbl_find_tip,
                        );
                        hist_clicked = b.clicked();
                        hist_btn.borrow_mut().replace(b);
                    });
                });
                if gen_clicked {
                    self.find.find_generator_open = !self.find.find_generator_open;
                }
                if self.find.find_generator_open {
                    if let Some(trigger) = gen_btn.borrow().as_ref() {
                        let items: Vec<(String, String)> =
                            Self::generator_items(self.settings.search_regex_flavor, false)
                                .into_iter()
                                .map(|(c, k, z)| (c.to_string(), self.t(k, z).to_string()))
                                .collect();
                        if let Some(text) = Self::generator_popup(
                            ui,
                            trigger,
                            &mut self.find.find_generator_open,
                            &items,
                        ) {
                            self.find.pending_generator = Some((false, text));
                        }
                    }
                }
                if hist_clicked {
                    self.find.history_open = !self.find.history_open;
                }
                if self.find.history_open {
                    if let Some(trigger) = hist_btn.borrow().as_ref() {
                        match history_dropdown(
                            ui,
                            trigger,
                            &mut self.find.history_open,
                            &self.settings.recent_finds,
                            &lbl_hist_remove,
                            &lbl_hist_clear,
                        ) {
                            HistAction::Pick(h) => self.find.query = h,
                            HistAction::Remove(h) => self.settings.recent_finds.retain(|x| *x != h),
                            HistAction::Clear => self.settings.recent_finds.clear(),
                            HistAction::None => {}
                        }
                    }
                }
                // 查找框：多行、撐滿整行，可搜尋含換行的內容（跨行比對見 `core::search::find_in_spans`）。
                let hint = if self.find.hex {
                    lbl_hex_hint.clone()
                } else {
                    String::new()
                };
                let hint = if hint.is_empty() {
                    self.t("find.find_what", "尋找內容…").to_string()
                } else {
                    hint
                };
                let field = multiline_field(ui, "find-query", &mut self.find.query, &hint, failed);
                self.find.query_edit_id = Some(field.response.id);
                if let Some(shift) = field.enter {
                    do_next = Some(shift);
                }
                if field.response.changed() {
                    self.find.info = None;
                }
                // 開啟查找視窗時聚焦並全選，以便直接輸入新的搜尋文字
                if std::mem::take(&mut self.find.focus) {
                    field.response.request_focus();
                    focus_select_all(ui.ctx(), field.response.id, &self.find.query);
                }
                let lbl_options = self.t("find.options", "選項");

                // 狀態列：固定一行的槽位（有無內容高度都不變，避免推擠布局）
                ui.horizontal(|ui| {
                    ui.set_min_height(ui.text_style_height(&egui::TextStyle::Body) + 4.0);
                    if let Some((text, bad)) = &status {
                        let text = RichText::new(text.as_str());
                        let label = ui.label(if *bad {
                            text.color(ui.visuals().error_fg_color)
                        } else {
                            text.weak()
                        });
                        if let Some(detail) = &error_detail {
                            label.on_hover_text(detail.as_str());
                        }
                    } else if let Some(info) = self
                        .find
                        .info
                        .as_deref()
                        .filter(|i| !i.is_empty() && (hex_doc || *i != lbl_not_found))
                    {
                        ui.label(RichText::new(info).weak());
                    }
                });
                if self.find.replace {
                    // 替換頁：取代框（與查找框同高）→ 操作排：左齒輪＋選定文字核取方塊、右下一個／替換／全部取代（無上一個）
                    let lbl_rep_hist_tip = self.t("find.replace_history_tip", "取代歷史");
                    let mut rep_hist_clicked = false;
                    let rep_hist_btn = std::cell::RefCell::new(None::<egui::Response>);
                    let mut rep_gen_clicked = false;
                    let rep_gen_btn = std::cell::RefCell::new(None::<egui::Response>);
                    ui.horizontal(|ui| {
                        ui.label(form::row_label(ui, &lbl_replace));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let g = form::icon_button(
                                ui,
                                egui::Button::new(".*").frame(false),
                                &lbl_generator,
                                &lbl_generator,
                            );
                            rep_gen_clicked = g.clicked();
                            rep_gen_btn.borrow_mut().replace(g);
                            let b = form::icon_button(
                                ui,
                                egui::Button::new("🕘").frame(false),
                                lbl_rep_hist_tip,
                                lbl_rep_hist_tip,
                            );
                            rep_hist_clicked = b.clicked();
                            rep_hist_btn.borrow_mut().replace(b);
                        });
                    });
                    if rep_gen_clicked {
                        self.find.replace_generator_open = !self.find.replace_generator_open;
                    }
                    if self.find.replace_generator_open {
                        if let Some(trigger) = rep_gen_btn.borrow().as_ref() {
                            let items: Vec<(String, String)> =
                                Self::generator_items(self.settings.search_regex_flavor, true)
                                    .into_iter()
                                    .map(|(c, k, z)| (c.to_string(), self.t(k, z).to_string()))
                                    .collect();
                            if let Some(text) = Self::generator_popup(
                                ui,
                                trigger,
                                &mut self.find.replace_generator_open,
                                &items,
                            ) {
                                self.find.pending_generator = Some((true, text));
                            }
                        }
                    }
                    if rep_hist_clicked {
                        self.find.replace_history_open = !self.find.replace_history_open;
                    }
                    if self.find.replace_history_open {
                        if let Some(trigger) = rep_hist_btn.borrow().as_ref() {
                            match history_dropdown(
                                ui,
                                trigger,
                                &mut self.find.replace_history_open,
                                &self.settings.recent_replaces,
                                &lbl_hist_remove,
                                &lbl_hist_clear,
                            ) {
                                HistAction::Pick(h) => self.find.replacement = h,
                                HistAction::Remove(h) => {
                                    self.settings.recent_replaces.retain(|x| *x != h)
                                }
                                HistAction::Clear => self.settings.recent_replaces.clear(),
                                HistAction::None => {}
                            }
                        }
                    }
                    let field = multiline_field(
                        ui,
                        "find-replace",
                        &mut self.find.replacement,
                        &lbl_replace,
                        false,
                    );
                    self.find.replace_edit_id = Some(field.response.id);
                    // 純 Enter＝替換（與「替換」鈕相同）；唯讀或十六進位文件不回應
                    if field.enter.is_some() && can_replace {
                        do_replace = true;
                    }
                    // 操作區（UE 同構）：右欄縱排貼內容右緣；左欄＝選定文字核取方塊＋左下角齒輪
                    let pressed = action_row(
                        ui,
                        "replace-actions",
                        full,
                        &[
                            ActionButton {
                                label: lbl_next,
                                tip: lbl_next_tip.as_str(),
                                action: FindAction::Next,
                                enabled: true,
                                disabled_tip: "",
                                primary: true,
                            },
                            ActionButton {
                                label: lbl_replace_btn,
                                tip: "",
                                action: FindAction::Replace,
                                enabled: can_replace,
                                disabled_tip: "",
                                primary: false,
                            },
                            // 「全部取代」另受「只在選取範圍內」約束；停用時以 tooltip 說明原因
                            ActionButton {
                                label: lbl_replace_all,
                                tip: "",
                                action: FindAction::ReplaceAll,
                                enabled: can_replace && can_replace_all,
                                disabled_tip: if can_replace_all {
                                    ""
                                } else {
                                    lbl_need_range.as_str()
                                },
                                primary: false,
                            },
                        ],
                        // 三顆按鈕縱排的高度已足夠容納左欄三行
                        0.0,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            Self::scope_radios(ui, &mut self.settings.search_scope, &scope_labels);
                            options_gear_bottom(ui, lbl_options, &mut self.find.options_open);
                        },
                    );
                    button_clicked |= pressed != FindAction::None;
                    match pressed {
                        FindAction::Next => do_next = Some(false),
                        FindAction::Replace => do_replace = true,
                        FindAction::ReplaceAll => do_replace_all = true,
                        FindAction::None | FindAction::Previous => {}
                    }
                } else {
                    // 查找頁操作排（與替換頁同一套處理）：右欄＝上一個／下一個縱排貼右緣；左欄齒輪貼底
                    let pressed = action_row(
                        ui,
                        "find-actions",
                        full,
                        &[
                            ActionButton {
                                label: lbl_prev,
                                tip: lbl_prev_tip.as_str(),
                                action: FindAction::Previous,
                                enabled: true,
                                disabled_tip: "",
                                primary: false,
                            },
                            ActionButton {
                                label: lbl_next,
                                tip: lbl_next_tip.as_str(),
                                action: FindAction::Next,
                                enabled: true,
                                disabled_tip: "",
                                primary: true,
                            },
                        ],
                        // 左欄三行（範圍兩行＋齒輪）比兩顆按鈕更高：抬高整排避免出界
                        74.0,
                        // 左欄＝查找範圍三選一（仿 UE「In:」：第 3 個另起一行，齒輪貼排底上 5px）
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            Self::scope_radios(ui, &mut self.settings.search_scope, &scope_labels);
                            options_gear_bottom(ui, lbl_options, &mut self.find.options_open);
                        },
                    );
                    button_clicked |= pressed != FindAction::None;
                    match pressed {
                        FindAction::Next => do_next = Some(false),
                        FindAction::Previous => do_next = Some(true),
                        FindAction::None | FindAction::Replace | FindAction::ReplaceAll => {}
                    }
                }
                // The options the gear folds out: one switch row each, in the same card as the
                // "Match" options of Find in Files.
                if self.find.options_open {
                    form::section(ui, "", |s| {
                        s.toggle(lbl_word, &mut self.settings.search_whole_word);
                        s.toggle(lbl_case, &mut self.settings.search_match_case);
                        // UE 式方言選擇併入正則同一行：平時收起，未勾正則時隨行停用置灰，
                        // 讓使用者一眼看出正則有多種方言可選、目前選的是哪一種。
                        s.toggle_with_right(lbl_regex, &mut self.settings.search_regex, |ui| {
                            egui::ComboBox::from_id_salt("find-regex-flavor")
                                .selected_text(flavor_label(self.settings.search_regex_flavor))
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    // 與 UltraEdit 相同的選項順序
                                    for f in [
                                        RegexFlavor::UltraEdit,
                                        RegexFlavor::Perl,
                                        RegexFlavor::Unix,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.settings.search_regex_flavor,
                                            f,
                                            flavor_label(f),
                                        );
                                    }
                                })
                                .response
                        });
                        s.toggle(lbl_hex, &mut self.find.hex);
                        s.toggle(lbl_wrap, &mut self.settings.search_wrap_around);
                        // 「過濾行」：顯示／隱藏兩個單選併入同一行（未勾過濾時停用）
                        let lbl_filter = self.t("find.filter_lines", "過濾行");
                        let lbl_show = self.t("find.filter_show", "顯示");
                        let lbl_hide = self.t("find.filter_hide", "隱藏");
                        s.toggle_with_right(
                            lbl_filter,
                            &mut self.settings.find_filter_lines,
                            |ui| {
                                let show = ui.radio_value(
                                    &mut self.settings.find_filter_show,
                                    true,
                                    lbl_show,
                                );
                                let hide = ui.radio_value(
                                    &mut self.settings.find_filter_show,
                                    false,
                                    lbl_hide,
                                );
                                show | hide
                            },
                        );
                    });
                }
                // While a dialog or a confirmation box is open, Esc belongs to it
                // first: one press closes the box, the next closes the window. A
                // history dropdown showing over the window takes this press as
                // well: the window closes on the next one.
                if self.dialog.is_none()
                    && self.confirm.is_none()
                    && ui.input(|i| i.key_pressed(Key::Escape))
                {
                    if dropdown_open {
                        self.find.history_open = false;
                        self.find.replace_history_open = false;
                        self.find.quick_history_open = false;
                        self.find.find_generator_open = false;
                        self.find.replace_generator_open = false;
                    } else {
                        close = true;
                    }
                }
            }
        });
        close |= !window_open;
        // 拖動結束或關閉時記住位置並寫入設定（拖動中每幀存檔太頻繁）
        if let Some(r) = inner {
            let p = r.response.rect.right_top();
            let pos = (p.x, p.y);
            if close || r.response.drag_stopped() {
                if self.settings.find_window_pos != Some(pos) {
                    self.settings.find_window_pos = Some(pos);
                    self.save_settings();
                }
            }
        }
        if let Some(back) = do_next {
            self.find_next(back);
        }
        if do_replace {
            self.replace_once();
        }
        if do_replace_all {
            self.replace_all();
        }
        // A button took the click (egui then drops the TextEdit focus); hand focus back to
        // the query box so the user can keep typing. The Enter paths never come through
        // here, so Enter in the replacement box keeps its focus there and still means
        // Replace (Esc still returns focus to the editor via `close`).
        if button_clicked && let Some(id) = self.find.query_edit_id {
            ui.ctx().memory_mut(|m| m.request_focus(id));
        }
        if close {
            self.find.visible = false;
            self.tab_mut().view.find_regex = None;
            self.tab_mut().view.find_scope = None;
            self.focus_editor = true;
        }
    }

    pub fn goto_bar(&mut self, ui: &mut egui::Ui) {
        if !self.goto.visible {
            return;
        }
        let mut go = false;
        let mut close = false;
        let hex_mode = self.doc().mode == EditMode::Hex;
        let line_count = self.doc().editor.lines.len();
        let lbl_goto_pos = self.t("find.goto_pos", "移至位置（位元組，可用 0x 十六進位）：");
        let lbl_goto_line = self.t("find.goto_line", "移至行（行號 或 行:欄）：");
        let lbl_go = self.t("find.go", "跳轉");
        let lbl_close = self.t("find.close", "關閉 (Esc)");
        let lbl_by_bytes = self.t("find.by_bytes", "依位元組位置");
        bar_frame(ui).show(ui, |ui| {
            bar_style(ui);
            ui.horizontal_wrapped(|ui| {
                let by_pos = self.goto.by_position || hex_mode;
                let label = if by_pos { lbl_goto_pos } else { lbl_goto_line };
                // As wide as the wider label, so switching between line and position leaves
                // the field, Go and the byte switch (just clicked) where they were.
                let label_width = [lbl_goto_line, lbl_goto_pos]
                    .iter()
                    .map(|l| {
                        egui::WidgetText::from(form::row_label(ui, l))
                            .into_galley(
                                ui,
                                Some(egui::TextWrapMode::Extend),
                                f32::INFINITY,
                                egui::TextStyle::Body,
                            )
                            .size()
                            .x
                    })
                    .fold(0.0, f32::max);
                ui.allocate_ui_with_layout(
                    egui::vec2(label_width, ui.spacing().interact_size.y),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_min_width(label_width);
                        ui.label(form::row_label(ui, label));
                    },
                );
                // The valid range as a placeholder.
                let hint = if by_pos {
                    format!("0 – {}", self.goto_byte_size(hex_mode))
                } else {
                    format!("1 – {line_count}")
                };
                // Named by its label without the format note in brackets.
                let name = form::bare(label);
                let name = name
                    .split(['（', '('])
                    .next()
                    .unwrap_or(name)
                    .trim()
                    .to_string();
                let resp = ui
                    .add(
                        egui::TextEdit::singleline(&mut self.goto.input)
                            .desired_width(160.0)
                            // The field is taller than one text row: keep its text level
                            // with the label and buttons beside it.
                            .align(egui::Align2::LEFT_CENTER)
                            .hint_text(hint),
                    )
                    .accessible_name(name);
                if self.goto.error.is_some() {
                    ui.painter().rect_stroke(
                        resp.rect,
                        6.0,
                        egui::Stroke::new(1.0, ui.visuals().error_fg_color),
                        egui::StrokeKind::Inside,
                    );
                }
                if resp.changed() {
                    self.goto.error = None;
                }
                if std::mem::take(&mut self.goto.focus) {
                    resp.request_focus();
                }
                if resp.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                    go = true;
                }
                if super::dialogs::primary_button(ui, lbl_go).clicked() {
                    go = true;
                }
                if !hex_mode {
                    form::toggle_chip(ui, &mut self.goto.by_position, lbl_by_bytes, lbl_by_bytes);
                }
                if let Some(e) = &self.goto.error {
                    ui.colored_label(ui.visuals().error_fg_color, e);
                }
                // A full-height × like the other close buttons, pinned to the right end: the
                // layout takes the rest of the row, so the bar spans the editor and the ×
                // stays put whatever the label, mode or error.
                let x = ui
                    .with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        form::remove_button(ui, lbl_close, lbl_close)
                    })
                    .inner;
                if x.clicked()
                    || (self.dialog.is_none()
                        && self.confirm.is_none()
                        && ui.input(|i| i.key_pressed(Key::Escape)))
                {
                    close = true;
                }
            });
        });
        if go {
            match self.goto_target() {
                Ok(()) => {
                    self.goto.visible = false;
                    self.goto.error = None;
                    self.focus_editor = true;
                }
                Err(e) => self.goto.error = Some(e),
            }
        }
        if close {
            self.goto.visible = false;
            self.focus_editor = true;
        }
    }

    /// The current document's size in bytes: the hex buffer's length, or the text as it
    /// would be saved, measured again only after an edit.
    fn goto_byte_size(&mut self, hex_mode: bool) -> usize {
        let doc = self.doc();
        if hex_mode && let Some(hb) = &doc.hex {
            return hb.len();
        }
        let key = (doc.id, doc.version);
        match self.goto.byte_size {
            Some((id, version, size)) if (id, version) == key => size,
            _ => {
                let size = doc.encoded_size();
                self.goto.byte_size = Some((key.0, key.1, size));
                size
            }
        }
    }

    fn goto_target(&mut self) -> Result<(), String> {
        let input = self.goto.input.trim().to_string();
        // 不借用 self，錯誤字串稍後再翻譯
        let parse_num = |s: &str| -> Result<usize, String> {
            let s = s.trim();
            let r = if let Some(h) = s.strip_prefix("0x").or_else(|| s.strip_prefix("0X")) {
                usize::from_str_radix(h, 16)
            } else if let Some(h) = s.strip_suffix(['h', 'H']) {
                usize::from_str_radix(h, 16)
            } else {
                s.parse()
            };
            r.map_err(|_| s.to_string())
        };
        let hex_mode = self.doc().mode == EditMode::Hex;
        if self.goto.by_position || hex_mode {
            let off = parse_num(&input)
                .map_err(|tok| self.tf("find.bad_number", "無效的數字：{q}", None, Some(&tok)))?;
            let doc = self.doc_mut();
            if hex_mode {
                let hb = doc.hex.as_mut().unwrap();
                let off = off.min(hb.len());
                hb.move_to(off, false);
                hb.top_row = (off / crate::core::hexbuf::BYTES_PER_ROW).saturating_sub(5);
            } else {
                // 依編碼換算位元組位移對應的文字位置
                let target = off;
                let mut pos = TextPosition::new(0, 0);
                let nl = encoding::encoded_len(doc.newline.newline_str(), doc.encoding);
                let mut acc = if doc.has_bom {
                    encoding::bom_bytes(doc.encoding).len()
                } else {
                    0
                };
                'outer: for (li, line) in doc.editor.lines.iter().enumerate() {
                    let line_len = encoding::encoded_len(line, doc.encoding);
                    if acc + line_len >= target {
                        let mut col = 0;
                        let mut b = acc;
                        for (ci, c) in line.chars().enumerate() {
                            let cl =
                                encoding::encoded_len(c.encode_utf8(&mut [0; 4]), doc.encoding);
                            if b + cl > target {
                                col = ci;
                                pos = TextPosition::new(li, col);
                                break 'outer;
                            }
                            b += cl;
                            col = ci + 1;
                        }
                        pos = TextPosition::new(li, col);
                        break;
                    }
                    acc += line_len + nl;
                    pos = TextPosition::new(li, line.chars().count());
                }
                let from = doc.editor.selection.head;
                doc.record_jump(from);
                doc.editor.set_caret(pos.line, pos.col);
            }
        } else {
            let mut parts = input.splitn(2, [':', ',']);
            let line = parse_num(parts.next().unwrap_or(""))
                .map_err(|tok| self.tf("find.bad_number", "無效的數字：{q}", None, Some(&tok)))?
                .max(1);
            let col = match parts.next() {
                Some(s) => parse_num(s)
                    .map_err(|tok| self.tf("find.bad_number", "無效的數字：{q}", None, Some(&tok)))?
                    .max(1),
                None => 1,
            };
            let doc = self.doc_mut();
            let from = doc.editor.selection.head;
            doc.record_jump(from);
            doc.editor.set_caret(line - 1, col - 1);
        }
        self.tab_mut().view.ensure_visible = true;
        Ok(())
    }

    /// 顯示訊息對話框（供其他模組使用）
    pub fn message(&mut self, title: &str, text: impl Into<String>) {
        self.confirm = Some(Confirm::Message {
            title: title.into(),
            text: text.into(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_live_counts_and_keys_only_invalidate_what_changed() {
        let opts = SearchOptions::new(false, false, false);
        let p = pattern_key("ab", false, opts, "UTF-8");
        assert_ne!(
            selection_key(TextPosition::new(0, 0), TextPosition::new(0, 1)),
            selection_key(TextPosition::new(1, 1), TextPosition::new(1, 3))
        );
        assert_eq!(counts_key(7, 3, p), counts_key(7, 3, p));
        assert_ne!(
            counts_key(7, 3, p),
            counts_key(7, 4, p),
            "an edit must invalidate the counts"
        );
        assert_ne!(
            counts_key(7, 3, p),
            counts_key(8, 3, p),
            "another document must invalidate the counts"
        );
        assert_ne!(
            p,
            pattern_key("ab", false, SearchOptions::new(true, false, false), "UTF-8"),
            "an option change must invalidate the pattern"
        );
        assert_ne!(
            p,
            pattern_key(
                "ab",
                false,
                SearchOptions {
                    flavor: RegexFlavor::Perl,
                    ..opts
                },
                "UTF-8"
            ),
            "a flavor change must invalidate the pattern"
        );
        assert_ne!(
            p,
            pattern_key("ab", false, opts, "BIG5"),
            "a different encoding must invalidate the pattern"
        );
        // The joined copy follows the document version only, never the pattern.
        assert_eq!(joined_key(7, 3), joined_key(7, 3));
        assert_ne!(joined_key(7, 3), joined_key(7, 4));
        assert_ne!(joined_key(7, 3), joined_key(8, 3));
    }

    #[test]
    fn test_char_index_and_line_col_convert_each_way() {
        let text = "ab\n中c\n\nend";
        let at = [
            (0, 0, 0),
            (1, 0, 1),
            (2, 0, 2),
            (3, 1, 0),
            (4, 1, 1),
            (5, 1, 2),
            (6, 2, 0),
            (7, 3, 0),
            (8, 3, 1),
            (9, 3, 2),
        ];
        for (idx, line, col) in at {
            assert_eq!(char_index_to_line_col(text, idx), (line, col), "char {idx}");
            assert_eq!(
                line_col_to_char_index(text, line, col),
                idx,
                "line {line} col {col}"
            );
        }
        // Past the end: the last line, at its end.
        assert_eq!(char_index_to_line_col(text, 99), (3, 3));
    }
}
