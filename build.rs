use std::path::PathBuf;

/// 建置腳本：於 Windows 平台將應用程式圖示（assets/madedit-icon.ico）嵌入 .exe 資源，
/// 讓檔案總管與工作列顯示專屬圖示；其他平台為空操作（no-op）。
fn main() {
    embed_windows_icon();
    // Non-Windows platforms do nothing.
    #[cfg(windows)]
    stage_pdfium_runtime();
}

/// 產生 Windows 資源檔（.rc）並交由 embed-resource 編譯嵌入執行檔。
///
/// 僅在目標平台為 Windows 時才執行；圖示嵌入失敗只發出警告而不中斷建置，
/// 以免缺少 RC.EXE / windres 的環境無法編譯專案。
fn embed_windows_icon() {
    // 非 Windows 平台直接略過（embed-resource 本身也會回報 NotWindows）
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let icon_src = manifest_dir.join("assets").join("madedit-icon.ico");
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let icon_dst = out_dir.join("madedit-icon.ico");
    let rc_path = out_dir.join("madedit.rc");

    println!("cargo:rerun-if-changed={}", icon_src.display());
    // 以平台原生路徑（PathBuf::join，相當於 C# Path.Combine）將圖示複製至 OUT_DIR，
    // 讓 .rc 內僅需寫純檔名 "madedit-icon.ico"，避免 C 前置處理器將路徑分隔符 `\` 當作跳脫字元（如 `\a`）
    std::fs::copy(&icon_src, &icon_dst).unwrap();
    std::fs::write(&rc_path, "1 ICON \"madedit-icon.ico\"\n").unwrap();

    // .manifest_optional()：圖示屬於裝飾性資源，缺失時不視為建置失敗
    if let Err(err) = embed_resource::compile(&rc_path, embed_resource::NONE).manifest_optional() {
        println!(
            "cargo:warning=無法嵌入 Windows 圖示資源（視窗圖示仍會正常顯示）: {:?}",
            err
        );
    }
}

/// Stage the pdfium runtime DLL next to the build output (target/<profile>/
/// pdfium.dll) on Windows so the freshly built executable finds it immediately.
/// A missing source DLL only warns — the build must not fail without it
/// (macOS/Linux users place their own pdfium library beside the executable).
#[cfg(windows)]
fn stage_pdfium_runtime() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let src = manifest_dir.join("vendor").join("pdfium.dll");
    println!("cargo:rerun-if-changed={}", src.display());
    // OUT_DIR = target/<profile>/build/<pkg>-<hash>/out (the hash level may be
    // absent in some Cargo versions/configs): walk up to the ancestor named
    // "build"; its parent is target/<profile>.
    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let profile_dir = out_dir
        .ancestors()
        .skip_while(|p| p.file_name().map(|n| n != "build").unwrap_or(true))
        .nth(1);
    let Some(profile_dir) = profile_dir else {
        println!(
            "cargo:warning=could not derive the target output directory; skipping pdfium.dll staging"
        );
        return;
    };
    if !src.exists() {
        println!(
            "cargo:warning=vendor/pdfium.dll is missing; place a pdfium.dll beside the executable yourself for the PDF preview",
        );
        return;
    }
    let dst = profile_dir.join("pdfium.dll");
    if std::fs::copy(&src, &dst).is_err() {
        println!(
            "cargo:warning=failed to copy pdfium.dll to {}",
            dst.display()
        );
        return;
    }
    // Sanity check: the staged copy must match the source file's size.
    let src_len = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(0);
    if std::fs::metadata(&dst)
        .map(|m| m.len() != src_len)
        .unwrap_or(true)
    {
        println!("cargo:warning=staged pdfium.dll size differs from the source file");
    }
}
