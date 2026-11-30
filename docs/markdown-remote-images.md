# Images in Markdown preview

**English** | [繁體中文](markdown-remote-images_zh-TW.md) | [简体中文](markdown-remote-images_zh-CN.md)

The in-app preview displays local images. Opening a Markdown document never requests an HTTP or HTTPS image, including badges and HTML image tags. A relative path resolves against the saved document's directory. Save an untitled document before using relative image paths.

The local SVG loader rasterizes large images in the background and caps their dimensions at the GPU texture limit. Mermaid and math use the diagram loader. Keep HTTP byte loaders and network fetching disabled in the Cargo features for the preview.

## Retained remote-image implementation (disabled)

The Markdown preview stays fully offline: opening a document sends no HTTP(S) request, so open-source users carry no network-privacy burden. The remote-image implementation (including SVG badges with query strings) works, so it is kept as commented-out code at the end of `src/app/mdpreview.rs` (`RemoteSvgLoader`). This section is a porting guide for that code. It is reference material, not current behavior.

To re-enable it:

1. Restore the `fetch` feature of `egui_commonmark` and the `http` feature of `egui_extras` in `Cargo.toml` (the commented lines there).
2. Uncomment the code at the end of `src/app/mdpreview.rs`.
3. Restore `RemoteSvgLoader::install(ctx, ...)` in `install_md_loaders` in `actions.rs`.
4. Restore the `test_remote_svg_loader_handles_query_strings` test in `ui_tests.rs` from git history.

Environment: egui/eframe **0.37**, egui_commonmark **0.26**, egui_extras **0.37** (Windows desktop). Original commits: `bd84d09` (remote images), `0c55ee6` (HTML `<img>`, GIF, background rasterization).

### Dependency features (nothing is on by default)

```toml
egui_commonmark = { version = "0.26", default-features = false,
                    features = ["pulldown_cmark", "load-images", "fetch"] }
egui_extras     = { version = "0.37", default-features = false,
                    features = ["svg", "http", "gif", "image"] }
```

- Without `http` / `fetch`, remote images fail with `No matching BytesLoader`. egui has no built-in downloader; it relies on ehttp (`egui_extras/http`) or egui_commonmark's `fetch`.
- `svg` rasterizes SVG (usvg/resvg), `gif` plays animated GIFs, and `image` decodes ordinary bitmaps.
- Install the loaders once at the render entry point: `egui_extras::install_image_loaders(ctx);`

### Pitfalls and fixes

1. **The SVG loader matches the URI extension but ignores `?` query strings.** egui's `has_extension(uri, "svg")` splits only on `#`, so the extension of `badge.svg?branch=main` becomes `svg?branch=main`. The built-in SvgLoader refuses it, the image crate loader cannot decode SVG, and the result is `No matching ImageLoader for format: "image/svg+xml; charset=utf-8"`. Fix: a custom loader that checks whether the path still ends in `.svg` after removing `?…`.
2. **egui_commonmark renders HTML as plain text.** A README's `<img src="data/logo.jpeg" height=200>` never loads an image. MadEdit hooked `CommonMarkViewer::render_html_fn(Some(&closure))` and rendered HTML fragments itself: `<img>` is drawn at its `height` (rasterized with `SizeHint::Height`) and other tags are stripped to text. The alternative, rewriting `<img>` to `![alt](uri)`, loses `height` and `align`. pulldown_cmark splits `<p>`, `<img>` and `</p>` into separate HTML events, so wrapper tags (`<p>`, `<br>`) must be cleaned up separately or they remain as literal text.
3. **Resolve relative paths against the `.md` file's folder.** Both Markdown images and HTML `<img>` need `base_dir.join(src)` turned into a `file:///` URI. Record the resolved URIs while walking the pulldown events; the error hints (⚠ + URI) and the Reload Images action use that list.
4. **Huge SVGs froze the UI for minutes.** Packaged log SVGs reached `66437×22000`; rendering at native size took 1 to 124 s each, about 400 s for ten. Fix: parse the natural size with `usvg::Tree::from_data` first, scale the target down to `ctx.max_texture_side` (2048 by default) and render with `SizeHint::Scale(reduced factor)`. It finishes in milliseconds, and egui scales the texture to the layout width without visible loss.
5. **Exceeding the texture limit panics instead of failing.** egui asserts each side is at most `max_texture_side` before uploading. Pass every rasterized result through `clamp_texture_size` (proportional downscale) as a second guard.
6. **Synchronous rasterization blocks the UI thread.** Copy the pattern of egui_extras' `DecodeCache` (it is `pub(crate)`, so it cannot be reused): insert `Poll::Pending` into the cache (check first so several frames do not schedule the same work), rasterize on a `std::thread::spawn` thread, write back `Poll::Ready`, then call `ctx.request_repaint()` **outside the lock** (calling ctx inside it deadlocks, as egui's own DecodeCache comment warns). Show a placeholder meanwhile.
7. **`SizeHint::default()` is `Scale(1.0)`, which renders at native size.** When the caller already gives a small target (HTML `height=200` → `SizeHint::Height(200)`), use it as is; it rasterizes in tens of milliseconds. Apply the reduction from item 4 only to `Scale` requests. Always reducing to 2048 was slower than necessary, because log SVGs with many elements still take seconds at 2048 wide.
8. **Numeric attributes need to tolerate trailing junk.** In `<img height=200/>` the value is `200/`. Take only the leading digits (tolerating `px` and `/`), and accept double-quoted, single-quoted and unquoted values.

### Code outline

```rust
pub struct RemoteSvgLoader {
    options: Arc<resvg::usvg::Options<'static>>,
    cache: Arc<Mutex<HashMap<(String, SizeHint), std::task::Poll<Rasterized>>>>,
}
type Rasterized = Result<Arc<egui::ColorImage>, String>;

impl ImageLoader for RemoteSvgLoader {
    fn id(&self) -> &str { Self::ID }

    fn load(&self, ctx: &egui::Context, uri: &str, size_hint: SizeHint) -> ImageLoadResult {
        // 1. Accept only http(s)/file URIs whose path (without ?… and #…) ends in .svg
        // 2. Cache hit with Ready -> return it
        // 3. ctx.try_load_bytes(uri); insert Pending (deduplicated) and spawn a worker:
        //    a. parse the natural size and pick the render hint from the caller's hint / texture limit
        //    b. load_svg_bytes_with_size(&bytes, hint, &options) -> clamp_texture_size
        //    c. write back Ready -> ctx.request_repaint() (outside the lock)
        // 4. Return Ok(ImagePoll::Pending { size: None }); the UI shows a placeholder
    }

    fn forget(&self, uri: &str) { /* clear the cache entry, paired with ctx.forget_image */ }
    fn forget_all(&self) { /* same */ }
    fn byte_size(&self) -> usize { 0 /* rasterized in the background; simplified */ }
}
```

The HTML hook:

```rust
let html = move |ui: &mut egui::Ui, html: &str| render_html_fragment(ui, html, base_dir);
let viewer = CommonMarkViewer::new()
    .explicit_image_uri_scheme(true)
    .render_math_fn(Some(&math))
    .render_html_fn(Some(&html)); // HTML handled by MadEdit

// Inside render_html_fragment:
// <img> -> read src / height (html_attr + html_numeric_attr)
// relative path -> image_uri(...) resolves it to an absolute file:/// URI
// SizeHint::Height(h) -> ctx.try_load_texture; when Ready,
//   Image::from_texture(texture).fit_to_exact_size(vec2(w, h)) (keeps the aspect ratio)
// Pending -> placeholder; Err -> ⚠ + URI
// other tags are stripped and the remaining text goes to ui.label()
```

### Verification (headless, CI-friendly)

- Loader unit tests: feed local bytes with `ctx.include_bytes(uri, svg_bytes)` and **poll** `try_load_image` until `Ready` (rasterization is asynchronous). For an oversized SVG (for example 4000×3000), assert that the result is at most 2048 and keeps its aspect ratio.
- Path-rewrite unit tests: relative paths resolve, remote URIs stay unchanged, and `<img>` inside code blocks is not rewritten.
- End to end (kittest): open a real README, check that `preview.image_uris` is complete and that frame times stay normal (the first frame within seconds, never a minutes-long freeze).

### Result when enabled

- Remote SVG badges with query strings (GitHub Actions, Zenodo) display.
- Local `<img>` images in a README display at their `height`, as in VS Code.
- GIFs animate.
- Large SVGs neither freeze (first frame from 400 s to under 3 s, then instant from the cache) nor crash.
