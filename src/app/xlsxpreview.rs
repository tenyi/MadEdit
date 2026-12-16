//! Spreadsheet preview: reads the current `.xlsx` / `.xlsm` / `.xls` document's
//! worksheets with calamine and draws an Excel-style grid with
//! `egui_extras::TableBuilder` in a preview tab or docked side panel.
//!
//! Self-contained module: removing this file, the `xlsx_preview` field on
//! `Tab` and the menu/command entries is enough to drop the feature. Sheets
//! load on a background thread which calls `ctx.request_repaint()` when done;
//! the main thread harvests results each frame with `try_recv`. A
//! "length + modification time" file stamp gates re-reading on changes.
//! There is no row/column cap: uniform row heights let the table virtualize
//! rows (only visible rows are laid out per frame); cells are clipped at 120
//! characters and truncated on screen with an ellipsis.

use calamine::{Reader, open_workbook_auto};
use eframe::egui::{self, Rect};
use egui_extras::{Column, TableBuilder};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use super::i18n::Lang;

/// Cell-character preview limit (cells are single-line: longer text is
/// clipped here and truncated on screen with an ellipsis).
const MAX_CELL_CHARS: usize = 120;
/// The whole sheet is loaded into memory, so oversized files are rejected up
/// front with the typed `TooLarge` error.
const MAX_FILE_BYTES: u64 = 64 * 1024 * 1024;

/// Action returned by the preview panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XlsxAction {
    None,
    Close,
}

/// One load outcome (sheet data, or a typed error translated at paint time).
type Loaded = Result<SheetData, XlsxError>;

/// Typed errors; translation into UI text happens at paint time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XlsxError {
    Open(String),
    Sheet(String),
    TooLarge,
    SheetIndexOutOfRange,
}

/// Preview data for one worksheet: the calamine range stays shared and cells
/// are fetched per visible row (the table virtualizes rows, so a sheet's size
/// does not affect the per-frame cost).
pub struct SheetData {
    pub sheet_index: usize,
    pub sheet_names: Vec<String>,
    pub range: Arc<calamine::Range<calamine::Data>>,
    pub total_rows: usize,
    pub total_cols: usize,
    /// Longest cell display width per column (drives column widths; computed
    /// once on the worker thread over the whole sheet).
    pub col_chars: Vec<usize>,
}

impl SheetData {
    /// Text of one cell (`""` for empty / out-of-range positions).
    pub fn cell(&self, row: usize, col: usize) -> String {
        self.range
            .get_value((row as u32, col as u32))
            .map(cell_text)
            .unwrap_or_default()
    }
}

/// Cell to text; clipped at 120 characters with a trailing ellipsis.
pub fn cell_text(data: &calamine::Data) -> String {
    match data {
        calamine::Data::Empty => String::new(),
        calamine::Data::Error(err) => format!("#{err}"),
        other => {
            let s = other.to_string();
            if s.chars().count() > MAX_CELL_CHARS {
                format!("{}…", s.chars().take(MAX_CELL_CHARS).collect::<String>())
            } else {
                s
            }
        }
    }
}

/// Loads worksheet `sheet_index` (called on the background thread).
pub fn load_sheet(path: &Path, sheet_index: usize) -> Result<SheetData, XlsxError> {
    if std::fs::metadata(path)
        .map(|m| m.len() > MAX_FILE_BYTES)
        .unwrap_or(true)
    {
        return Err(XlsxError::TooLarge);
    }
    let mut workbook = open_workbook_auto(path).map_err(|err| XlsxError::Open(format!("{err}")))?;
    let sheet_names: Vec<String> = workbook.sheet_names().to_vec();
    let name = sheet_names
        .get(sheet_index)
        .ok_or(XlsxError::SheetIndexOutOfRange)?
        .clone();
    let range = workbook
        .worksheet_range(&name)
        .map_err(|err| XlsxError::Sheet(format!("{err}")))?;

    let (total_rows, total_cols) = range.get_size();
    // One full pass to estimate column widths (display width, CJK counts
    // double). Runs on the worker thread once per sheet load.
    let mut col_chars: Vec<usize> = Vec::new();
    for row in range.rows() {
        if col_chars.len() < row.len() {
            col_chars.resize(row.len(), 0);
        }
        for (c, cell) in row.iter().enumerate() {
            col_chars[c] = col_chars[c].max(text_display_width(&cell_text(cell)));
        }
    }
    col_chars.resize(total_cols, 0);

    Ok(SheetData {
        sheet_index,
        sheet_names,
        range: Arc::new(range),
        total_rows,
        total_cols,
        col_chars,
    })
}

/// Estimated display width of a cell: CJK / full-width characters count as 2
/// columns, everything else as 1 (drives column widths so CJK-heavy columns
/// do not wrap unnecessarily).
fn text_display_width(text: &str) -> usize {
    text.chars()
        .map(crate::core::editor::char_visual_columns)
        .sum()
}

/// Zero-based column index to its Excel name: 0="A", 25="Z", 26="AA", 701="ZZ".
pub fn column_letter(mut col: usize) -> String {
    let mut out = Vec::new();
    loop {
        out.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    out.reverse();
    String::from_utf8(out).unwrap_or_default()
}

/// Geometry of one grid row: `(top, bottom, x_start, x_end)`.
///
/// `cell_rects` holds the nominal cell rects of the row (full column width,
/// nominal row height) and `row_bottom` the row's real bottom — a cell whose
/// wrapped text is taller than the nominal height grows the whole row. The x
/// position of every vertical separator (one per column boundary plus the right
/// edge of the last cell) is pushed into `separators`.
fn grid_row_geometry(
    cell_rects: &[Rect],
    row_bottom: f32,
    separators: &mut Vec<f32>,
) -> Option<(f32, f32, f32, f32)> {
    let first = cell_rects.first()?;
    let last = cell_rects.last()?;
    separators.clear();
    separators.extend(cell_rects.iter().skip(1).map(Rect::left));
    separators.push(last.right());
    Some((
        first.top(),
        row_bottom.max(first.bottom()),
        first.left(),
        last.right(),
    ))
}

/// Paints one row of the Excel-style grid: a horizontal separator on the row's
/// top and bottom edge plus a vertical separator on every column boundary
/// (including the last cell's right edge). Painted per row so the vertical
/// lines follow the row's real (auto-grown) height; 1px lines snap to physical
/// pixels.
fn paint_grid_row(
    painter: &Option<egui::Painter>,
    cell_rects: &[Rect],
    separators: &mut Vec<f32>,
    row_bottom: f32,
    stroke: egui::Stroke,
) {
    let Some(painter) = painter.as_ref() else {
        return;
    };
    let Some((top, bottom, x_start, x_end)) = grid_row_geometry(cell_rects, row_bottom, separators)
    else {
        return;
    };
    let snap = |v: f32| {
        let pp = painter.ctx().pixels_per_point().max(0.5);
        ((v * pp).round() + 0.5) / pp // centre a 1px line on a physical pixel
    };
    let (top, bottom) = (snap(top), snap(bottom));
    let (x_start, x_end) = (snap(x_start), snap(x_end));
    painter.hline(x_start..=x_end, top, stroke);
    painter.hline(x_start..=x_end, bottom, stroke);
    for x in separators.iter() {
        painter.vline(snap(*x), top..=bottom, stroke);
    }
}

/// Draws `text` centered horizontally and vertically inside the current cell
/// rect (used for the column-letter header and the row-number gutter so both
/// match the cell content's font and stay centered in grown rows).
fn centered_label(ui: &mut egui::Ui, text: &str) {
    ui.with_layout(
        egui::Layout::centered_and_justified(egui::Direction::TopDown),
        |ui| {
            ui.label(text);
        },
    );
}

/// Grid lines for one header cell: a bottom edge (separating header from
/// body) and a right edge (delimiting the column, so the empty gutter header
/// reads as its own column). Cells sit flush, so the per-cell lines join.
fn header_grid_lines(ui: &egui::Ui, rect: Rect) {
    let stroke = ui.visuals().widgets.noninteractive.bg_stroke;
    let painter = ui.painter();
    let pp = ui.ctx().pixels_per_point().max(0.5);
    let snap = |v: f32| ((v * pp).round() + 0.5) / pp;
    painter.hline(rect.left()..=rect.right(), snap(rect.bottom()), stroke);
    painter.vline(snap(rect.right()), rect.top()..=rect.bottom(), stroke);
}

pub struct XlsxPreview {
    /// Dock position; shares the `Placement` set with the Markdown preview.
    pub placement: super::mdpreview::Placement,
    /// File stamp (length + modification time); unchanged files keep the last load.
    stamp: u128,
    sheet_index: usize,
    /// Sheet names cached from the last successful load, so the bottom tab bar
    /// stays usable while an error is shown (switching sheets is the retry).
    sheet_names: Vec<String>,
    data: Option<Arc<SheetData>>,
    /// In-flight load job (a live receiver means busy).
    rx: Option<Receiver<Loaded>>,
    error: Option<XlsxError>,
    /// Selected cell range corners (row, col), from click / drag; Ctrl+C
    /// copies the range as tab-separated text.
    sel_anchor: Option<(usize, usize)>,
    sel_head: Option<(usize, usize)>,
    /// This panel's rect for the current frame (App pointer-event routing).
    pub rect: Rect,
}

impl Default for XlsxPreview {
    fn default() -> Self {
        Self {
            placement: super::mdpreview::Placement::Tab,
            stamp: u128::MAX,
            sheet_index: 0,
            sheet_names: Vec::new(),
            data: None,
            rx: None,
            error: None,
            sel_anchor: None,
            sel_head: None,
            rect: Rect::NOTHING,
        }
    }
}

impl XlsxPreview {
    pub fn docked(&self) -> bool {
        self.placement != super::mdpreview::Placement::Tab
    }

    pub fn set_placement(&mut self, placement: super::mdpreview::Placement) {
        self.placement = placement;
    }

    /// Resets state when the file changed; spawns a load whenever no data and
    /// no error is shown and no job is in flight.
    pub fn refresh(&mut self, ctx: &egui::Context, path: &Path, stamp: u128) {
        if self.rx.is_some() {
            return; // one load thread at a time
        }
        if self.stamp != stamp {
            self.stamp = stamp;
            self.sheet_index = 0;
            self.sheet_names = Vec::new();
            self.data = None;
            self.error = None;
            self.sel_anchor = None;
            self.sel_head = None;
        }
        if self.data.is_none() && self.error.is_none() {
            self.spawn(ctx, path);
        }
    }

    /// Harvests the background thread's result (called each frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(loaded) => {
                self.rx = None;
                match loaded {
                    Ok(data) => {
                        self.sheet_index = data.sheet_index;
                        self.sheet_names = data.sheet_names.clone();
                        self.data = Some(Arc::new(data));
                        self.error = None;
                    }
                    Err(err) => {
                        self.error = Some(err);
                        ctx.request_repaint();
                    }
                }
            }
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                // Extreme case (load thread panicked): reap the receiver and report.
                self.rx = None;
                self.error = Some(XlsxError::Sheet("read thread terminated".into()));
                ctx.request_repaint();
            }
        }
    }

    fn spawn(&mut self, ctx: &egui::Context, path: &Path) {
        let (tx, rx) = std::sync::mpsc::channel();
        let path = path.to_path_buf();
        let sheet_index = self.sheet_index;
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("xlsx-preview".into())
            .spawn(move || {
                let result = load_sheet(&path, sheet_index);
                let _ = tx.send(result);
                // Wake the UI on completion; results are harvested next frame
                // (no timed polling).
                repaint.request_repaint();
            })
            .is_ok();
        if spawned {
            self.rx = Some(rx);
            // One repaint so the reading hint shows up immediately.
            ctx.request_repaint();
        } else {
            self.error = Some(XlsxError::Sheet("failed to spawn read thread".into()));
        }
    }

    /// Clears the shown error so the next `refresh` re-reads the same sheet.
    pub fn retry(&mut self, ctx: &egui::Context) {
        if self.error.take().is_some() {
            ctx.request_repaint();
        }
    }

    /// Translates the typed error into UI text (translation happens at paint time).
    fn error_text(lang: Lang, err: &XlsxError) -> String {
        match err {
            XlsxError::TooLarge => crate::app::i18n::translate(
                lang,
                "xlsx.too_large",
                "檔案超過 64 MiB，表格預覽不支援這麼大的檔案",
            )
            .to_string(),
            XlsxError::SheetIndexOutOfRange => {
                crate::app::i18n::translate(lang, "xlsx.sheet_range", "工作表索引超出範圍")
                    .to_string()
            }
            XlsxError::Open(message) => format!(
                "{}{message}",
                crate::app::i18n::translate(lang, "xlsx.open_fail", "無法開啟此表格：")
            ),
            XlsxError::Sheet(message) => format!(
                "{}{message}",
                crate::app::i18n::translate(lang, "xlsx.sheet_fail", "無法讀取工作表：")
            ),
        }
    }

    /// Error / in-flight hint drawn as a wrapping label inside a floating
    /// both-directions scroll area, so long texts survive narrow side panels.
    /// Returns true when the retry button was clicked.
    fn message_panel(
        ui: &mut egui::Ui,
        lang: Lang,
        text: String,
        error: bool,
        with_retry: bool,
    ) -> bool {
        let color = if error {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().weak_text_color.unwrap_or(egui::Color32::GRAY)
        };
        let mut retry = false;
        egui::ScrollArea::both()
            .id_salt(if error {
                "xlsx-preview-error"
            } else {
                "xlsx-preview-hint"
            })
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.with_layout(egui::Layout::top_down(egui::Align::Center), |ui| {
                    ui.add_space(24.0);
                    ui.label(egui::RichText::new(text).monospace().color(color));
                    if with_retry {
                        let label = crate::app::i18n::translate(lang, "preview.retry", "重試");
                        if ui.button(label).clicked() {
                            retry = true;
                        }
                    }
                });
            });
        retry
    }

    /// Preview panel; returns a close request (Esc and the toolbar button).
    pub fn ui(&mut self, ui: &mut egui::Ui, lang: Lang) -> XlsxAction {
        self.rect = ui.max_rect();
        // Esc first clears a cell selection; only when nothing is selected
        // does it close the (tabbed) preview.
        if ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            if self.sel_anchor.take().is_some() | self.sel_head.take().is_some() {
                ui.ctx().request_repaint();
            } else if !self.docked() {
                return XlsxAction::Close;
            }
        }
        let busy = self.rx.is_some();
        let mut close = false;
        // Sheet tab bar docked at the top in the flat-tab style shared with the
        // editor tab bar / File View panel (a selected tab merges into the pane
        // below it). Disabled while a load is in flight. Drawn even when an
        // error is shown: switching sheets is the retry path. The close button
        // sits at the right end of the same row (the close action must stay
        // available while busy, so it lives outside the disabled scope).
        let mut switch_to = None;
        egui::Panel::top("xlsx-preview-tabs")
            .frame(egui::Frame::new().inner_margin(egui::Margin {
                left: 8,
                right: 8,
                top: 2,
                // No bottom margin: the selected tab must touch the table
                // below (the flat tab merges into the pane).
                bottom: 0,
            }))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add_enabled_ui(!busy, |ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let content_bg = ui.visuals().panel_fill;
                        for (idx, name) in self.sheet_names.iter().enumerate() {
                            let selected = idx == self.sheet_index;
                            if super::form::flat_tab(
                                ui,
                                ("xlsx-sheet-tab", idx),
                                name,
                                selected,
                                content_bg,
                                None,
                            )
                            .body
                            .clicked()
                            {
                                switch_to = Some(idx);
                            }
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let close_label = crate::app::i18n::translate(lang, "btn.close", "關閉");
                        if ui.small_button(close_label).clicked() {
                            close = true;
                        }
                    });
                });
            });
        if close {
            return XlsxAction::Close;
        }
        // Body fills whatever remains below the tab bar
        // (error / reading / loaded alike, so the layout never jumps).
        let body_rect = ui.available_rect_before_wrap();
        let mut body = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("xlsx-preview-body")
                .max_rect(body_rect),
        );
        body.shrink_clip_rect(body_rect);
        if let Some(err) = &self.error {
            let text = Self::error_text(lang, err);
            if Self::message_panel(&mut body, lang, text, true, true) {
                self.retry(ui.ctx());
            }
        } else if let Some(data) = self.data.clone() {
            self.sheet_table(&mut body, &data);
        } else {
            // In flight (or just requested): show the reading hint.
            let hint = crate::app::i18n::translate(lang, "xlsx.reading", "讀取中…");
            Self::message_panel(&mut body, lang, hint.into(), false, false);
        }
        if let Some(idx) = switch_to
            && idx != self.sheet_index
        {
            // Switching sheets clears the error and re-reads (the retry path).
            self.sheet_index = idx;
            self.data = None;
            self.error = None;
            self.sel_anchor = None;
            self.sel_head = None;
            ui.ctx().request_repaint();
        }
        XlsxAction::None
    }

    /// Virtualized sheet table: uniform row heights (cells are single-line,
    /// truncated with an ellipsis) let the table render only the visible rows,
    /// so sheet size does not affect the per-frame cost.
    fn sheet_table(&mut self, ui: &mut egui::Ui, data: &SheetData) {
        let grid = ui.visuals().widgets.noninteractive.bg_stroke;
        let row_height = 24.0_f32;
        // Ctrl+C copies the selected range as tab-separated text (rows joined
        // by CRLF), spreadsheet-style. The platform copy shortcut surfaces as
        // `Event::Copy` (raw `Key::C` events are often processed by IMEs and
        // never delivered), so match both.
        let copy_requested = ui.ctx().input(|i| {
            i.events.iter().any(|e| {
                matches!(e, egui::Event::Copy)
                    || matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::C,
                            pressed: true,
                            modifiers,
                            ..
                        } if modifiers.command && !modifiers.shift && !modifiers.alt
                    )
            })
        });
        if copy_requested && let (Some(anchor), Some(head)) = (self.sel_anchor, self.sel_head) {
            let r0 = anchor.0.min(head.0);
            let r1 = anchor.0.max(head.0);
            let c0 = anchor.1.min(head.1);
            let c1 = anchor.1.max(head.1);
            let text = (r0..=r1)
                .map(|r| {
                    (c0..=c1)
                        .map(|c| data.cell(r, c))
                        .collect::<Vec<_>>()
                        .join("\t")
                })
                .collect::<Vec<_>>()
                .join("\r\n");
            ui.ctx().copy_text(text);
        }
        // Fixed gutter width that fits the widest row number, so the gutter
        // header and body cells align exactly (an `auto` column measures the
        // empty header differently and drifts).
        let gutter_w =
            ((data.total_rows.to_string().chars().count() as f32) * 9.0 + 20.0).clamp(32.0, 80.0);
        // Column widths from the estimated display width (CJK counts double),
        // so CJK-heavy columns are not clipped.
        let widths: Vec<f32> = (0..data.total_cols)
            .map(|c| {
                ((*data.col_chars.get(c).unwrap_or(&8) as f32) * 9.0 + 18.0).clamp(36.0, 1200.0)
            })
            .collect();
        let content_w = gutter_w + widths.iter().sum::<f32>();
        // Horizontal scrolling here; vertical scrolling is the table's own
        // (required for row virtualization). The inner ui is stretched to the
        // visible width when the sheet is narrower, so the table's vertical
        // scrollbar sits at the panel's right edge (like the editor), not at
        // the last column's edge.
        egui::ScrollArea::horizontal()
            .id_salt("xlsx-preview-table")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_min_width(ui.clip_rect().width().max(content_w));
                // Neighbouring cells must sit flush against each other,
                // otherwise the separator lines can never join.
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let mut table = TableBuilder::new(ui)
                    .striped(true)
                    .vscroll(true)
                    // Without this the table shrinks to its content width and
                    // the vertical scrollbar hugs the last column instead of
                    // the panel's right edge.
                    .auto_shrink([false, false])
                    .min_scrolled_height(0.0);
                table = table.column(Column::initial(gutter_w).resizable(true));
                for w in &widths {
                    table = table.column(Column::initial(*w).resizable(true));
                }
                // Grid lines are painted per ROW, so the vertical separators
                // span the whole (uniform-height) row.
                let mut cell_rects: Vec<Rect> = Vec::with_capacity(data.total_cols + 2);
                let mut separators: Vec<f32> = Vec::with_capacity(data.total_cols + 2);
                let mut painter: Option<egui::Painter> = None;
                let mut row_bottom = 0.0_f32;
                table
                    .header(row_height, |mut header| {
                        header.col(|ui| {
                            let rect = ui.max_rect();
                            centered_label(ui, "");
                            header_grid_lines(ui, rect);
                        });
                        for c in 0..data.total_cols {
                            header.col(|ui| {
                                let rect = ui.max_rect();
                                centered_label(ui, &column_letter(c));
                                header_grid_lines(ui, rect);
                            });
                        }
                    })
                    .body(|table| {
                        // Row virtualization: the closure only runs for rows
                        // currently visible in the table's own viewport.
                        let selected = match (self.sel_anchor, self.sel_head) {
                            (Some(a), Some(h)) => {
                                Some((a.0.min(h.0), a.0.max(h.0), a.1.min(h.1), a.1.max(h.1)))
                            }
                            _ => None,
                        };
                        let in_selection = |r: usize, c: usize| {
                            selected.is_some_and(|(r0, r1, c0, c1)| {
                                r >= r0 && r <= r1 && c >= c0 && c <= c1
                            })
                        };
                        table.rows(row_height, data.total_rows, |mut table_row| {
                            let row_idx = table_row.index();
                            cell_rects.clear();
                            row_bottom = 0.0;
                            let (used, _) = table_row.col(|ui| {
                                cell_rects.push(ui.max_rect());
                                painter = Some(ui.painter().clone());
                                if in_selection(row_idx, usize::MAX) {
                                    // Whole row inside a selected range.
                                    ui.painter().rect_filled(
                                        ui.max_rect(),
                                        0.0,
                                        ui.style().visuals.selection.bg_fill,
                                    );
                                }
                                // Same font and color as cell content,
                                // centered across the full row height.
                                centered_label(ui, &format!("{}", row_idx + 1));
                            });
                            row_bottom = row_bottom.max(used.bottom());
                            for c in 0..data.total_cols {
                                let text = data.cell(row_idx, c);
                                let (used, _) = table_row.col(|ui| {
                                    cell_rects.push(ui.max_rect());
                                    if in_selection(row_idx, c) {
                                        ui.painter().rect_filled(
                                            ui.max_rect(),
                                            0.0,
                                            ui.style().visuals.selection.bg_fill,
                                        );
                                    }
                                    if !text.is_empty() {
                                        // Padding only — no per-cell box:
                                        // the grid lines mark the cells.
                                        egui::Frame::new()
                                            .inner_margin(egui::Margin::symmetric(4, 3))
                                            .show(ui, |ui| {
                                                ui.add(egui::Label::new(text).truncate());
                                            });
                                    }
                                    // Cell selection: click sets a single
                                    // cell; dragging extends it — during a
                                    // drag only the origin cell receives
                                    // drag events, so the head cell is
                                    // hit-tested from the pointer position
                                    // below (a range is copied by Ctrl+C).
                                    let resp = ui.interact(
                                        ui.max_rect(),
                                        egui::Id::unique(("xlsx-cell", row_idx, c)),
                                        egui::Sense::click_and_drag(),
                                    );
                                    if resp.clicked() || resp.drag_started() {
                                        self.sel_anchor = Some((row_idx, c));
                                        self.sel_head = Some((row_idx, c));
                                    }
                                });
                                row_bottom = row_bottom.max(used.bottom());
                            }
                            // Extend the selection while a drag that started
                            // on a cell is in progress: hit-test the pointer
                            // against this row's cells (cell_rects[0] is the
                            // gutter, cells start at index 1).
                            if self.sel_anchor.is_some()
                                && let Some(row_painter) = &painter
                            {
                                let pointer = row_painter.ctx().input(|i| i.pointer.clone());
                                if pointer.any_down()
                                    && let Some(pos) = pointer.interact_pos()
                                    && cell_rects
                                        .first()
                                        .is_some_and(|r| r.top() <= pos.y && pos.y <= r.bottom())
                                {
                                    for (i, rect) in cell_rects.iter().enumerate().skip(1) {
                                        if rect.left() <= pos.x && pos.x <= rect.right() {
                                            self.sel_head = Some((row_idx, i - 1));
                                            break;
                                        }
                                    }
                                }
                            }
                            paint_grid_row(
                                &painter,
                                &cell_rects,
                                &mut separators,
                                row_bottom,
                                grid,
                            );
                        });
                    });
            });
    }

    /// Loaded sheet data (test-only).
    #[cfg(test)]
    pub(crate) fn sheet(&self) -> Option<&SheetData> {
        self.data.as_deref()
    }

    /// The current typed error, untranslated (test-only).
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&XlsxError> {
        self.error.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn column_letters_match_excel_names() {
        assert_eq!(column_letter(0), "A");
        assert_eq!(column_letter(25), "Z");
        assert_eq!(column_letter(26), "AA");
        assert_eq!(column_letter(701), "ZZ");
        assert_eq!(column_letter(702), "AAA");
    }

    #[test]
    fn long_cells_are_truncated_with_an_ellipsis() {
        let short = calamine::Data::String("短".into());
        assert_eq!(cell_text(&short), "短");
        let long: String = "字".repeat(MAX_CELL_CHARS + 10);
        let text = cell_text(&calamine::Data::String(long));
        assert_eq!(text.chars().count(), MAX_CELL_CHARS + 1);
        assert!(text.ends_with('…'));
        assert_eq!(cell_text(&calamine::Data::Empty), "");
        let err = cell_text(&calamine::Data::Error(calamine::CellErrorType::Div0));
        assert_eq!(err, "##DIV/0!");
    }

    /// Column widths use estimated display width: CJK / full-width characters
    /// count as 2, ASCII as 1.
    #[test]
    fn display_width_counts_cjk_double() {
        assert_eq!(text_display_width("abc"), 3);
        assert_eq!(text_display_width("中文"), 4);
        assert_eq!(text_display_width("a中b"), 4);
        assert_eq!(text_display_width(""), 0);
    }

    fn cell(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect::from_min_size(egui::pos2(x, y), egui::vec2(w, h))
    }

    /// The grid must separate every column boundary and follow a grown row
    /// (a wrapped cell is taller than the nominal row height).
    #[test]
    fn grid_row_separates_every_column_and_follows_a_grown_row() {
        let cells = [
            cell(0.0, 10.0, 40.0, 20.0),
            cell(40.0, 10.0, 60.0, 20.0),
            cell(100.0, 10.0, 30.0, 20.0),
        ];
        let mut separators = Vec::new();
        let (top, bottom, x_start, x_end) =
            grid_row_geometry(&cells, 80.0, &mut separators).expect("geometry");

        assert_eq!((top, x_start, x_end), (10.0, 0.0, 130.0));
        assert_eq!(bottom, 80.0, "a grown row reaches the tallest cell");
        // One separator per column boundary plus the last cell's right edge.
        assert_eq!(separators, vec![40.0, 100.0, 130.0]);

        // Without content growth the row stops at its nominal height.
        let (_, bottom, _, _) = grid_row_geometry(&cells, 0.0, &mut separators).expect("geometry");
        assert_eq!(bottom, 30.0);

        // A new row replaces the previous separators instead of appending.
        let single = [cell(5.0, 0.0, 25.0, 12.0)];
        let (_, _, x_start, x_end) =
            grid_row_geometry(&single, 0.0, &mut separators).expect("geometry");
        assert_eq!((x_start, x_end), (5.0, 30.0));
        assert_eq!(separators, vec![30.0]);
    }

    #[test]
    fn grid_row_without_cells_has_no_geometry() {
        let mut separators = Vec::new();
        assert_eq!(grid_row_geometry(&[], 10.0, &mut separators), None);
        assert!(separators.is_empty());
    }

    /// Loads the real fixture from `tests/fixtures/preview/`: two sheets,
    /// correct content on the second sheet, and the typed errors for an
    /// out-of-range sheet index and an oversized file.
    #[test]
    fn loads_fixture_sheets_and_reports_typed_errors() {
        let bytes = include_bytes!("../../tests/fixtures/preview/sample-xlsx-preview.xlsx");
        let dir = std::env::temp_dir().join(format!("madedit-xlsx-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("sample.xlsx");
        std::fs::write(&path, bytes).unwrap();

        let first = load_sheet(&path, 0).expect("first sheet loads");
        assert_eq!(first.sheet_names, vec!["資料", "Sheet2"]);
        assert_eq!(first.sheet_index, 0);
        assert_eq!(first.total_rows, 3);
        assert_eq!(first.total_cols, 4);
        assert_eq!(first.cell(0, 0), "名稱");
        assert_eq!(first.cell(1, 2), "30");

        let second = load_sheet(&path, 1).expect("second sheet loads");
        assert_eq!(second.sheet_index, 1);
        assert_eq!(second.cell(0, 0), "阿貓");
        assert_eq!(second.cell(0, 1), "汪汪");

        assert!(
            matches!(load_sheet(&path, 2), Err(XlsxError::SheetIndexOutOfRange)),
            "out-of-range sheet index is a typed error"
        );

        // Files above 64 MiB are rejected before opening.
        let big = dir.join("big.xlsx");
        std::fs::write(&big, vec![0u8; 64 * 1024 * 1024 + 1]).unwrap();
        assert!(
            matches!(load_sheet(&big, 0), Err(XlsxError::TooLarge)),
            "oversized files are rejected before opening"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
