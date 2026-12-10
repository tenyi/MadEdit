**English** | [繁體中文](README_zh-TW.md)

# Custom syntax examples

MadEdit bundles highlighting only for languages most users need. Anyone can add
another language without rebuilding the app: drop a Sublime Text
`.sublime-syntax` file into the `syntaxes` folder of MadEdit's configuration
directory. This folder holds ready-to-use examples for legacy Microsoft
languages, which are **not bundled** with MadEdit:

| File | Language | Extensions |
| --- | --- | --- |
| [`VisualBasic.sublime-syntax`](VisualBasic.sublime-syntax) | Visual Basic 6, VBA, VBScript, VB.NET | `.bas` `.frm` `.cls` `.ctl` `.dob` `.pag` `.dsr` `.vba` `.vbs` `.vb` |
| [`ASPNET.sublime-syntax`](ASPNET.sublime-syntax) | ASP.NET Web Forms pages (HTML with embedded C# or VB) | `.aspx` `.ascx` `.master` `.asax` |

[`samples/`](samples/) contains small files for checking the result. Classic ASP
(`.asp`) is already supported out of the box.

## Install

1. Find the configuration directory: **Help > About** shows the path of
   `settings.json`. The defaults are:

   | Platform | Directory |
   | --- | --- |
   | Windows | `%APPDATA%\MadEdit\` |
   | macOS | `~/Library/Application Support/MadEdit/` |
   | Linux | `~/.config/MadEdit/` (or `$XDG_CONFIG_HOME/MadEdit/`) |

   When `MADEDIT_CONFIG_DIR` is set, that directory is used instead.
2. Create a `syntaxes` folder there, beside `settings.json`, and copy the
   `.sublime-syntax` files you want into it. Subfolders are fine; symbolic
   links are skipped. Install `VisualBasic.sublime-syntax` together with
   `ASPNET.sublime-syntax`, or pages written in VB lose their server-code colors.
3. Restart MadEdit. Syntax files are read once, at startup.
4. Open a file such as `samples/Form1.frm`. The status bar shows the syntax
   name (`Visual Basic`, `HTML (ASP.NET)`). You can also apply it to any open
   file from the **View > Syntax** submenu.

To uninstall, delete the file and restart MadEdit.

Linux/macOS example:

```bash
mkdir -p ~/.config/MadEdit/syntaxes
cp examples/syntaxes/*.sublime-syntax ~/.config/MadEdit/syntaxes/
```

Windows PowerShell example:

```powershell
New-Item -ItemType Directory -Force "$env:APPDATA\MadEdit\syntaxes"
Copy-Item examples\syntaxes\*.sublime-syntax "$env:APPDATA\MadEdit\syntaxes\"
```

## What the examples highlight

**Visual Basic**

- Keywords in any letter case, `'` and `Rem` comments, strings with `""`
  escapes, `#1/1/2000#` dates, `&HFF`, `&O17` and `10&` numbers, the ` _` line
  continuation and `#If`/`#Const` directives.
- Names declared by `Sub`, `Function`, `Property Get/Let/Set`, `Class`, `Type`
  and `Enum`, common built-in functions (`Left$`, `MsgBox`, `CreateObject`…)
  and `vbXxx` constants.
- The header of VB6 `.frm`, `.ctl` and `.cls` files: `VERSION`,
  `Begin VB.Form Form1`, `BeginProperty`, `Attribute VB_Name`.

**HTML (ASP.NET)**

- The page is HTML, using MadEdit's built-in HTML, CSS and JavaScript rules.
- `<%@ Page … %>` directives, `<%-- server comments --%>` and the code blocks
  `<% %>`, `<%= %>`, `<%: %>`, `<%# %>` and `<%$ %>`, also inside attribute
  values.
- `<script runat="server">` contents are server code; other `<script>` blocks
  stay JavaScript.
- Server code is C#, or Visual Basic when the first non-blank line of the page
  is a directive with `Language="VB"`.

## Known limits

- **`.cls` opens as Visual Basic.** Custom syntaxes take precedence over the
  bundled ones, and `.cls` is also a LaTeX class file. If you edit LaTeX
  classes, remove `cls` from `file_extensions` in `VisualBasic.sublime-syntax`.
- **C# or VB is decided by the first non-blank line.** Highlighting works line
  by line, so a `Language="VB"` directive further down the page is not seen.
- `.ashx` and `.asmx` files are not included: after their directive they are
  plain C#/VB, not HTML.
- These are practical highlighters, not full grammars. For example, a VB6
  comment that ends in ` _` continues on the next line, but only that first
  line is shown as a comment.

## Writing your own

A syntax file is YAML: a name, the file extensions it claims, and contexts of
regular-expression rules. A minimal example:

```yaml
%YAML 1.2
---
name: My Language            # shown in the status bar and View > Syntax
scope: source.mylang         # top scope; embedded by other syntaxes as scope:source.mylang
file_extensions: [myl]       # without the dot; a full file name such as Makefile also works
first_line_match: '^#!.*\bmylang\b'   # optional: detect files without a known extension

contexts:
  main:                      # every syntax starts in "main"
    - match: '(?i)\b(if|else|end)\b'  # (?i) = case-insensitive
      scope: keyword.control.mylang
    - match: '"'
      scope: punctuation.definition.string.begin.mylang
      push: string           # enter another context …
  string:
    - meta_scope: string.quoted.double.mylang
    - match: '"'
      scope: punctuation.definition.string.end.mylang
      pop: true              # … and leave it
```

Tips:

- **Colors come from scope names**, not from the syntax file. Use the common
  names (`comment`, `string`, `constant.numeric`, `keyword`, `storage.type`,
  `entity.name.function`, `support.function`…) so every MadEdit theme colors
  them. The last part (`.mylang`) only identifies the language.
- **Rules match one line at a time.** A construct spanning lines needs a
  `push`ed context that `pop`s at its end, as in `string` above.
- **Order matters.** At a given position, the rule listed first wins; put
  specific rules (declarations, directives) before general keyword lists.
- **Embedding other languages:** `embed: scope:source.cs` with an `escape`
  pattern runs another syntax until the escape matches;
  `push: scope:text.html.basic` with `with_prototype` reuses a whole syntax
  while injecting your own rules into it. `ASPNET.sublime-syntax` shows both.
- **Use single-quoted YAML strings** for regular expressions so backslashes
  stay literal; write a single quote inside them as `''`.
- **Overriding a bundled language:** a custom file that claims an extension
  wins over the bundled syntax for that extension.

MadEdit reads these files with [syntect](https://github.com/trishume/syntect),
which supports the classic Sublime Text 3 syntax format
([reference](https://www.sublimetext.com/docs/syntax.html)). Sublime Text 4
additions such as `extends`, `branch_point` and `fail` are not supported.

## Troubleshooting

- **No colors after a restart:** check the folder name (`syntaxes`, beside
  `settings.json`) and the file extension (`.sublime-syntax`).
- **A file with an error is skipped**, and the other syntaxes still load.
  MadEdit prints the reason, starting with `MadEdit: cannot load syntax`, to
  standard error. On Linux and macOS, start MadEdit from a terminal to see it
  (on macOS, run `/Applications/MadEdit.app/Contents/MacOS/MadEdit`). The
  Windows release build has no console, so the message is not shown there: if
  the syntax is missing from **View > Syntax** after a restart, the file did
  not load. Compare it with these examples, or check it on Linux or macOS.
- **A rule matches too much or too little:** test the regular expression on one
  line of a sample file, then restart MadEdit to reload the syntax.
