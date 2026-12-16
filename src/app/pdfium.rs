//! Pdfium dynamic-library binding and page rasterization for the PDF preview.
//!
//! All Pdfium calls live in this one file. The bindings are loaded at runtime
//! from a fixed set of candidate directories (the `PDFIUM_DYNAMIC_LIB_PATH`
//! directory, then the executable's own directory) — never from the current
//! working directory, to prevent DLL-planting, and never from the system PATH.
//! The loaded `PdfiumLibraryBindings` are not `Send`/`Sync`, so a `Pdfium`
//! instance and its document are created and dropped on the worker thread's
//! stack inside `render_page` and never cross threads.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use pdfium_render::prelude::*;

/// Fixed render width in pixels — crisp enough for a wide panel while keeping
/// render time low (same value as the reference implementation).
pub const RENDER_WIDTH_PX: u32 = 1240;

/// Typed outcome of binding/opening/rendering; translated to UI text at paint
/// time, never preformatted in the worker.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PdfError {
    /// No usable pdfium dynamic library was found next to the executable.
    LibraryMissing,
    /// The document is password-protected.
    PasswordProtected,
    /// The document could not be opened (corrupt, unreadable, ...).
    Open(String),
    /// The document contains no pages.
    NoPages,
    /// The page could not be rasterized.
    Render(String),
}

/// One rendered page plus document page count.
pub struct RenderedPage {
    pub pixels: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub page_count: usize,
    /// Page index actually rendered (clamped into range).
    pub page_index: usize,
}

/// Default candidate directories, probed once and cached for the process
/// lifetime (`default_candidate_dirs` reads environment variables and the
/// executable path, which the preview panel would otherwise do every frame).
static DEFAULT_DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();

/// Cached default candidate directories (see [`default_candidate_dirs`]).
pub fn cached_default_candidate_dirs() -> &'static Vec<PathBuf> {
    DEFAULT_DIRS.get_or_init(default_candidate_dirs)
}

/// The directory of the successfully bound pdfium library, remembered so later
/// render jobs skip probing again (`PdfiumLibraryBindings` themselves are not
/// `Send`/`Sync`, so only the path is cached — each render re-binds on its own
/// thread, which is cheap: the OS just refcount-opens the same DLL). Only
/// successes are cached: a failure must not poison the process, so a library
/// appearing later (or `PDFIUM_DYNAMIC_LIB_PATH` changing) is found on the
/// next render attempt. If the cached path stops binding, probing restarts.
static BOUND_LIBRARY: OnceLock<PathBuf> = OnceLock::new();

/// Candidate directories for the pdfium dynamic library, in probe order:
/// `PDFIUM_DYNAMIC_LIB_PATH` (if set) first, then the executable's directory.
/// Tests pass their own list instead; the CWD is deliberately never searched.
pub fn default_candidate_dirs() -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    if let Ok(dir) = std::env::var("PDFIUM_DYNAMIC_LIB_PATH")
        && !dir.trim().is_empty()
    {
        dirs.push(PathBuf::from(dir));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push(dir.to_path_buf());
    }
    dirs
}

/// Bind a `Pdfium` instance from the first candidate directory that works.
/// `LoadLibraryError` moves on to the next candidate; any other bind error is
/// returned directly as `PdfError::Open` (the library exists but is unusable).
pub fn bind_pdfium(candidate_dirs: &[PathBuf]) -> Result<Pdfium, PdfError> {
    if let Some(path) = BOUND_LIBRARY.get() {
        if let Ok(bindings) = Pdfium::bind_to_library(path) {
            return Ok(Pdfium::new(bindings));
        }
        // The cached library stopped binding (deleted / replaced): fall
        // through to a full re-probe below.
    }
    for dir in candidate_dirs {
        let path = Pdfium::pdfium_platform_library_name_at_path(dir);
        match Pdfium::bind_to_library(&path) {
            Ok(bindings) => {
                let _ = BOUND_LIBRARY.set(path.clone());
                return Ok(Pdfium::new(bindings));
            }
            // Not usable here — probe the next candidate directory.
            Err(PdfiumError::LoadLibraryError(_)) => continue,
            Err(err) => {
                return Err(PdfError::Open(format!("{}: {err}", path.display())));
            }
        }
    }
    // Not cached: a library placed beside the executable later is found on
    // the next attempt (the preview panel offers a retry button).
    Err(PdfError::LibraryMissing)
}

/// Page pixel height derived from the page's point aspect ratio for a fixed
/// render width; at least 64 px tall.
pub fn page_height_for_width(h_over_w: f32, width: u32) -> u32 {
    ((h_over_w.max(0.0) * width as f32).round() as u32).max(64)
}

/// Render one page of `path` fit to `target_width` pixels.
///
/// Runs on a background thread (spawned by the preview panel); opens and
/// closes the document per call — acceptable for preview usage. `page_index`
/// is clamped to the last page.
pub fn render_page(
    path: &Path,
    page_index: usize,
    target_width: u32,
    candidate_dirs: &[PathBuf],
    max_texture_side: u32,
) -> Result<RenderedPage, PdfError> {
    let pdfium = bind_pdfium(candidate_dirs)?;
    let document = pdfium
        .load_pdf_from_file(path, None)
        .map_err(|err| match err {
            PdfiumError::PdfiumLibraryInternalError(PdfiumInternalError::PasswordError) => {
                PdfError::PasswordProtected
            }
            other => PdfError::Open(format!("{other}")),
        })?;

    let page_count = usize::from(document.pages().len());
    if page_count == 0 {
        return Err(PdfError::NoPages);
    }
    let page_index = page_index.min(page_count - 1);

    // Fit-to-width: derive pixel height from the page's point aspect ratio.
    let (w_pts, h_pts) = {
        let rect = document
            .pages()
            .page_size(page_index as PdfPageIndex)
            .map_err(|err| PdfError::Open(format!("{err}")))?;
        (rect.width().value.max(1.0), rect.height().value.max(1.0))
    };
    let cap = max_texture_side.max(64);
    let width = target_width.max(64).min(cap);
    let height = page_height_for_width(h_pts / w_pts, width).min(cap);

    let page = document
        .pages()
        .get(page_index as PdfPageIndex)
        .map_err(|err| PdfError::Open(format!("{err}")))?;
    let bitmap = page
        .render(width as Pixels, height as Pixels, None)
        .map_err(|err| PdfError::Render(format!("{err}")))?;

    Ok(RenderedPage {
        width: bitmap.width() as u32,
        height: bitmap.height() as u32,
        pixels: bitmap.as_rgba_bytes().to_vec(),
        page_count,
        page_index,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Builds the bytes of a minimal but structurally valid single-page PDF
    /// with an A4 MediaBox (shared by the rendering unit test and the PDF UI
    /// test, which need a real renderable document).
    pub(crate) fn minimal_test_pdf() -> Vec<u8> {
        let objects = [
            b"<< /Type /Catalog /Pages 2 0 R >>".as_slice(),
            b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>".as_slice(),
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] >>".as_slice(),
        ];
        let mut pdf = Vec::new();
        pdf.extend_from_slice(b"%PDF-1.4\n");
        let mut offsets = Vec::new();
        for (i, obj) in objects.iter().enumerate() {
            offsets.push(pdf.len() as u32 + 9); // after "%PDF-1.4\n"
            pdf.extend_from_slice(format!("{} 0 obj\n", i + 1).as_bytes());
            pdf.extend_from_slice(obj);
            pdf.extend_from_slice(b"\nendobj\n");
        }
        let xref_at = pdf.len() as u32;
        pdf.extend_from_slice(b"xref\n0 4\n");
        pdf.extend_from_slice(b"0000000000 65535 f \n");
        for off in &offsets {
            pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
        }
        pdf.extend_from_slice(b"trailer\n<< /Size 4 /Root 1 0 R >>\n");
        pdf.extend_from_slice(format!("startxref\n{xref_at}\n%%EOF\n").as_bytes());
        pdf
    }

    #[test]
    fn page_height_follows_aspect_ratio_with_a_floor() {
        // A4 ratio (842/595 ≈ √2) at 1240 px wide.
        let a4 = 842.0 / 595.0;
        assert_eq!(page_height_for_width(a4, 1240), 1755);
        // Square page keeps the width.
        assert_eq!(page_height_for_width(1.0, 800), 800);
        // Degenerate ratio still yields the 64 px floor.
        assert_eq!(page_height_for_width(0.0, 800), 64);
    }

    /// Renders a hand-written minimal single-page A4 PDF through the real
    /// pdfium.dll in `vendor/`. Skipped (with a note) when the DLL is absent,
    /// e.g. on CI's mac/linux runners. The candidate directory list is passed
    /// explicitly instead of setting process-global environment variables.
    #[test]
    fn renders_minimal_pdf_page_from_vendor_dll() {
        let vendor = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vendor");
        if !vendor.join("pdfium.dll").exists()
            && !vendor.join("libpdfium.so").exists()
            && !vendor.join("libpdfium.dylib").exists()
        {
            eprintln!("skipped: vendor/ has no pdfium dynamic library on this platform");
            return;
        }
        let pdf = minimal_test_pdf();

        let dir = std::env::temp_dir().join(format!("madedit-pdf-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("minimal.pdf");
        std::fs::write(&path, &pdf).unwrap();

        let page = render_page(&path, 0, RENDER_WIDTH_PX, &[vendor.clone()], 8192)
            .expect("minimal PDF must render");
        assert_eq!(page.page_count, 1);
        assert_eq!(page.page_index, 0);
        let a4 = 842.0 / 595.0;
        let expect_h = page_height_for_width(a4, RENDER_WIDTH_PX);
        assert_eq!(page.width, RENDER_WIDTH_PX);
        assert!(
            (page.height as i64 - expect_h as i64).abs() <= 2,
            "height {} should match A4 ratio {expect_h}",
            page.height
        );
        assert_eq!(
            page.pixels.len(),
            page.width as usize * page.height as usize * 4
        );

        // Out-of-range page indexes clamp to the last page instead of failing.
        let page = render_page(&path, 99, RENDER_WIDTH_PX, &[vendor], 8192).expect("clamp");
        assert_eq!(page.page_index, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
