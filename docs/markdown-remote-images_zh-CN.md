# Markdown 预览中的图片

[English](markdown-remote-images.md) | [繁體中文](markdown-remote-images_zh-TW.md) | **简体中文**

内置预览只显示本地图片。打开 Markdown 文档时绝不发出 HTTP 或 HTTPS 图片请求，徽章与 HTML 图片标签也一样。相对路径以已保存文档所在的文件夹解析；未命名文档请先保存，再使用相对图片路径。

本地 SVG 加载器在后台栅格化大图，并把尺寸限制在 GPU 纹理上限内。Mermaid 与数学公式使用图表加载器。预览相关的 Cargo 特性请保持关闭 HTTP 字节加载器与网络抓取。

## 保留的远程图片实现（未启用）

Markdown 预览保持完全离线：打开文档不发出任何 HTTP(S) 请求，不给开源用户增加网络隐私负担。远程图片（含带查询字符串的 SVG 徽章）的实现完整可用，因此以注释形式保留在 `src/app/mdpreview.rs` 文件末尾（`RemoteSvgLoader`）。本节是这段代码的移植指南，属于参考资料，不代表当前行为。

重新启用的步骤：

1. 在 `Cargo.toml` 恢复 `egui_commonmark` 的 `fetch` 与 `egui_extras` 的 `http` 特性（该处已有注释掉的配置）。
2. 取消 `src/app/mdpreview.rs` 文件末尾代码的注释。
3. 在 `actions.rs` 的 `install_md_loaders` 恢复 `RemoteSvgLoader::install(ctx, ...)`。
4. 从 git 历史恢复 `ui_tests.rs` 中的 `test_remote_svg_loader_handles_query_strings` 测试。

环境：egui/eframe **0.37**、egui_commonmark **0.26**、egui_extras **0.37**（Windows 桌面）。原始提交：`bd84d09`（远程图片）、`0c55ee6`（HTML `<img>`、GIF、后台栅格化）。

### 依赖特性（默认什么都没开）

```toml
egui_commonmark = { version = "0.26", default-features = false,
                    features = ["pulldown_cmark", "load-images", "fetch"] }
egui_extras     = { version = "0.37", default-features = false,
                    features = ["svg", "http", "gif", "image"] }
```

- 没开 `http`／`fetch`，远程图片会直接报 `No matching BytesLoader`。egui 没有内置下载功能，要靠 ehttp（`egui_extras/http`）或 egui_commonmark 的 `fetch`。
- `svg` 负责 SVG 栅格化（usvg/resvg），`gif` 播放 GIF 动画，`image` 解码普通位图。
- 在绘制入口安装一次加载器：`egui_extras::install_image_loaders(ctx);`

### 陷阱与解法

1. **SVG 加载器以 URI 扩展名匹配，但不处理 `?` 查询字符串。** egui 的 `has_extension(uri, "svg")` 只按 `#` 切分，`badge.svg?branch=main` 的扩展名会被判成 `svg?branch=main`。内置 SvgLoader 拒绝加载，image crate 加载器也无法解码 SVG，最后报 `No matching ImageLoader for format: "image/svg+xml; charset=utf-8"`。解法：自定义加载器，判断去掉 `?…` 后路径是否仍以 `.svg` 结尾。
2. **egui_commonmark 把 HTML 当纯文本绘制。** README 常见的 `<img src="data/logo.jpeg" height=200>` 永远不会加载图片。MadEdit 用 `CommonMarkViewer::render_html_fn(Some(&closure))` 接管 HTML 片段：`<img>` 按 `height` 属性显示（以 `SizeHint::Height` 栅格化），其余标签剥除后当文本。另一种做法是把 `<img>` 改写成 `![alt](uri)`，但会丢失 `height` 与 `align`。pulldown_cmark 会把 `<p>`、`<img>`、`</p>` 拆成多个 HTML 事件，包装标签（`<p>`、`<br>`）要另外清掉，否则会以字面文本残留。
3. **相对路径要自己以 `.md` 所在文件夹解析。** Markdown 图片与 HTML `<img>` 都需要 `base_dir.join(src)` 再转成 `file:///` URI。遍历 pulldown 事件时统一记录解析后的 URI 列表；错误提示（⚠ + URI）与“重新加载图片”都依赖这份列表。
4. **巨型 SVG 让 UI 冻结数分钟。** 打包记录的 SVG 原生尺寸高达 `66437×22000`，按原生尺寸绘制每张 1～124 秒，十张约 400 秒。解法：先用 `usvg::Tree::from_data` 解析自然尺寸，把绘制目标等比缩到 `ctx.max_texture_side`（默认 2048）以内，以 `SizeHint::Scale(缩小后倍率)` 绘制。毫秒级完成，egui 再按布局宽度缩放，看不出损失。
5. **超过纹理上限会直接 panic，而不是报告错误。** egui 上传纹理前会断言边长不超过 `max_texture_side`。所有栅格化结果都再经过 `clamp_texture_size`（等比缩小）作为第二道保险。
6. **同步栅格化会卡住 UI 线程。** 仿照 egui_extras 的 `DecodeCache` 模式自己实现（它是 `pub(crate)`，外部无法使用）：先在缓存放入 `Poll::Pending`（先查重，避免多帧重复调度），在 `std::thread::spawn` 的后台线程栅格化，写回 `Poll::Ready` 后**在锁外**调用 `ctx.request_repaint()`（在锁内调用 ctx 会死锁，egui 自己的 DecodeCache 注释也有警告）。期间显示占位框。
7. **`SizeHint::default()` 是 `Scale(1.0)`，会按原生尺寸绘制。** 调用方已给出足够小的目标时（HTML `height=200` → `SizeHint::Height(200)`），直接使用，几十毫秒就能完成；只有 `Scale` 类请求才套用第 4 点的缩小。一律缩到 2048 反而比必要的慢，因为元素很多的记录 SVG 在 2048 宽时仍要数秒。
8. **数值属性要容忍尾部杂讯。** `<img height=200/>` 的属性值是 `200/`。只取前导数字（容忍 `px`、`/`），双引号、单引号、无引号三种写法都要支持。

### 代码骨架

```rust
pub struct RemoteSvgLoader {
    options: Arc<resvg::usvg::Options<'static>>,
    cache: Arc<Mutex<HashMap<(String, SizeHint), std::task::Poll<Rasterized>>>>,
}
type Rasterized = Result<Arc<egui::ColorImage>, String>;

impl ImageLoader for RemoteSvgLoader {
    fn id(&self) -> &str { Self::ID }

    fn load(&self, ctx: &egui::Context, uri: &str, size_hint: SizeHint) -> ImageLoadResult {
        // 1. 只接受路径（去掉 ?… 与 #…）以 .svg 结尾的 http(s)/file URI
        // 2. 缓存命中 Ready → 直接返回
        // 3. ctx.try_load_bytes(uri)；放入 Pending（查重）后交给后台线程：
        //    a. 解析自然尺寸，按调用方提示／纹理上限决定绘制提示
        //    b. load_svg_bytes_with_size(&bytes, hint, &options) → clamp_texture_size
        //    c. 写回 Ready → ctx.request_repaint()（锁外）
        // 4. 返回 Ok(ImagePoll::Pending { size: None })，UI 显示占位框
    }

    fn forget(&self, uri: &str) { /* 清除缓存，配合 ctx.forget_image */ }
    fn forget_all(&self) { /* 同上 */ }
    fn byte_size(&self) -> usize { 0 /* 后台栅格化，简化报告 */ }
}
```

HTML 接管的关键：

```rust
let html = move |ui: &mut egui::Ui, html: &str| render_html_fragment(ui, html, base_dir);
let viewer = CommonMarkViewer::new()
    .explicit_image_uri_scheme(true)
    .render_math_fn(Some(&math))
    .render_html_fn(Some(&html)); // HTML 由 MadEdit 处理

// render_html_fragment 内：
// <img> → 取出 src / height（html_attr + html_numeric_attr）
// 相对路径 → image_uri(...) 解析成绝对 file:/// URI
// SizeHint::Height(h) → ctx.try_load_texture；Ready 时
//   Image::from_texture(texture).fit_to_exact_size(vec2(w, h))（保持宽高比）
// Pending → 占位框；Err → ⚠ + URI
// 其余标签剥除，剩下的文本交给 ui.label()
```

### 验证方法（无头，可放进 CI）

- 加载器单元测试：用 `ctx.include_bytes(uri, svg_bytes)` 喂本地字节，并**轮询** `try_load_image` 直到 `Ready`（栅格化是异步的）。超大 SVG（例如 4000×3000）要断言结果不超过 2048 且保持宽高比。
- 路径改写单元测试：相对路径正确解析、远程 URI 不变、代码块内的 `<img>` 不被改写。
- 端到端（kittest）：打开真实 README，检查 `preview.image_uris` 完整、每帧耗时正常（第一帧在数秒内，不能出现分钟级冻结）。

### 启用后的效果

- 带查询字符串的远程 SVG 徽章（GitHub Actions、Zenodo）正常显示。
- README 中的本地 `<img>` 按 `height` 属性显示，与 VS Code 一致。
- GIF 自动播放。
- 大型 SVG 不再冻结（第一帧从 400 秒降到 3 秒内，之后由缓存即时打开），也不再崩溃。
