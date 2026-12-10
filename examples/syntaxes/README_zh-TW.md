[English](README.md) | **繁體中文**

# 自訂語法範例

MadEdit 只內建多數使用者需要的語言高亮。其他語言不必重新編譯程式：把 Sublime Text 的
`.sublime-syntax` 檔放進 MadEdit 設定目錄下的 `syntaxes` 資料夾即可。本資料夾提供可直接使用的
舊式微軟語言範例，這些語法**沒有內建**在 MadEdit 中：

| 檔案 | 語言 | 副檔名 |
| --- | --- | --- |
| [`VisualBasic.sublime-syntax`](VisualBasic.sublime-syntax) | Visual Basic 6、VBA、VBScript、VB.NET | `.bas` `.frm` `.cls` `.ctl` `.dob` `.pag` `.dsr` `.vba` `.vbs` `.vb` |
| [`ASPNET.sublime-syntax`](ASPNET.sublime-syntax) | ASP.NET Web Forms 網頁（HTML 內嵌 C# 或 VB） | `.aspx` `.ascx` `.master` `.asax` |

[`samples/`](samples/) 內有幾個小檔案，可用來確認效果。傳統 ASP（`.asp`）本來就有內建支援。

## 安裝

1. 找到設定目錄：**「說明 > 關於」**會顯示 `settings.json` 的路徑。預設位置如下：

   | 平台 | 目錄 |
   | --- | --- |
   | Windows | `%APPDATA%\MadEdit\` |
   | macOS | `~/Library/Application Support/MadEdit/` |
   | Linux | `~/.config/MadEdit/`（或 `$XDG_CONFIG_HOME/MadEdit/`） |

   若設定了環境變數 `MADEDIT_CONFIG_DIR`，則改用該目錄。
2. 在 `settings.json` 旁建立 `syntaxes` 資料夾，把需要的 `.sublime-syntax` 檔複製進去。可以放在子資料夾，
   符號連結會被略過。`ASPNET.sublime-syntax` 請和 `VisualBasic.sublime-syntax` 一起安裝，否則用 VB
   寫的網頁，伺服器端程式碼不會上色。
3. 重新啟動 MadEdit。語法檔只在啟動時讀取一次。
4. 開啟 `samples/Form1.frm` 之類的檔案，狀態列會顯示語法名稱（`Visual Basic`、`HTML (ASP.NET)`）。
   也可以從**「檢視 > 語法類型」**子選單，把它套用到任何已開啟的檔案。

要移除時，刪除該檔案後重新啟動 MadEdit 即可。

Linux／macOS 範例：

```bash
mkdir -p ~/.config/MadEdit/syntaxes
cp examples/syntaxes/*.sublime-syntax ~/.config/MadEdit/syntaxes/
```

Windows PowerShell 範例：

```powershell
New-Item -ItemType Directory -Force "$env:APPDATA\MadEdit\syntaxes"
Copy-Item examples\syntaxes\*.sublime-syntax "$env:APPDATA\MadEdit\syntaxes\"
```

## 範例會標示的內容

**Visual Basic**

- 不分大小寫的關鍵字、`'` 與 `Rem` 註解、含 `""` 跳脫的字串、`#1/1/2000#` 日期、`&HFF`、`&O17`、
  `10&` 等數字寫法、續行符號 ` _`，以及 `#If`／`#Const` 前置處理指令。
- `Sub`、`Function`、`Property Get/Let/Set`、`Class`、`Type`、`Enum` 宣告的名稱，常用內建函式
  （`Left$`、`MsgBox`、`CreateObject`…）與 `vbXxx` 常數。
- VB6 `.frm`、`.ctl`、`.cls` 的檔頭：`VERSION`、`Begin VB.Form Form1`、`BeginProperty`、
  `Attribute VB_Name`。

**HTML (ASP.NET)**

- 網頁本體是 HTML，沿用 MadEdit 內建的 HTML、CSS、JavaScript 規則。
- `<%@ Page … %>` 指令、`<%-- 伺服器註解 --%>`，以及 `<% %>`、`<%= %>`、`<%: %>`、`<%# %>`、
  `<%$ %>` 程式區塊；寫在屬性值裡的也可以。
- `<script runat="server">` 的內容視為伺服器端程式碼，其他 `<script>` 仍是 JavaScript。
- 伺服器端程式碼預設為 C#；若網頁第一個非空白行是含 `Language="VB"` 的指令，則改用 Visual Basic。

## 已知限制

- **`.cls` 會以 Visual Basic 開啟。** 自訂語法優先於內建語法，而 `.cls` 也是 LaTeX 的類別檔。
  若你會編輯 LaTeX 類別檔，請把 `VisualBasic.sublime-syntax` 中 `file_extensions` 的 `cls` 刪掉。
- **用 C# 還是 VB 只看第一個非空白行。** 語法高亮是逐行處理的，寫在後面的 `Language="VB"` 指令不會被看到。
- 沒有包含 `.ashx` 與 `.asmx`：這兩種檔案在指令之後全是 C#／VB 程式碼，不是 HTML。
- 這是實用取向的高亮，不是完整文法。例如 VB6 註解若以 ` _` 結尾會延續到下一行，但這裡只有第一行會顯示為註解。

## 自己撰寫

語法檔是 YAML 格式：包含名稱、它負責的副檔名，以及由正規表示式規則組成的 context。最小範例：

```yaml
%YAML 1.2
---
name: My Language            # 顯示在狀態列與「檢視 > 語法類型」
scope: source.mylang         # 最上層 scope；其他語法可用 scope:source.mylang 內嵌它
file_extensions: [myl]       # 不含句點；也可寫完整檔名，例如 Makefile
first_line_match: '^#!.*\bmylang\b'   # 選用：依第一行辨識沒有已知副檔名的檔案

contexts:
  main:                      # 每個語法都從 main 開始
    - match: '(?i)\b(if|else|end)\b'  # (?i) 表示不分大小寫
      scope: keyword.control.mylang
    - match: '"'
      scope: punctuation.definition.string.begin.mylang
      push: string           # 進入另一個 context……
  string:
    - meta_scope: string.quoted.double.mylang
    - match: '"'
      scope: punctuation.definition.string.end.mylang
      pop: true              # ……再離開
```

撰寫要點：

- **顏色由 scope 名稱決定**，不是寫在語法檔裡。請使用通用名稱（`comment`、`string`、
  `constant.numeric`、`keyword`、`storage.type`、`entity.name.function`、`support.function`…），
  這樣 MadEdit 的每個主題都會替它上色。最後一段（`.mylang`）只用來標示語言。
- **規則一次只比對一行。** 跨行的結構要 `push` 進一個 context，到結尾時再 `pop`，如上面的 `string`。
- **順序很重要。** 在同一個位置，先列出的規則優先；請把較明確的規則（宣告、指令）放在一般關鍵字清單之前。
- **內嵌其他語言：** `embed: scope:source.cs` 搭配 `escape` 樣式，會用另一個語法處理內容，直到 escape
  符合為止；`push: scope:text.html.basic` 搭配 `with_prototype`，則可沿用整個語法並注入自己的規則。
  `ASPNET.sublime-syntax` 兩種都有示範。
- **正規表示式請用 YAML 單引號字串**，反斜線才會保持原樣；字串內的單引號寫成 `''`。
- **覆寫內建語言：** 自訂檔宣告的副檔名，會優先於該副檔名的內建語法。

MadEdit 使用 [syntect](https://github.com/trishume/syntect) 讀取這些檔案，支援 Sublime Text 3 的
傳統語法格式（[參考文件](https://www.sublimetext.com/docs/syntax.html)）。Sublime Text 4 新增的
`extends`、`branch_point`、`fail` 等功能不支援。

## 疑難排解

- **重新啟動後仍沒有顏色：** 確認資料夾名稱是 `syntaxes` 且位於 `settings.json` 旁，副檔名是 `.sublime-syntax`。
- **有錯誤的檔案會被略過**，其他語法仍會正常載入。MadEdit 會把原因輸出到標準錯誤，開頭為
  `MadEdit: cannot load syntax`。在 Linux 與 macOS 上，從終端機啟動 MadEdit 即可看到（macOS 請執行
  `/Applications/MadEdit.app/Contents/MacOS/MadEdit`）。Windows 正式版沒有主控台，看不到這段訊息：
  若重新啟動後「檢視 > 語法類型」裡沒有該語法，就表示檔案沒有載入成功。請與這些範例比對，或在 Linux、macOS 上檢查。
- **規則比對到太多或太少：** 先用範例檔的一行測試正規表示式，修改後重新啟動 MadEdit 重新載入語法。
