//! Spreadsheet preview: reads the current `.xlsx` / `.xlsm` / `.xls` document's
//! worksheets with calamine and draws an Excel-style grid with
//! `egui_extras::TableBuilder` in a preview tab or docked side panel.
//!
//! Self-contained module: removing this file, the `xlsx_preview` field on
//! `Tab` and the menu/command entries is enough to drop the feature. Sheets
//! load on a background thread which calls `ctx.request_repaint()` when done;
//! the main thread harvests results each frame with `try_recv`. A
//! "length + modification time" file stamp gates re-reading on changes.
//! Preview limits: first 500 rows x 60 columns, cells clipped at 120
//! characters, with a grey note below the table when the sheet is larger.

use calamine::{Reader, open_workbook_auto};
use eframe::egui::{self, Rect};
use egui_extras::{Column, TableBuilder};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use super::i18n::Lang;

/// Row / column / cell-character preview limits.
const MAX_ROWS: usize = 500;
const MAX_COLS: usize = 60;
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

/// Preview data for one worksheet (already clipped to MAX_ROWS x MAX_COLS).
pub struct SheetData {
    pub sheet_index: usize,
    pub sheet_names: Vec<String>,
    pub rows: Vec<Vec<String>>,
    pub max_cols: usize,
    /// Longest cell display width per column (drives column widths).
    pub col_chars: Vec<usize>,
    pub total_rows: usize,
    pub total_cols: usize,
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
    let mut rows: Vec<Vec<String>> = Vec::with_capacity(total_rows.min(MAX_ROWS));
    let mut max_cols = 0usize;
    let mut col_chars: Vec<usize> = Vec::new();
    for (row_idx, row) in range.rows().enumerate() {
        if row_idx >= MAX_ROWS {
            break;
        }
        let cols = row.len().min(MAX_COLS);
        max_cols = max_cols.max(cols);
        let cells = (0..cols).map(|c| cell_text(&row[c])).collect::<Vec<_>>();
        if col_chars.len() < cols {
            col_chars.resize(cols, 0);
        }
        for (c, cell) in cells.iter().enumerate() {
            col_chars[c] = col_chars[c].max(text_display_width(cell));
        }
        rows.push(cells);
    }
    for row in &rows {
        max_cols = max_cols.max(row.len());
    }
    col_chars.resize(max_cols, 0);

    Ok(SheetData {
        sheet_index,
        sheet_names,
        rows,
        max_cols,
        col_chars,
        total_rows,
        total_cols,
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
        if !self.docked() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            return XlsxAction::Close;
        }
        let busy = self.rx.is_some();
        let mut close = false;
        let title = crate::app::i18n::translate(lang, "md.preview_title", "預覽");
        egui::Panel::top("xlsx-preview-toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).strong());
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_label = crate::app::i18n::translate(lang, "btn.close", "關閉");
                    if ui.button(close_label).clicked() {
                        close = true;
                    }
                });
            });
        });
        if close {
            return XlsxAction::Close;
        }
        // The body region is reserved for the whole frame (error / reading /
        // loaded alike) so the sheet tab bar below stays pinned to the panel
        // bottom with no layout jump when a load finishes. Without this, a
        // `new_child` body would not advance the parent cursor and the tab bar
        // would render at the panel top for the non-table states.
        let body_rect = ui.available_rect_before_wrap();
        ui.allocate_exact_size(body_rect.size(), egui::Sense::hover());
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
        } else if let Some(data) = &self.data {
            self.sheet_table(&mut body, data);
            body.add_space(4.0);
            if data.total_rows > data.rows.len() || data.total_cols > data.max_cols {
                let text = crate::app::i18n::fill_pair(
                    crate::app::i18n::translate(
                        lang,
                        "xlsx.truncated",
                        "預覽僅顯示前 {n} 行 × {q} 欄（共 {r} 行 × {s} 欄）",
                    ),
                    data.rows.len(),
                    &data.max_cols.to_string(),
                    data.total_rows,
                    &data.total_cols.to_string(),
                );
                body.label(egui::RichText::new(text).small().color(egui::Color32::GRAY));
            }
        } else {
            // In flight (or just requested): show the reading hint.
            let hint = crate::app::i18n::translate(lang, "xlsx.reading", "讀取中…");
            Self::message_panel(&mut body, lang, hint.into(), false, false);
        }
        // Bottom sheet tab bar; disabled while a load is in flight. Drawn even
        // when an error is shown: switching sheets is the retry path.
        let mut switch_to = None;
        ui.horizontal_wrapped(|ui| {
            for (idx, name) in self.sheet_names.iter().enumerate() {
                let selected = idx == self.sheet_index;
                if ui
                    .add_enabled(!busy, egui::Button::selectable(selected, name))
                    .clicked()
                {
                    switch_to = Some(idx);
                }
            }
        });
        if let Some(idx) = switch_to
            && idx != self.sheet_index
        {
            // Switching sheets clears the error and re-reads (the retry path).
            self.sheet_index = idx;
            self.data = None;
            self.error = None;
            ui.ctx().request_repaint();
        }
        XlsxAction::None
    }

    /// Known limitation: the whole previewed sheet (up to 500 rows) is laid out
    /// every frame, cloning nothing but traversing all cells as borrowed
    /// `&str`s. Row virtualization is not possible right now because wrapped
    /// cells make row heights uneven (rows cannot be measured off-screen).
    fn sheet_table(&self, ui: &mut egui::Ui, data: &SheetData) {
        let grid = ui.visuals().widgets.noninteractive.bg_stroke;
        egui::ScrollArea::both()
            .id_salt("xlsx-preview-table")
            .auto_shrink([false, false])
            .show(ui, |ui| {
                // Neighbouring cells must sit flush against each other,
                // otherwise the separator lines can never join.
                ui.spacing_mut().item_spacing = egui::Vec2::ZERO;
                let row_height = 24.0_f32;
                let mut table = TableBuilder::new(ui)
                    .striped(true)
                    .vscroll(false)
                    .min_scrolled_height(0.0);
                table = table.column(Column::auto().resizable(false));
                for c in 0..data.max_cols {
                    let chars = *data.col_chars.get(c).unwrap_or(&8) as f32;
                    // Column width from the estimated display width (CJK
                    // counts double), so CJK-heavy columns do not wrap.
                    let w = (chars * 9.0 + 18.0).clamp(36.0, 1200.0);
                    table = table.column(Column::initial(w).resizable(true));
                }
                // Grid lines are painted per ROW, not per cell: only then do
                // the vertical separators span a row that grew taller than its
                // nominal height (wrapped text).
                let mut cell_rects: Vec<Rect> = Vec::with_capacity(data.max_cols + 2);
                let mut separators: Vec<f32> = Vec::with_capacity(data.max_cols + 2);
                let mut painter: Option<egui::Painter> = None;
                let mut row_bottom = 0.0_f32;
                table
                    .header(row_height, |mut header| {
                        header.col(|ui| {
                            ui.strong("");
                        });
                        for c in 0..data.max_cols {
                            header.col(|ui| {
                                ui.strong(column_letter(c));
                            });
                        }
                    })
                    .body(|mut body| {
                        for (row_idx, row) in data.rows.iter().enumerate() {
                            cell_rects.clear();
                            row_bottom = 0.0;
                            body.row(row_height, |mut table_row| {
                                let (used, _) = table_row.col(|ui| {
                                    cell_rects.push(ui.max_rect());
                                    painter = Some(ui.painter().clone());
                                    ui.label(
                                        egui::RichText::new(format!("{}", row_idx + 1))
                                            .small()
                                            .weak(),
                                    );
                                });
                                row_bottom = row_bottom.max(used.bottom());
                                for c in 0..data.max_cols {
                                    let text: &str =
                                        row.get(c).map(String::as_str).unwrap_or_default();
                                    let (used, _) = table_row.col(|ui| {
                                        cell_rects.push(ui.max_rect());
                                        if !text.is_empty() {
                                            // Padding only — no per-cell box:
                                            // the grid lines mark the cells.
                                            egui::Frame::new()
                                                .inner_margin(egui::Margin::symmetric(4, 3))
                                                .show(ui, |ui| {
                                                    ui.label(text);
                                                });
                                        }
                                    });
                                    row_bottom = row_bottom.max(used.bottom());
                                }
                                paint_grid_row(
                                    &painter,
                                    &cell_rects,
                                    &mut separators,
                                    row_bottom,
                                    grid,
                                );
                            });
                        }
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
        assert_eq!(first.rows.len(), 3);
        assert_eq!(first.max_cols, 4);
        assert_eq!(first.rows[0][0], "名稱");
        assert_eq!(first.rows[1][2], "30");

        let second = load_sheet(&path, 1).expect("second sheet loads");
        assert_eq!(second.sheet_index, 1);
        assert_eq!(second.rows[0][0], "阿貓");
        assert_eq!(second.rows[0][1], "汪汪");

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
