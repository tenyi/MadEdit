# MadEdit Rust 重制版

**以现代 Rust 与 egui 重新打造的跨平台、轻量、快速的文本 / 列块 / 十六进制编辑器**  

[English](README.md) | [繁體中文](README_zh-TW.md) | 简体中文

---

## 📖 项目背景与愿景

原版 C++ / wxWidgets 架构的 **MadEdit** 是许多开发者与数据处理人员心目中的经典工具（支持列块编辑、十六进制查看与多种字符编码切换），但随着时间推移，庞杂的 C++ 跨平台依赖与编译链在现代 Windows、macOS 与 Linux 环境下日益难以维护。笔者曾用 MadEdit-Mod 的源代码重新构建出 macOS 与 Linux 版本，但速度慢，许多功能在 Windows 以外的平台难以正常运作，尤其是字体显示，修改后各平台表现不一致，于是才使用 Rust 重制。

**MadEdit** 以 **Rust (Edition 2024)** 与即时模式 GUI 框架 **[egui / eframe](https://github.com/emilk/egui)** 重新打造，遵循 **KISS (Keep It Simple, Stupid)** 设计原则，在零 C++ GUI 系统库依赖的前提下，重现原版 MadEdit 的经典界面与命令集（共 176 个命令：原版命令表的 165 个，加上后续新增的命令）。

> [!NOTE]
> MadEdit **不是**代码编辑器或 IDE，而是一款轻巧的纯文本编辑器（兼支持列块与十六进制模式）。如果您需要以 Rust 开发的代码编辑器或 IDE，请改用 [Zed](https://zed.dev/)。

> 界面最初以 Slint 实现，2026-10 改写为 egui，以便用户任选系统字体（含比例字体），并更完整地处理输入法，详见 [ADR 0011](docs/adr/0011-egui-rewrite.md)。

---

## ✨ 核心功能

### 1. 三种编辑与查看模式
- **文本模式 (Text Mode)**：普通文本与代码编辑，支持智能缩进的行首键 (`Home`)、整行上下移动、复制行与删除行。
- **列块模式 (Column / Block Mode)**：
  - 按视觉列（半角字符占 1 列、CJK 全角字符占 2 列、按 Tab 对齐）进行二维矩形选择。
  - 可从工具栏切换，或按住 `Alt + 鼠标拖动` / `Alt + Shift + 方向键` 进行矩形选择。
  - 支持**矩形复制、剪切、按列对齐粘贴、多行同时输入与块删除**（较短的行自动以空格补齐）。
- **十六进制模式 (Hex Mode)**：
  - 经典三栏视图：**偏移地址 (Offset)**、**十六进制字节 (Hex Bytes)**、**ASCII 预览**。
  - 支持跳转到十六进制偏移（如 `0x1A40`）与十六进制字节序列搜索（如 `4D 5A 90`）。

### 2. 字体与输入法
- 在**「工具 → 选项 → 常规」**可分别设置界面与编辑区的字体和字号，修改后即时预览。重置按钮可将界面恢复为 13 pt、编辑区恢复为 16 pt。按「应用」或「确定」保存，按「取消」恢复已保存的外观。也可从**「查看 → 字体」**调整编辑区字体。
- 编辑区可任选系统字体与字号（含比例字体），CJK 字符会自动回退到系统的中日韩字体。使用比例字体时请关闭等宽模式（查看 > 字体），选用比例字体时 MadEdit 也会询问是否关闭。等宽字体的绘制会比比例字体略快，因为比例字体需要逐字绘制，才能让光标与选区保持对齐。
- 支持 macOS 输入法（注音、仓颉等）的预编辑显示与候选窗口定位。
- 界面语言可跟随系统，也可在「查看 → 界面语言」与选项中改为 English、繁體中文、简体中文、日本語、한국어、Deutsch、Español、Français、Italiano、Português。语言名称一律以该语言本身的写法显示。
- **「选项 → 常规 → 图形」**可在 Windows 与 Linux 上选择下次启动时使用的图形后端（Windows 默认使用 DirectX 12，无法使用时回退到 OpenGL；Linux 使用平台默认值；也可选择 Vulkan 或 OpenGL），在 Windows 上提供软件渲染（备选）开关，还可选择 GPU 偏好（系统默认、省电或高性能），并显示当前使用的显卡与后端。非默认的图形设置无法启动时会自动恢复默认设置，并在下次启动时提示；更改需重新启动程序后生效。

### 3. 多编码支持与防损坏保护
- 基于 `encoding_rs` 与自定义的 UTF-16 编解码器，支持 **UTF-8、UTF-8 BOM、UTF-16LE、UTF-16BE、Big5、GB18030、Shift_JIS、EUC-KR、windows-1252、ISO-8859-1** 等编码。
- **打开时智能检测**：优先识别 BOM；没有 BOM 时先尝试严格 UTF-8，再根据内容识别 Big5、GBK/GB18030、Shift_JIS、EUC-KR、EUC-JP 等编码，因此 GBK 编码的 `.ini` 文件会以 GBK 打开，而不会被回退编码解成乱码。回退编码（默认 Big5）只在无法判断时使用。新文档默认使用 UTF-8。
- **无损保护**：文件含有无法无损解码的字节时，状态栏会发出警告并拒绝覆盖保存，同时提供**「重新解码」**与**「转换编码」**。

### 4. 大文件引擎
- **Piece Table** 以定位读取（pread）分页缓存原始文件，不使用 mmap（避免文件被外部截断时发生 SIGBUS）。
- 超过大小阈值的文件以十六进制模式打开，数据保留在磁盘上按需读取。

### 5. Markdown 预览（含 Mermaid 图表）
- 从「查看 → 预览」或工具栏的预览按钮打开，在应用内直接渲染 Markdown（`egui_commonmark`）；预览类型由扩展名决定。
- ` ```mermaid ` 代码块由 [**fermaid**](https://github.com/tenyi/fermaid) 渲染为图表，无需浏览器或 Node.js。
  fermaid 是本项目作者专为 Markdown 预览开发的纯 Rust Mermaid 渲染引擎，支持目前 Mermaid 的所有图表类型，能快速生成预览图。
- LaTeX 数学公式（行内 `$…$`、居中块 `$$…$$`）由同样是纯 Rust 的 [`latex-rust`](https://crates.io/crates/latex-rust) 渲染；最外层 `\text{…}` 中的中文以预览字体显示，无法渲染的公式会显示其 TeX 源码。
- 图片的相对路径以文档所在文件夹为基准，支持 PNG、JPEG、GIF、WebP 与 SVG。预览不会下载 HTTP 图片。
- 默认在主窗口内以**独立标签页**打开，也可切换为**左右并排**或**上下并排**；关闭预览标签页会保留源文档。并排时预览与编辑区各占一半，预览可**同步滚动**跟随编辑区。
- 支持缩放（`Ctrl` / `⌘` + 滚轮或触控板双指捏合）与图表适应宽度；高对比度配色（深色模式为纯黑背景，浅色模式为纯白背景）。
- 预览状态按标签页分别保存，切换标签页时随之切换。
- 预览 HTML 文件时会打开系统浏览器。

### 6. 原版 MadEdit 命令集
- **单实例**：再次启动 MadEdit 时会把文件交给已有窗口，并将该窗口带到前台。文件以标签页打开，重复打开同一文件会切换到其已有标签页；未指定文件时则恢复已有窗口。使用不同 `MADEDIT_CONFIG_DIR` 目录的实例互相独立。
- **文件**：多文档标签页、保存副本、全部保存、最近使用的文件、只读标记、打印与应用内打印预览（A4 分页、翻页、缩放）、会话保存。关闭最后一个标签页后保留空白工作区，不会自动新建未命名文档，也不会退出程序。「工具 > 选项 > 常规」可自动重新加载被其他程序修改的文件，但仅在文件没有未保存修改时才会自动加载。
- **编辑**：书签行操作、十六进制字符串互转、缩进、注释、大小写转换、全角/半角转换、Tab 与空格互转、数字递增、排序、按列对齐。
- **搜索**：纯文本 / 区分大小写 / 全字匹配 / 正则 / 十六进制查找与替换、在多个文件中查找/替换、跳转到匹配的括号。
- **查看**：自动换行、行号、书签栏、标尺、控制字符、当前行、栏位提示线、系统/浅色/深色主题、Markdown/HTML 预览。`.svg` 文件也可作为图形预览（查看 > 预览）：经 resvg 栅格化后显示在独立标签页或停靠面板中，支持缩放、保存后实时刷新与深浅色主题。
- **文件视图面板**：从「查看 > 文件视图」打开左侧面板，其中的标签页（列表与打开）包含「收藏」树：在「收藏」根节点上右键可添加分组、文件夹中的文件、单个文件、当前文件或所有已打开的文件，也可在文件名与完整路径之间切换显示；在分组上右键可重命名或删除，双击则打开该分组中的所有文件。「打开」标签页列出所有编辑器标签页，即使标签栏放不下也能切换文件。下方另列出最近打开的文件。收藏保存在 `settings.json` 中，移除收藏不会影响磁盘上的文件。
- **PowerShell**：打开 `.ps1`、`.psm1`、`.psd1` 文件时自动应用完整的语法高亮，语法定义随程序内置、可离线使用，无需额外配置。
- **Squirrel**：打开 `.nut` 脚本（Squirrel 是许多游戏使用的脚本语言，<https://squirrel-lang.org/>）时自动应用内置语法高亮，涵盖类、函数、关键字、字符串与注释；同时包含用户的 ADO 数据库、Win32 与 MFC 扩展（例如 `ADOSQLCommand`、`ADODataset`、`AttachToDB`、`MB_OK`、`CString`），类型、函数与常量分别以不同颜色显示。
- **INI**：打开 `.ini`、`.cfg`、`.conf` 文件时自动应用内置高亮，涵盖节、键、值与 `;` 注释。
- **代码折叠**：「查看 > 代码折叠」可折叠 C 风格文件（`.c`、`.cpp`、`.h`、`.java`、`.js`、`.rs`、`.go`、`.php`、`.nut`、`.json` 等）的 `{ }` 块与多行注释、Python 按缩进划分的块（含连续的 `#` 注释），以及 PowerShell 的花括号与注释（`#`、`<# … #>`，here-string 的内容会被跳过）。点击行号右侧的小三角即可折叠，折叠后的首行显示「⋯ N 行」，再次点击即展开；同一菜单中还有「折叠/展开」（Ctrl+Shift+`[`）、「全部折叠」与「全部展开」。光标所在的块会自动展开，在外层代码中编辑也不会让已折叠的块失效。默认关闭，可在「选项 > 编辑」或查看菜单中开启。
- **运行脚本**：「工具 > 运行脚本」（F5）运行当前文件，并将输出实时显示在窗口底部可调整大小的「运行输出」面板中，显示退出码、耗时（运行结束后固定）与「停止」按钮。有选中文本时只运行选中部分：内容以文档本身的编码写入临时文件（GBK 脚本仍保持 GBK，供 ANSI 解释器使用）；否则运行整个文件，有未保存的修改会先保存。解释器按扩展名选择：`.nut` 使用 `nut.exe`（与 `MadEdit.exe` 位于同一目录或在 `PATH` 中）、`.py` 使用 `python -u`、`.lua` 使用 `lua`。在 Windows 上，`.ps1` 使用 PowerShell，`.bat` 和 `.cmd` 使用 cmd。运行选中部分时以源文档所在目录为工作目录。运行期间再按 F5 会显示当前的运行输出。控制台输出若是有效的 UTF-8 则按 UTF-8 解码，否则按 GBK 解码，因此本地化消息不会乱码。脚本运行期间，面板底部会显示一个输入行：输入一行文字并按 Enter 即可发送到脚本的标准输入（适用于 `set /p`、`input()` 这类逐行提示）。脚本也可以向标准输出打印一行以 `MADEDIT-INPUT:` 开头的文字来预填这一行：该行本身不会显示，前缀之后的内容会填入输入行，可在修改后再按 Enter。预填不会覆盖用户已输入的文字；每提交一行，脚本的下一个提示就可以再次预填。
- **比较文件**：「工具 > 比较文件」（或「以二进制比较文件」）在独立窗口中并排显示两个文件。文本逐行比较，已打开的文件使用编辑器中的内容；修改、删除与插入的行以颜色标示，并突出显示发生变化的词语，两个窗格之间以连线对应相同的差异（不插入空白填充行），概览栏显示所有差异，移动到其他位置的行另以颜色标示，鼠标悬停可查看提示，点击即可跳转到另一处。二进制文件以对齐的十六进制行比较：插入或删除的字节在另一侧对应空白单元格，使后续内容重新对齐，搬移或位移的块标示为已移动，概览栏同样显示所有差异。可选择忽略空行、大小写、空白（空格/Tab）或换行符（CRLF/LF/CR）的差异。两侧同步滚动；Alt+↓/Alt+↑（或 F8/Shift+F8）逐个跳转差异，Alt+→/Alt+← 将当前文本差异合并到右侧/左侧文件，作为该标签页中可撤销、尚未保存的编辑。超过 10 MiB 的文件会先请求确认，确认后在后台比较，并显示可取消的「正在比较…」窗口。
- **主题编辑器**：打开**「查看 → 界面主题 → 编辑主题颜色…」**，从 26 款预设中选择一款，同时应用于界面与语法高亮。每款预设都会自动跟随当前的浅色或深色外观。预设与颜色的更改会在主窗口中即时预览。按「应用」或「确定」保存，按「取消」恢复已保存的外观。「恢复默认颜色」会将两种外观都恢复为 MadEdit 的默认值。在 KDE Plasma 上，可开启「使用 KDE Plasma 配色方案」，让界面颜色与深浅外观跟随桌面设置。另请参阅[主题资源说明](assets/themes/README.md)与 [JSON Schema](docs/theme.schema.json)。
- **自定义语法与主题**：将 Sublime Text 的 `.sublime-syntax` 定义放入 `settings.json` 所在目录下的 `syntaxes/`，将 TextMate 的 `.tmTheme` 文件放入 `themes/`（「帮助 > 关于」会显示其路径；也可用 `MADEDIT_CONFIG_DIR` 指定目录）。支持子目录，符号链接会被跳过。安装文件后请重新启动 MadEdit。
  - 自定义定义的优先级高于内置的扩展名匹配与近似语言回退，可从「查看 > 语法类型」中选择。与预设同名的主题文件（如 `Ocean (Light).tmTheme`）会覆盖该预设在对应外观下的语法配色。默认配色的文件名请参阅[主题资源说明](assets/themes/README.md)。
  - [`examples/syntaxes/`](examples/syntaxes/README.md) 提供未内置的 Visual Basic 6/VBA/VBScript/VB.NET 与 ASP.NET Web Forms 页面（`.aspx`）的现成示例，并附有自行编写语法定义的说明。
  - 升级时，与内置预设相符的旧版语法配色设置会选择该预设。其他独立主题则改用所选预设的语法配色。若要继续使用自定义配色，请将其文件复制为与预设及外观相对应的文件名。
  - 格式错误的文件会被单独跳过，并在 stderr 输出诊断信息；有效的资源与内置项目仍可正常使用。
- **宏与工具**：宏录制与回放、快捷键重新分配与可搜索的快捷键列表（帮助 > 键盘快捷键，F1）、拼写检查、字数统计、简繁及日文汉字转换、JSON/XML 格式化，以及基于 dprint 的格式化工具（工具 > 转换/格式化 >「dprint 格式化」），支持 C/C++/Objective-C（clang-format）、JavaScript/TypeScript、JSON/JSONC、CSS/SCSS、HTML/XML/SVG/Vue/Svelte、YAML、Markdown、TOML、GraphQL、SQL、Dockerfile、Shell、Python、Go、PHP、Lua 与 C#。

### 7. 正则表达式方言

「查找/替换」（以及「在文件中查找」）除纯文本外，还支持三种方言的正则表达式——**Unix**、**Perl** 与 **UltraEdit**——可在查找窗口的选项区（「正则」开关下方的方言下拉列表）中选择；每个历史记录时钟图标旁另有「`.*`」**正则生成器**菜单，选中的语法元素会插入到光标处。

**Unix 语法**

| 符号 | 含义 | 示例 |
| --- | --- | --- |
| `^` / `$` | 行首/行尾 | `^ab` → "abab"；`ab$` → "abab" |
| `.` | 任意字符（不含换行） | `a.c` → "abc a c" |
| `*` / `+` | 前一项出现零次或多次/一次或多次 | `ab*c` → "ac abc abbc"；`ab+c` → "abbc abc" |
| `[ ]` / `[^ ]` | 字符集/排除字符集 | `[abc]+` → "abcd"；`[^a]+` → "a12" |
| `( )` | 标记分组（在替换文本中以 `\1`–`\9` 引用） | `(a)b` → "ab" |
| `\|` | 或 | `a\|b` → "ab" |
| `\d` `\D` | 数字/非数字 | `\d+` → "a12b" |
| `\w` `\W` | 单词字符/非单词字符 | `\w+` → "a b" |
| `\s` `\S` | 空白/非空白（不含换行） | `\s` → "a b" |
| `\t` `\n` `\r` `\f` `\v` | 制表符、LF、CR、换页符、垂直制表符 | |
| `\p` | CR/LF 换行 | `a\pb` → "a␍␊b" |

**UltraEdit 语法**

| 符号 | 含义 | 示例 |
| --- | --- | --- |
| `%` / `$` | 行首/行尾 | `%ab` → "abab"；`ab$` → "abab" |
| `?` | 任意字符（不含换行） | `a?c` → "abc a c" |
| `x*` | `x` 一次，后接任意多个字符 | `t*t` → "test"、"tea t…" |
| `x+` | `x` 一次或多次 | `te+st` → "teest" |
| `x++` | `x` 零次或多次 | `te++st` → "tst test" |
| `[ ]` / `[~ ]` | 字符集/排除字符集 | `[abc]+`；`[~a]` → "ab" |
| `^{A^}^{B^}` | A 或 B | `^{John^}^{Tom^}` → "John"、"Tom" |
| `^(…^)` | 标记分组（在替换文本中以 `^1`–`^9` 引用） | `^(a^)b^1` → "aba" |
| `^t` `^n` `^r` `^p` `^b` | 制表符、LF、CR、CRLF、换页符 | `^p` → "a␍␊b" |
| `^` | 转义下一个字符 | `^$` 表示字面 `$`；`^^` 表示字面 `^` |

**Perl 语法**（功能最完整：环视 `(?= )`、`(?! )`、`(?<= )`、`(?<! )`，惰性量词 `*?` `+?` `??`，`{n}` `{n,}` `{n,m}`，非捕获分组 `(?: )`，单词边界 `\b` `\B`，字符类 `\d \D \w \W \s \S`，转义 `\t \n \r`，或 `|`，分组 `( )`）。

**替换代码**（启用正则时生效；未启用时替换文本按字面使用）：

| 方言 | 分组引用 | 其他代码 |
| --- | --- | --- |
| UltraEdit | `^1` – `^9` | `^t` 制表符、`^p` CRLF、`^r` CR、`^n` LF、`^b` 换页符、`^^` 字面 `^` |
| Unix | `\1` – `\9` | `\t` 制表符、`\r\n` CRLF、`\r` CR、`\n` LF、`\f` 换页符 |
| Perl | `$1` – `$9`（后接字母时写作 `${1}x`） | `\t` 制表符、`\r\n` CRLF、`\r` CR、`\n` LF、`\f` 换页符 |

示例（摘自 UltraEdit 手册）：搜索 `^(h*o^) ^(f*s^)`，替换为 `^2 ^1`——"hello folks" 变为 "folks hello"。

### 8. macOS 原生集成
- 支持 Finder「打开方式」与将文件拖放到 Dock 图标上打开（包括含中日韩字符、空格与百分号编码的文件名）。应用运行时打开文件，会在同一个应用中新增标签页。
- 从系统菜单或 Dock 退出时，同样会先询问未保存的修改。
- 快捷键遵循 macOS 惯例（⌘W、⌘Q、⌘⇧S、⌘⌥F、Control+Tab 等）；⌘H、⌘M 与 ⌘Tab 保留给系统。

---

## 🏗️ 项目结构

```text
MadEdit/
├── Cargo.toml / Cargo.lock
├── Makefile                # 开发、打包与发布说明相关命令
├── ChangeLog.md            # 更新日志；GitHub Release 说明取自对应版本的章节
├── build.rs                # 将图标嵌入 Windows 可执行文件
├── .github/workflows/release.yml  # 标签发布：Linux、AppImage、macOS DMG、Windows
├── assets/                 # 应用图标、工具栏图标（取自原版）、拼写字典
├── scripts/
│   ├── make_appbundle.sh   # 生成 macOS MadEdit.app
│   ├── make_dmg.sh         # 生成 macOS DMG
│   ├── install_macos.sh    # 构建并安装 MadEdit.app 到 /Applications
│   ├── test_macos_bundle.sh / test_macos_runtime.py  # macOS 打包与原生运行回归测试
│   ├── make_linux_dist.sh  # 生成 Linux 发布压缩包（x86_64 / aarch64）
│   ├── make_appimage.sh    # 生成 Linux AppImage（x86_64 / aarch64）
│   ├── install_linux.sh    # 构建并安装到 ~/.local
│   ├── make_windows_dist.ps1 # 生成 Windows 发布压缩包（x86_64 / aarch64）
│   └── changelog_notes.sh  # 从 ChangeLog.md 提取指定版本的发布说明
├── src/
│   ├── main.rs             # 入口：解析命令行、创建窗口、启动 eframe
│   ├── macos.rs            # macOS Finder/Dock 打开文件与退出事件桥接
│   ├── app/                # egui 界面层（菜单、工具栏、自绘编辑器、十六进制视图、Markdown 预览、对话框、命令表）
│   └── core/               # 与界面无关的核心逻辑（文档、编码、Piece Table、搜索、语法、设置）
├── vendor/accesskit_macos/ # 移植了 Touch Bar 退出崩溃修复的 AccessKit（见 vendor/README.md）
├── docs/                   # 架构决策记录 (ADR)、领域文档、功能与范围分析，以及 macOS 验证记录
├── GLOSSARY.md             # 项目领域术语表
└── AGENTS.md               # AI 协作与开发指南
```

---

## 🚀 构建与运行

### 环境要求
- **Rust 工具链**：Rust `1.99` 或更高版本（Markdown 预览中用于渲染数学公式的 latex-rust 所需的最低版本）
- **Rustfmt**：从源码构建时需要（若未安装，可运行 `rustup component add rustfmt`）
- 支持平台：**Windows**、**macOS**、**Linux**

### 开发与测试命令

```bash
make fmt-check         # cargo fmt --check
make check             # cargo check
make test              # 单元测试与 egui_kittest 界面交互测试
make run               # 运行开发版
make build             # 优化的正式版构建（cargo build --release --locked）
```

`make help` 会列出所有目标。`make build`、`make run` 与打包脚本在从源码编译前会先检查代码格式。若直接使用 Cargo 构建，请先运行 `cargo fmt --check`。`cargo check` 和 `cargo test` 也可以直接运行。

核心/界面的针对性测试、经过审阅的离屏截图基准（`make test-visual`）、需显式运行的 1 GiB
回归测试（`make test-large`），以及可重现的性能报告与基准比较（`make bench`），
请参阅[本地测试说明](docs/testing.md)。

构建完成后，独立可执行文件位于 `target/release/MadEdit`（Windows 上为 `target/release/MadEdit.exe`）。

### 在 macOS 上构建

macOS 上的 GUI 程序必须放在 `.app` 包中，才能正确显示 Dock 图标与菜单栏名称，并与系统交互。

1. 安装 Xcode Command Line Tools（提供 `sips`、`iconutil` 与 `codesign`）：
   ```bash
   xcode-select --install
   ```
2. 构建应用与 DMG：
   ```bash
   make dist-macos
   ```
   这等同于先运行 `./scripts/make_appbundle.sh`，再运行 `./scripts/make_dmg.sh`。
3. 产物为 `dist/MadEdit.app`（已包含图标与拼写字典，并经过 ad-hoc 签名）与 `dist/MadEdit-<版本>-macOS-<架构>.dmg`。可直接打开，或拖进「应用程序」文件夹：
   ```bash
   open dist/MadEdit.app
   ```

脚本会按本机架构（Apple Silicon 或 Intel）构建，并支持自定义的 Cargo target-dir/build.target。
如果已有通用二进制文件（universal binary），可用 `MADEDIT_BIN=/path/to/MadEdit ./scripts/make_appbundle.sh` 打包。
应用中包含图标与字典；只有在打包、签名与验证全部成功后，才会替换旧版本。

要安装到 `/Applications`，请运行 `./scripts/install_macos.sh`；也可用
`DEST="$HOME/Applications/MadEdit.app" ./scripts/install_macos.sh` 指定其他位置。

支持 Finder「打开方式」、将文件拖放到 Dock 图标，以及
`open -a "$PWD/dist/MadEdit.app" file.txt`。若应用已在运行，文件会在新标签页中打开。
常用快捷键：⌘W 关闭标签页、⌘Q 退出（有未保存的修改时会先询问）、⌘⇧S 另存为、⌘⌥F 替换、
⌘/ 注释、Control+Tab 切换标签页；Option+方向键按词移动，⌘+方向键跳到行首/行尾或文档开头/结尾。
⌘H、⌘M 与 ⌘Tab 保留给系统。

macOS 打包回归测试：`./scripts/test_macos_bundle.sh`（不会覆盖已安装的应用）。
在已登录的 macOS 桌面上，`python3 scripts/test_macos_runtime.py` 会多次启动真实的应用，
验证文本/二进制文档的渲染与正常退出，并将截图与日志保存在 `dist/validation/runtime/`。
验证所用的平台、结果与范围请参阅 [macOS 移植验证](docs/macos-validation.md)。
设置默认保存在 `~/Library/Application Support/MadEdit/settings.json`；可设置环境变量
`MADEDIT_CONFIG_DIR` 以使用独立的设置目录。`--screenshot out.png` 使用默认设置并自动退出，
不会读写日常使用的会话，适合用于原生窗口验证。

> 由于应用未经 Apple 公证，下载的副本首次打开时可能会被 Gatekeeper 阻止。
> 请在 Finder 中右键点击并选择「打开」，或运行 `xattr -cr MadEdit.app` 移除隔离属性。

### 下载

正式发布的构建在 [Releases](https://github.com/tenyi/MadEdit/releases) 页面。文件名中的 `<版本>` 与 `Cargo.toml` 中的 `version` 相同。

| 平台 | 文件名 |
| :--- | :--- |
| Linux x86_64 | `MadEdit-<版本>-linux-x86_64.tar.gz` |
| Linux ARM | `MadEdit-<版本>-linux-aarch64.tar.gz` |
| Linux AppImage x86_64 | `MadEdit-<版本>-linux-x86_64.AppImage` |
| Linux AppImage ARM | `MadEdit-<版本>-linux-aarch64.AppImage` |
| macOS Apple Silicon | `MadEdit-<版本>-macOS-arm64.dmg` |
| macOS Intel | `MadEdit-<版本>-macOS-x86_64.dmg` |
| Windows x64 | `MadEdit-<版本>-windows-x86_64.zip` |
| Windows ARM | `MadEdit-<版本>-windows-aarch64.zip` |

每个发布文件旁都有对应的 `.sha256`。Linux 压缩包解压后可运行 `./MadEdit`，或运行 `./install.sh` 安装到 `~/.local`。AppImage 加上可执行权限后即可直接运行，系统需要有 Vulkan 或 OpenGL 驱动。Windows 版解压后运行 `MadEdit.exe`。macOS 版打开 DMG，将 `MadEdit.app` 拖进「应用程序」。

**每个平台都有两种版本。** 上表中的文件是不含任何格式化工具的纯净版。每个文件另有带 `-dprint` 后缀的版本（例如 `MadEdit-<版本>-macOS-arm64-dprint.dmg`、`MadEdit-<版本>-linux-x86_64-dprint.AppImage`、`MadEdit-<版本>-windows-x86_64-dprint.zip`），额外捆绑了固定版本的 dprint CLI 与 Wasm 插件，支持 C/C++（clang-format）、JavaScript/TypeScript、JSON/JSONC、CSS/SCSS、HTML/XML/SVG/Vue/Svelte、YAML、Markdown、TOML、GraphQL、SQL、Dockerfile、Shell、Python、Go、PHP、Lua 与 C#，因此「工具 > dprint 格式化」可离线使用。纯净版在 `PATH` 中找到 `dprint` 可执行文件时同样提供此命令；不支持的扩展名会显示提示并拒绝格式化。若要在本地打包，可在任意 `make dist-*` 目标中加上 `MADEDIT_WITH_FORMATTER=1`（Windows 脚本使用 `-WithFormatter`）；`make formatters` 会将固定版本的 dprint 下载到 `target/formatters`，需要时也会自动运行。

### 为 Windows 打包

在 Windows 上（x64 或 ARM，按本机架构命名）：

```powershell
make dist-windows
```

或：

```powershell
powershell -ExecutionPolicy Bypass -File .\scripts\make_windows_dist.ps1
powershell -ExecutionPolicy Bypass -File .\scripts\make_windows_dist.ps1 -Arch aarch64
```

### 为 Linux 打包

使用 [cargo-zigbuild](https://github.com/rust-cross/cargo-zigbuild) 将 glibc 固定为 2.28，使同一个可执行文件也能在较旧的发行版（如 Ubuntu 20.04）上运行：

```bash
cargo install cargo-zigbuild
# 安装 zig 0.16（通过系统包管理器，或 uv tool install ziglang）
make dist-linux       # tar.gz，本机架构
make dist-appimage    # AppImage，并同时生成 tar.gz
make dist-linux ARCH=aarch64
make dist-appimage ARCH=x86_64
```

`./scripts/make_linux_dist.sh [输出目录] [架构]` 与 `./scripts/make_appimage.sh` 是这两个目标底层调用的脚本。架构为 `x86_64` 或 `aarch64`。

### 发布流程

更改记录在 [ChangeLog.md](ChangeLog.md) 中。推送版本标签后，[`.github/workflows/release.yml`](.github/workflows/release.yml) 会构建上表中的所有文件，并将该版本的章节原文用作 GitHub Release 说明。含连字符的标签（如 `v0.6.0-rc.1`）会标记为预发布版本。

1. 在 `ChangeLog.md` 中，将 `## [Unreleased]` 下的条目移到新章节，标题格式为 `## [x.y.z] - YYYY-MM-DD`。该章节不能为空。
2. 将 `Cargo.toml` 中的 `version` 设为相同的 `x.y.z`，并更新 `Cargo.lock`（`cargo check` 会重写锁文件）。
3. 确认发布说明可以单独提取（将 `0.6.0` 替换为本次发布的版本）：
   ```bash
   make release-notes VERSION=0.6.0
   ```
4. 提交、打标签并推送：
   ```bash
   git tag v0.6.0
   git push origin main
   git push origin v0.6.0
   ```
   标签版本必须与 `Cargo.toml` 一致（`0.6.0` 对应 `v0.6.0`）。若不一致，或 ChangeLog 中没有该章节，工作流会在打包前停止。
5. Actions 完成后，Release 页面会列出 Linux（x64 / ARM 的 tar.gz 与 AppImage）、macOS DMG（Apple Silicon 与 Intel）与 Windows zip（x64 / ARM），每种都有纯净版与 `-dprint` 版，发布说明即为 ChangeLog 中的对应章节。

如只想试运行打包而不创建 Release，可在 GitHub Actions 页面手动运行 Release 工作流。产物会保留在该次运行的 artifacts 中，不会发布。

---

## 🛠️ 技术栈

| 领域 | Crate / 技术 | 用途 |
| :--- | :--- | :--- |
| **GUI 框架** | [`eframe` / `egui`](https://github.com/emilk/egui) (`v0.37`) | 即时模式 GUI、自绘编辑器与十六进制视图、输入法事件 |
| **系统字体** | [`fontique`](https://crates.io/crates/fontique) | 枚举并加载系统字体 |
| **Markdown 预览** | [`egui_commonmark`](https://crates.io/crates/egui_commonmark) | 在应用内渲染 Markdown |
| **Mermaid 图表** | [`fermaid`](https://github.com/tenyi/fermaid) + [`resvg`](https://crates.io/crates/resvg) | 自研纯 Rust Mermaid 引擎，支持所有 Mermaid 图表类型，转换为 SVG 后栅格化 |
| **数学公式** | [`latex-rust`](https://crates.io/crates/latex-rust) | 纯 Rust 的 LaTeX 数学公式排版，输出 SVG（内置 STIX Two Math 字体），与图表一样栅格化 |
| **macOS 集成** | [`objc2`](https://crates.io/crates/objc2) | Finder/Dock 打开文件与退出事件 |
| **字符编码** | [`encoding_rs`](https://crates.io/crates/encoding_rs) | 多编码转换与无损校验 |
| **语法高亮** | [`syntect`](https://crates.io/crates/syntect) | Sublime Text 语法定义与主题 |
| **正则表达式** | [`regex`](https://crates.io/crates/regex) | 正则搜索与分组替换 |
| **拼写检查** | [`spellbook`](https://crates.io/crates/spellbook) | 基于 Hunspell 字典的拼写检查 |
| **系统对话框** | [`rfd`](https://crates.io/crates/rfd) | 原生的打开与保存文件对话框 |
| **剪贴板** | [`arboard`](https://crates.io/crates/arboard) | 跨平台系统剪贴板 |

---

## 🌐 文档语言

- [English](README.md)（主要版本）
- [繁體中文](README_zh-TW.md)
- [简体中文](README_zh-CN.md)

`README.md` 是内容基准。它有变动时，须在同一次提交中同步更新所有翻译版 README。

---

## 🙏 致谢

感谢原版 **MadEdit** 的作者 Alston Chen、**MadEdit-Mod** 的维护者 Minggang Li，以及所有贡献者。本项目的图标、工具栏图标、简繁对照表与拼写字典均取自原版。PowerShell 语法高亮使用 MIT 许可的 [PowerShell package for Sublime Text](https://github.com/SublimeText/PowerShell)。没有他们多年的付出，就没有这个重制版。

---

## 📄 许可证

本项目采用与原版开源精神一致的自由开源许可证，欢迎提交 Issue 与 Pull Request！
