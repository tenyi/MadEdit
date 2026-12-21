//! PDF preview: rasterizes the current `.pdf` document page by page with
//! pdfium and shows it in a preview tab or a docked side panel.
//!
//! Self-contained module: removing this file, `pdfium.rs`, the `pdf_preview`
//! field on `Tab` and the menu/command entries is enough to drop the feature.
//! Rendering runs on a background thread which calls `ctx.request_repaint()`
//! when done; the main thread harvests results each frame with `try_recv`.
//! A "length + modification time" file stamp gates re-rendering on changes.

use eframe::egui::{self, Rect, TextureHandle};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError};

use super::i18n::Lang;
use super::pdfium::{self, PdfError, RENDER_WIDTH_PX, RenderedPage};

/// Zoom changes are debounced: the texture is rescaled by the GPU immediately
/// and the sharp re-render at the target width starts once the wheel settles.
const ZOOM_DEBOUNCE: std::time::Duration = std::time::Duration::from_millis(250);
/// Smallest/largest render widths (device px). The upper clamp also guards the
/// texture against exceeding the adapter's `max_texture_side`.
const MIN_RENDER_WIDTH: f32 = 240.0;
/// Wheel zoom step per notch.
const ZOOM_STEP: f32 = 1.25;

/// Action returned by the preview panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PdfAction {
    None,
    Close,
}

/// One render outcome (a page image, or a typed error translated at paint time).
type Rendered = Result<RenderedPage, PdfError>;

/// Device-pixel width for a zoom level, clamped into the safe range. The
/// 0.9 factor keeps some headroom below the adapter's texture limit.
pub(crate) fn target_width(zoom: f32, max_texture_side: u32) -> u32 {
    // The 0.9 factor keeps headroom below the adapter's texture limit; the
    // upper bound never drops below the floor so `clamp` stays valid even for
    // an absurdly small adapter limit.
    let hi = (max_texture_side.max(1) as f32 * 0.9).max(MIN_RENDER_WIDTH);
    (RENDER_WIDTH_PX as f32 * zoom)
        .clamp(MIN_RENDER_WIDTH, hi)
        .round() as u32
}

/// Zoom percentage shown in the toolbar (100 % = the base render width).
pub(crate) fn zoom_percent(zoom: f32) -> i32 {
    (zoom * 100.0).round().max(1.0) as i32
}

pub struct PdfPreview {
    /// Dock position; shares the `Placement` set with the Markdown preview.
    pub placement: super::mdpreview::Placement,
    /// File stamp (length + modification time); unchanged files keep the last render.
    stamp: u128,
    /// Requested page (zero-based).
    page: usize,
    page_count: usize,
    /// Uploaded GPU texture of the rendered page (set once per harvest).
    tex: Option<TextureHandle>,
    /// Which page the cached image belongs to (None = nothing rendered yet).
    image_page: Option<usize>,
    /// In-flight render job (a live receiver means busy).
    rx: Option<Receiver<Rendered>>,
    error: Option<PdfError>,
    /// Zoom factor relative to the base render width (1.0 = `RENDER_WIDTH_PX`).
    zoom: f32,
    /// Device width the cached texture was rendered at (0 = nothing cached).
    rendered_width: u32,
    /// When the zoom last changed; the debounced re-render waits for this to settle.
    zoom_changed: Option<std::time::Instant>,
    /// Adapter texture limit, remembered from the last `refresh`.
    max_texture_side: u32,
    /// This panel's rect for the current frame (App pointer-event routing).
    pub rect: Rect,
}

impl Default for PdfPreview {
    fn default() -> Self {
        Self {
            placement: super::mdpreview::Placement::Tab,
            stamp: u128::MAX,
            page: 0,
            page_count: 0,
            tex: None,
            image_page: None,
            rx: None,
            error: None,
            zoom: 1.0,
            rendered_width: 0,
            zoom_changed: None,
            max_texture_side: 8192,
            rect: Rect::NOTHING,
        }
    }
}

/// Pager button enablement rule: both directions are disabled while a render is
/// in flight; prev needs a page to go back to and next needs one beyond the
/// current (an unknown count counts as a single page).
pub fn pager_enabled(page: usize, count: usize, busy: bool) -> (bool, bool) {
    (!busy && page > 0, !busy && page + 1 < count.max(1))
}

impl PdfPreview {
    pub fn docked(&self) -> bool {
        self.placement != super::mdpreview::Placement::Tab
    }

    pub fn set_placement(&mut self, placement: super::mdpreview::Placement) {
        self.placement = placement;
    }

    /// Resets state when the file changed; spawns a render whenever the current
    /// page has no image yet, no error is shown and no job is in flight.
    pub fn refresh(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        stamp: u128,
        candidate_dirs: &[PathBuf],
        max_texture_side: u32,
    ) {
        self.max_texture_side = max_texture_side;
        if self.rx.is_some() {
            return; // one render thread at a time
        }
        if self.stamp != stamp {
            self.stamp = stamp;
            self.page = 0;
            self.page_count = 0;
            self.tex = None;
            self.image_page = None;
            self.error = None;
        }
        let width_stale = self.rendered_width != target_width(self.zoom, max_texture_side);
        if self.image_page != Some(self.page) && self.error.is_none() {
            // Page navigation (or first show): render right away.
            self.zoom_changed = None;
            self.spawn(ctx, path, candidate_dirs, max_texture_side);
        } else if width_stale && self.error.is_none() {
            // Zoomed but the sharp image is not there yet: wait for the wheel
            // to settle (debounce), then re-render at the target width. The
            // GPU keeps showing the rescaled texture meanwhile.
            let settled = self
                .zoom_changed
                .is_none_or(|t| t.elapsed() >= ZOOM_DEBOUNCE);
            if settled {
                self.zoom_changed = None;
                self.spawn(ctx, path, candidate_dirs, max_texture_side);
            } else {
                ctx.request_repaint();
            }
        }
    }

    /// Applies one wheel notch / toolbar step of zoom. Pure state change: the
    /// display rescale and the debounced re-render follow in the next frames.
    pub(crate) fn zoom_step(&mut self, grow: bool) {
        let z = if grow {
            self.zoom * ZOOM_STEP
        } else {
            self.zoom / ZOOM_STEP
        };
        self.set_zoom(z);
    }

    /// Sets the zoom, clamped so the render width stays inside the safe range.
    pub(crate) fn set_zoom(&mut self, zoom: f32) {
        let min_zoom = MIN_RENDER_WIDTH / RENDER_WIDTH_PX as f32;
        let max_zoom =
            ((self.max_texture_side.max(1) as f32 * 0.9) / RENDER_WIDTH_PX as f32).max(min_zoom);
        let clamped = zoom.clamp(min_zoom, max_zoom);
        if (clamped - self.zoom).abs() > f32::EPSILON {
            self.zoom = clamped;
            self.zoom_changed = Some(std::time::Instant::now());
        }
    }

    /// Harvests the background thread's result (called each frame).
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(rx) = &self.rx else { return };
        match rx.try_recv() {
            Ok(rendered) => {
                self.rx = None;
                match rendered {
                    Ok(page) => {
                        self.page_count = page.page_count;
                        self.page = page.page_index;
                        self.image_page = Some(page.page_index);
                        self.rendered_width = page.width;
                        // Upload the pixels once here instead of every frame
                        // (≈8.7 MB at A4 / 1240 px). `load_texture` is enough:
                        // the old handle is dropped when replaced, so the Id
                        // needs no stability across instances.
                        let image = Arc::new(egui::ColorImage::from_rgba_unmultiplied(
                            [page.width as usize, page.height as usize],
                            &page.pixels,
                        ));
                        self.tex = Some(ctx.load_texture(
                            "pdf-preview",
                            image,
                            egui::TextureOptions::LINEAR,
                        ));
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
                // Extreme case (render thread panicked): reap the receiver and report.
                self.rx = None;
                self.error = Some(PdfError::Render("render thread terminated".into()));
                ctx.request_repaint();
            }
        }
    }

    /// Clears the shown error so the next `refresh` renders again (retry after
    /// e.g. placing the missing pdfium library beside the executable).
    pub fn retry(&mut self, ctx: &egui::Context) {
        if self.error.take().is_some() {
            ctx.request_repaint();
        }
    }

    fn spawn(
        &mut self,
        ctx: &egui::Context,
        path: &Path,
        candidate_dirs: &[PathBuf],
        max_texture_side: u32,
    ) {
        let (tx, rx) = std::sync::mpsc::channel();
        let path = path.to_path_buf();
        let dirs = candidate_dirs.to_vec();
        let page = self.page;
        let width = target_width(self.zoom, self.max_texture_side);
        let repaint = ctx.clone();
        let spawned = std::thread::Builder::new()
            .name("pdf-preview".into())
            .spawn(move || {
                let result = pdfium::render_page(&path, page, width, &dirs, max_texture_side);
                let _ = tx.send(result);
                // Wake the UI on completion; results are harvested next frame
                // (no timed polling).
                repaint.request_repaint();
            })
            .is_ok();
        if spawned {
            self.rx = Some(rx);
            // One repaint so the spinner shows up immediately after the click.
            ctx.request_repaint();
        } else {
            self.error = Some(PdfError::Render("failed to spawn render thread".into()));
        }
    }

    /// Translates the typed error into UI text (translation happens at paint time).
    fn error_text(lang: Lang, err: &PdfError) -> String {
        match err {
            PdfError::LibraryMissing => crate::app::i18n::translate(
                lang,
                "pdf.lib_missing",
                "無法載入 pdfium.dll：請將 pdfium.dll 放在程式執行檔旁的資料夾（或以 PDFIUM_DYNAMIC_LIB_PATH 指向其所在資料夾）",
            )
            .to_string(),
            PdfError::PasswordProtected => {
                crate::app::i18n::translate(lang, "pdf.password", "此 PDF 已加密，需要密碼才能預覽")
                    .to_string()
            }
            PdfError::NoPages => {
                crate::app::i18n::translate(lang, "pdf.no_pages", "此 PDF 沒有可顯示的頁面")
                    .to_string()
            }
            PdfError::Open(message) => format!(
                "{}{message}",
                crate::app::i18n::translate(lang, "pdf.open_fail", "無法開啟此 PDF：")
            ),
            PdfError::Render(message) => format!(
                "{}{message}",
                crate::app::i18n::translate(lang, "pdf.render_fail", "PDF 轉譯失敗：")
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
        let mut retry = false;
        let color = if error {
            ui.visuals().error_fg_color
        } else {
            ui.visuals().weak_text_color.unwrap_or(egui::Color32::GRAY)
        };
        egui::ScrollArea::both()
            .id_salt(if error {
                "pdf-preview-error"
            } else {
                "pdf-preview-hint"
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
    pub fn ui(&mut self, ui: &mut egui::Ui, lang: Lang) -> PdfAction {
        self.rect = ui.max_rect();
        if !self.docked() && ui.ctx().input(|i| i.key_pressed(egui::Key::Escape)) {
            return PdfAction::Close;
        }
        let busy = self.rx.is_some();
        let mut close = false;
        let title = crate::app::i18n::translate(lang, "md.preview_title", "預覽");
        let prev_name = crate::app::i18n::translate(lang, "pdf.prev_page", "上一頁");
        let next_name = crate::app::i18n::translate(lang, "pdf.next_page", "下一頁");
        let page_label = crate::app::i18n::fill(
            crate::app::i18n::translate(lang, "pdf.page_label", "頁碼 {n} / {q}"),
            Some(self.page + 1),
            Some(&self.page_count.max(1).to_string()),
        );
        let (prev_enabled, next_enabled) = pager_enabled(self.page, self.page_count, busy);
        egui::Panel::top("pdf-preview-toolbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(egui::RichText::new(title).strong());
                if super::form::icon_button_enabled(
                    ui,
                    prev_enabled,
                    egui::Button::new("◀"),
                    prev_name,
                    prev_name,
                )
                .clicked()
                {
                    // Paging past an error is the retry path: clear and re-render.
                    self.error = None;
                    self.page = self.page.saturating_sub(1);
                    ui.ctx().request_repaint();
                }
                ui.label(page_label);
                if super::form::icon_button_enabled(
                    ui,
                    next_enabled,
                    egui::Button::new("▶"),
                    next_name,
                    next_name,
                )
                .clicked()
                {
                    self.error = None;
                    self.page += 1;
                    ui.ctx().request_repaint();
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let close_label = crate::app::i18n::translate(lang, "btn.close", "關閉");
                    if ui.button(close_label).clicked() {
                        close = true;
                    }
                    // Zoom controls: Ctrl+wheel works too; plain wheel keeps
                    // scrolling the page. The percent label doubles as reset.
                    let zoom_out = crate::app::i18n::translate(lang, "pdf.zoom_out", "縮小");
                    let zoom_in = crate::app::i18n::translate(lang, "pdf.zoom_in", "放大");
                    let zoom_reset =
                        crate::app::i18n::translate(lang, "pdf.zoom_reset", "重設縮放");
                    let percent = zoom_percent(self.zoom);
                    if ui.button("＋").on_hover_text(zoom_in).clicked() {
                        self.zoom_step(true);
                    }
                    let zoom_label = crate::app::i18n::fill(
                        crate::app::i18n::translate(lang, "pdf.zoom_label", "縮放 {n}%"),
                        Some(percent as usize),
                        None,
                    );
                    if ui
                        .button(egui::RichText::new(zoom_label).monospace())
                        .on_hover_text(zoom_reset)
                        .clicked()
                    {
                        self.set_zoom(1.0);
                    }
                    if ui.button("－").on_hover_text(zoom_out).clicked() {
                        self.zoom_step(false);
                    }
                });
            });
        });
        if close {
            return PdfAction::Close;
        }
        // Ctrl+wheel / trackpad pinch arrive as egui's `zoom_delta` (which does
        // not scroll the page); a plain wheel keeps scrolling normally. One
        // step per frame while the pointer rests on the preview. Applied before
        // the texture is borrowed below, so the zoom takes effect this frame.
        let over_preview = ui.rect_contains_pointer(self.rect);
        let zoom_delta = ui
            .ctx()
            .input(|i| if over_preview { i.zoom_delta() } else { 1.0 });
        if zoom_delta != 1.0 {
            self.zoom_step(zoom_delta > 1.0);
        }
        let shown = self
            .tex
            .as_ref()
            .filter(|_| self.image_page == Some(self.page));
        match (shown, &self.error) {
            (Some(tex), _) => {
                // Display at the zoomed size immediately: the cached texture is
                // GPU-rescaled until the debounced sharp re-render replaces it.
                let scale = target_width(self.zoom, self.max_texture_side) as f32
                    / self.rendered_width.max(1) as f32;
                let size = egui::vec2(tex.size()[0] as f32 * scale, tex.size()[1] as f32 * scale);
                egui::ScrollArea::vertical()
                    .id_salt("pdf-preview-scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui.add(
                            egui::Image::new(egui::load::SizedTexture::new(tex, size))
                                .max_width(ui.available_width())
                                .corner_radius(2.0),
                        );
                    });
            }
            (None, Some(err)) => {
                let text = Self::error_text(lang, err);
                let rest = ui.available_rect_before_wrap();
                let mut content = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("pdf-preview-body")
                        .max_rect(rest),
                );
                content.shrink_clip_rect(rest);
                if Self::message_panel(&mut content, lang, text, true, true) {
                    self.retry(ui.ctx());
                }
            }
            (None, None) => {
                // In flight (or just requested): show the rendering hint.
                let hint = crate::app::i18n::translate(lang, "pdf.rendering", "轉譯中…");
                let rest = ui.available_rect_before_wrap();
                let mut content = ui.new_child(
                    egui::UiBuilder::new()
                        .id_salt("pdf-preview-body")
                        .max_rect(rest),
                );
                content.shrink_clip_rect(rest);
                Self::message_panel(&mut content, lang, hint.into(), false, false);
            }
        }
        PdfAction::None
    }

    /// Whether a render job is in flight (test-only).
    #[cfg(test)]
    pub(crate) fn is_busy(&self) -> bool {
        self.rx.is_some()
    }

    /// The current typed error, untranslated (test-only).
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&PdfError> {
        self.error.as_ref()
    }

    /// `(rendered page, page count, image width, image height)` when a page
    /// image is loaded (test-only).
    #[cfg(test)]
    pub(crate) fn loaded_page(&self) -> Option<(usize, usize, usize, usize)> {
        let tex = self.tex.as_ref()?;
        let [w, h] = tex.size();
        Some((self.image_page?, self.page_count, w, h))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pager_buttons_follow_page_and_busy_state() {
        // Middle page: both directions enabled.
        assert_eq!(pager_enabled(2, 5, false), (true, true));
        // First page: cannot go back.
        assert_eq!(pager_enabled(0, 5, false), (false, true));
        // Last page: cannot go forward.
        assert_eq!(pager_enabled(4, 5, false), (true, false));
        // Busy: everything disabled.
        assert_eq!(pager_enabled(2, 5, true), (false, false));
        // Unknown count (0): treated as a single page, no going forward.
        assert_eq!(pager_enabled(0, 0, false), (false, false));
        assert_eq!(pager_enabled(0, 1, false), (false, false));
    }

    #[test]
    fn target_width_clamps_zoom_into_safe_range() {
        // 1.0 keeps the base render width; small zooms floor out at 240 px;
        // huge zooms stay below the adapter texture limit.
        assert_eq!(target_width(1.0, 8192), RENDER_WIDTH_PX);
        assert_eq!(target_width(0.01, 8192), 240);
        assert_eq!(target_width(100.0, 8192), 7373);
        // A tiny adapter limit still yields a usable width.
        assert_eq!(target_width(1.0, 256), 240);
    }

    #[test]
    fn zoom_percent_rounds_to_positive_ints() {
        assert_eq!(zoom_percent(1.0), 100);
        assert_eq!(zoom_percent(1.25), 125);
        assert_eq!(zoom_percent(0.25), 25);
        assert_eq!(zoom_percent(0.001), 1);
    }
}
