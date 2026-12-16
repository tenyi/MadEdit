# 產生 Windows 發行壓縮檔（MadEdit-<版本>-windows-<架構>.zip）。
#
# 用法：
#   powershell -ExecutionPolicy Bypass -File .\scripts\make_windows_dist.ps1 [輸出目錄]
#   powershell -ExecutionPolicy Bypass -File .\scripts\make_windows_dist.ps1 -Arch aarch64
#
# 架構為 x86_64 或 aarch64。省略時使用本機架構。
# 與本機不同的架構會以 cargo --target 交叉編譯（需已安裝對應的 MSVC 目標）。

param(
    [string]$OutDir = "",
    [string]$Arch = "",
    [switch]$WithFormatter
)

$ErrorActionPreference = "Stop"

$Root = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$CargoToml = Get-Content (Join-Path $Root "Cargo.toml") -Raw
if ($CargoToml -match 'version\s*=\s*"([^"]+)"') {
    $Version = $Matches[1]
} else {
    Write-Error "無法自 Cargo.toml 解析版本號"
    exit 1
}

if (-not $OutDir) {
    $OutDir = Join-Path $Root "dist"
}

if (-not (Test-Path $OutDir)) {
    New-Item -ItemType Directory -Path $OutDir | Out-Null
}

function Normalize-Arch([string]$Value) {
    switch ($Value.ToLower()) {
        "x86_64" { return "x86_64" }
        "amd64" { return "x86_64" }
        "x64" { return "x86_64" }
        "aarch64" { return "aarch64" }
        "arm64" { return "aarch64" }
        default {
            Write-Error "不支援的架構：$Value（請用 x86_64 或 aarch64）"
            exit 1
        }
    }
}

$HostArch = if ($env:PROCESSOR_ARCHITECTURE -eq "ARM64") { "aarch64" } else { "x86_64" }
if (-not $Arch) { $Arch = $HostArch }
$Arch = Normalize-Arch $Arch
$Target = if ($Arch -eq "aarch64") { "aarch64-pc-windows-msvc" } else { "x86_64-pc-windows-msvc" }

$AppName = "MadEdit"
$DistName = "$AppName-$Version-windows-$Arch"
# 「帶 DPRINT」版：檔名加 -dprint
if ($WithFormatter) { $DistName = "$DistName-dprint" }
$ZipFile = Join-Path $OutDir "$DistName.zip"
$StageDir = Join-Path $OutDir "staging-$DistName"

Push-Location $Root
try {
    cargo fmt --check
    if ($LASTEXITCODE -ne 0) {
        throw "Rust formatting check failed (exit code $LASTEXITCODE)."
    }
    Write-Host "==> 建置 Release 執行檔（$Arch）..."
    if ($Arch -eq $HostArch) {
        cargo build --release --locked
        $Bin = Join-Path $Root "target\release\$AppName.exe"
    } else {
        rustup target add $Target
        cargo build --release --locked --target $Target
        $Bin = Join-Path $Root "target\$Target\release\$AppName.exe"
    }
} finally {
    Pop-Location
}
if (-not (Test-Path $Bin)) {
    Write-Error "找不到執行檔：$Bin"
    exit 1
}

Write-Host "==> 準備打包目錄：$StageDir"
if (Test-Path $StageDir) {
    Remove-Item $StageDir -Recurse -Force
}
if (Test-Path $ZipFile) {
    Remove-Item $ZipFile -Force
}

New-Item -ItemType Directory -Path $StageDir | Out-Null
Copy-Item $Bin -Destination (Join-Path $StageDir "$AppName.exe")

# PDF 預覽的 pdfium 執行期：DLL 與兩份授權文件一起放進包（vendor/ 的檔案不入 git）。
$PdfiumDll = Join-Path $Root "vendor\pdfium.dll"
if (Test-Path $PdfiumDll) {
    Write-Host "==> 附帶 pdfium 執行期..."
    Copy-Item $PdfiumDll -Destination $StageDir
    Copy-Item (Join-Path $Root "vendor\PDFIUM-LICENSE.txt"), (Join-Path $Root "vendor\PDFIUM-BINARIES-LICENSE.txt") -Destination $StageDir
} else {
    Write-Warning "vendor\pdfium.dll 不存在：本包不含 PDF 預覽執行期，使用者需自行取得 pdfium.dll"
}

$DictSrc = Join-Path $Root "assets\dictionaries"
if (Test-Path $DictSrc) {
    Copy-Item $DictSrc -Destination (Join-Path $StageDir "dictionaries") -Recurse
}

$ThemeSrc = Join-Path $Root "assets\themes"
$ThemeNotices = Join-Path $StageDir "theme-notices"
New-Item -ItemType Directory -Path $ThemeNotices | Out-Null
Copy-Item (Join-Path $ThemeSrc "LICENSE*"), (Join-Path $ThemeSrc "README.md") -Destination $ThemeNotices

# 「帶 DPRINT」版：dprint 執行檔、dprint.json 與 plugins/ 放在 formatters\
if ($WithFormatter) {
    $FormatterSrc = if ($env:MADEDIT_FORMATTERS_DIR) { $env:MADEDIT_FORMATTERS_DIR } else { Join-Path $Root "target\formatters" }
    # fetch 是增量的：已驗證的檔案不會重抓，並會補齊 manifest 新增的插件、更新 dprint.json
    Write-Host "==> 同步固定版本 dprint 與插件..."
    & (Join-Path $PSScriptRoot "fetch_formatter.ps1") -OutDir $FormatterSrc -Target $Target
    if (-not (Test-Path (Join-Path $FormatterSrc "dprint.exe"))) {
        Write-Error "找不到 $FormatterSrc\dprint.exe，無法打包「帶 DPRINT」版"
        exit 1
    }
    Write-Host "==> 附帶 dprint 格式化工具..."
    Copy-Item $FormatterSrc -Destination (Join-Path $StageDir "formatters") -Recurse
}

Write-Host "==> 壓縮為 $ZipFile..."
Add-Type -AssemblyName System.IO.Compression.FileSystem
[System.IO.Compression.ZipFile]::CreateFromDirectory($StageDir, $ZipFile, [System.IO.Compression.CompressionLevel]::Optimal, $false)

Remove-Item $StageDir -Recurse -Force

$ZipItem = Get-Item $ZipFile
$Hash = (Get-FileHash $ZipFile -Algorithm SHA256).Hash.ToLower()
$ShaFile = "$ZipFile.sha256"
$Utf8 = New-Object System.Text.UTF8Encoding $false
[System.IO.File]::WriteAllText($ShaFile, "$Hash  $DistName.zip`n", $Utf8)
Write-Host "==> 打包完成！"
Write-Host "    檔案：$ZipFile"
Write-Host "    大小：$($ZipItem.Length) bytes"
Write-Host "    SHA256: $Hash"
