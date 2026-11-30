# Markdown 預覽中的圖片

[English](markdown-remote-images.md) | **繁體中文** | [简体中文](markdown-remote-images_zh-CN.md)

內建預覽只顯示本機圖片。開啟 Markdown 文件時絕不發出 HTTP 或 HTTPS 圖片請求，徽章與 HTML 圖片標籤也一樣。相對路徑以已儲存文件所在的資料夾解析；未命名文件請先儲存，再使用相對圖片路徑。

本機 SVG 載入器在背景點陣化大圖，並把尺寸限制在 GPU 紋理上限內。Mermaid 與數學式使用圖表載入器。預覽相關的 Cargo 特性請維持關閉 HTTP 位元組載入器與網路抓取。

## 保留的遠端圖片實作（未啟用）

Markdown 預覽保持完全離線：開啟文件不發出任何 HTTP(S) 請求，不給開源使用者增加網路隱私負擔。遠端圖片（含帶查詢字串的 SVG 徽章）的實作完整可用，因此以註解形式保留在 `src/app/mdpreview.rs` 檔尾（`RemoteSvgLoader`）。本節是這段程式碼的移植指南，屬於參考資料，不代表目前行為。

重新啟用的步驟：

1. 在 `Cargo.toml` 恢復 `egui_commonmark` 的 `fetch` 與 `egui_extras` 的 `http` 特性（該處已有註解掉的設定）。
2. 取消 `src/app/mdpreview.rs` 檔尾程式碼的註解。
3. 在 `actions.rs` 的 `install_md_loaders` 恢復 `RemoteSvgLoader::install(ctx, ...)`。
4. 從 git 歷史恢復 `ui_tests.rs` 中的 `test_remote_svg_loader_handles_query_strings` 測試。

環境：egui/eframe **0.37**、egui_commonmark **0.26**、egui_extras **0.37**（Windows 桌面）。原始提交：`bd84d09`（遠端圖片）、`0c55ee6`（HTML `<img>`、GIF、背景點陣化）。

### 相依特性（預設什麼都沒開）

```toml
egui_commonmark = { version = "0.26", default-features = false,
                    features = ["pulldown_cmark", "load-images", "fetch"] }
egui_extras     = { version = "0.37", default-features = false,
                    features = ["svg", "http", "gif", "image"] }
```

- 沒開 `http`／`fetch`，遠端圖片會直接報 `No matching BytesLoader`。egui 沒有內建下載功能，要靠 ehttp（`egui_extras/http`）或 egui_commonmark 的 `fetch`。
- `svg` 負責 SVG 點陣化（usvg/resvg），`gif` 播放 GIF 動畫，`image` 解碼一般點陣圖。
- 在繪製入口安裝一次載入器：`egui_extras::install_image_loaders(ctx);`

### 陷阱與解法

1. **SVG 載入器以 URI 副檔名比對，但不處理 `?` 查詢字串。** egui 的 `has_extension(uri, "svg")` 只按 `#` 切割，`badge.svg?branch=main` 的副檔名會被判成 `svg?branch=main`。內建 SvgLoader 拒絕載入，image crate 載入器也無法解碼 SVG，最後報 `No matching ImageLoader for format: "image/svg+xml; charset=utf-8"`。解法：自訂載入器，判斷去掉 `?…` 後路徑是否仍以 `.svg` 結尾。
2. **egui_commonmark 把 HTML 當純文字繪製。** README 常見的 `<img src="data/logo.jpeg" height=200>` 永遠不會載入圖片。MadEdit 用 `CommonMarkViewer::render_html_fn(Some(&closure))` 接手 HTML 片段：`<img>` 依 `height` 屬性顯示（以 `SizeHint::Height` 點陣化），其餘標籤剝除後當文字。另一種做法是把 `<img>` 改寫成 `![alt](uri)`，但會失去 `height` 與 `align`。pulldown_cmark 會把 `<p>`、`<img>`、`</p>` 拆成多個 HTML 事件，包裝標籤（`<p>`、`<br>`）要另外清掉，否則會以字面文字殘留。
3. **相對路徑要自己以 `.md` 所在資料夾解析。** Markdown 圖片與 HTML `<img>` 都需要 `base_dir.join(src)` 再轉成 `file:///` URI。走訪 pulldown 事件時統一記錄解析後的 URI 清單；錯誤提示（⚠ + URI）與「重新載入圖片」都依賴這份清單。
4. **巨型 SVG 讓 UI 凍結數分鐘。** 打包記錄的 SVG 原生尺寸高達 `66437×22000`，以原生尺寸繪製每張 1～124 秒，十張約 400 秒。解法：先用 `usvg::Tree::from_data` 解析自然尺寸，把繪製目標等比縮到 `ctx.max_texture_side`（預設 2048）以內，以 `SizeHint::Scale(縮小後倍率)` 繪製。毫秒級完成，egui 再依版面寬度縮放，看不出損失。
5. **超過紋理上限會直接 panic，而不是回報錯誤。** egui 上傳紋理前會斷言邊長不超過 `max_texture_side`。所有點陣化結果都再經過 `clamp_texture_size`（等比縮小）當第二道保險。
6. **同步點陣化會卡住 UI 執行緒。** 仿照 egui_extras 的 `DecodeCache` 模式自己實作（它是 `pub(crate)`，外部無法使用）：先在快取放入 `Poll::Pending`（先查重，避免多個畫面重複排程），在 `std::thread::spawn` 的背景執行緒點陣化，寫回 `Poll::Ready` 後**在鎖外**呼叫 `ctx.request_repaint()`（在鎖內呼叫 ctx 會死結，egui 自己的 DecodeCache 註解也有警告）。期間顯示佔位框。
7. **`SizeHint::default()` 是 `Scale(1.0)`，會以原生尺寸繪製。** 呼叫端已給出夠小的目標時（HTML `height=200` → `SizeHint::Height(200)`），直接使用，幾十毫秒就能完成；只有 `Scale` 類請求才套用第 4 點的縮小。一律縮到 2048 反而比必要的慢，因為元素很多的記錄 SVG 在 2048 寬時仍要數秒。
8. **數值屬性要容忍尾巴雜訊。** `<img height=200/>` 的屬性值是 `200/`。只取前導數字（容忍 `px`、`/`），雙引號、單引號、無引號三種寫法都要支援。

### 程式碼骨架

```rust
pub struct RemoteSvgLoader {
    options: Arc<resvg::usvg::Options<'static>>,
    cache: Arc<Mutex<HashMap<(String, SizeHint), std::task::Poll<Rasterized>>>>,
}
type Rasterized = Result<Arc<egui::ColorImage>, String>;

impl ImageLoader for RemoteSvgLoader {
    fn id(&self) -> &str { Self::ID }

    fn load(&self, ctx: &egui::Context, uri: &str, size_hint: SizeHint) -> ImageLoadResult {
        // 1. 只接受路徑（去掉 ?… 與 #…）以 .svg 結尾的 http(s)/file URI
        // 2. 快取命中 Ready → 直接回傳
        // 3. ctx.try_load_bytes(uri)；放入 Pending（查重）後交給背景執行緒：
        //    a. 解析自然尺寸，依呼叫端提示／紋理上限決定繪製提示
        //    b. load_svg_bytes_with_size(&bytes, hint, &options) → clamp_texture_size
        //    c. 寫回 Ready → ctx.request_repaint()（鎖外）
        // 4. 回傳 Ok(ImagePoll::Pending { size: None })，UI 顯示佔位框
    }

    fn forget(&self, uri: &str) { /* 清除快取，搭配 ctx.forget_image */ }
    fn forget_all(&self) { /* 同上 */ }
    fn byte_size(&self) -> usize { 0 /* 背景點陣化，簡化回報 */ }
}
```

HTML 接手的關鍵：

```rust
let html = move |ui: &mut egui::Ui, html: &str| render_html_fragment(ui, html, base_dir);
let viewer = CommonMarkViewer::new()
    .explicit_image_uri_scheme(true)
    .render_math_fn(Some(&math))
    .render_html_fn(Some(&html)); // HTML 由 MadEdit 處理

// render_html_fragment 內：
// <img> → 取出 src / height（html_attr + html_numeric_attr）
// 相對路徑 → image_uri(...) 解析成絕對 file:/// URI
// SizeHint::Height(h) → ctx.try_load_texture；Ready 時
//   Image::from_texture(texture).fit_to_exact_size(vec2(w, h))（保持寬高比）
// Pending → 佔位框；Err → ⚠ + URI
// 其餘標籤剝除，剩下的文字交給 ui.label()
```

### 驗證方法（無頭，可放進 CI）

- 載入器單元測試：用 `ctx.include_bytes(uri, svg_bytes)` 餵本機位元組，並**輪詢** `try_load_image` 直到 `Ready`（點陣化是非同步的）。超大 SVG（例如 4000×3000）要斷言結果不超過 2048 且保持寬高比。
- 路徑改寫單元測試：相對路徑正確解析、遠端 URI 不變、程式碼區塊內的 `<img>` 不被改寫。
- 端對端（kittest）：開啟真實 README，檢查 `preview.image_uris` 完整、每個畫面耗時正常（第一個畫面在數秒內，不能出現分鐘級凍結）。

### 啟用後的效果

- 帶查詢字串的遠端 SVG 徽章（GitHub Actions、Zenodo）正常顯示。
- README 中的本機 `<img>` 依 `height` 屬性顯示，與 VS Code 一致。
- GIF 自動播放。
- 大型 SVG 不再凍結（第一個畫面從 400 秒降到 3 秒內，之後由快取即時開啟），也不再崩潰。
