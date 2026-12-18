//! 收藏群組：把常用檔案分組存放，供側邊面板快速開啟（不屬於文件內容，單獨保存於設定檔）

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// 一個收藏項目：檔案路徑與可選的顯示名稱。
///
/// 重新命名只改變面板上顯示的文字，不會移動或改名磁碟上的檔案。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FavoriteItem {
    pub path: PathBuf,
    #[serde(default)]
    pub name: Option<String>,
}

impl FavoriteItem {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path: clean_path(path),
            name: None,
        }
    }

    /// 檔名；路徑結尾沒有檔名時退回完整路徑
    pub fn file_name(&self) -> String {
        self.path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| self.path.display().to_string())
    }

    /// 面板顯示的文字：自訂名稱優先；否則依「僅顯示名稱」顯示檔名或完整路徑
    pub fn label(&self, names_only: bool) -> String {
        if let Some(name) = self
            .name
            .as_deref()
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            return name.to_string();
        }
        if names_only {
            self.file_name()
        } else {
            self.path.display().to_string()
        }
    }

    /// 重新命名；空白名稱代表恢復預設顯示（檔名或路徑）
    pub fn rename(&mut self, name: &str) {
        let name = name.trim();
        self.name = (!name.is_empty()).then(|| name.to_string());
    }
}

/// 一個收藏群組：名稱、展開狀態與其中的檔案
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct FavoriteGroup {
    pub name: String,
    /// 面板中是否展開
    pub expanded: bool,
    pub items: Vec<FavoriteItem>,
}

/// Splits group member paths for the "open all with the external tool" action:
/// paths whose extension matches the comma/semicolon/space separated `exts`
/// list (case-insensitive, optional leading dot) go to the tool, the rest stay
/// in MadEdit. `exts` entries that are only whitespace are ignored.
pub fn split_external(paths: &[PathBuf], exts: &str) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let list: Vec<String> = exts
        .split([',', ';', ' '])
        .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
        .filter(|e| !e.is_empty())
        .collect();
    paths.iter().cloned().partition(|p| {
        p.extension().is_some_and(|e| {
            let e = e.to_string_lossy().to_ascii_lowercase();
            list.iter().any(|x| *x == e)
        })
    })
}

/// 外部工具組件家族：每個家族是一組「組件檔名 → 管轄副檔名」。路徑的檔名
/// 落在哪個家族，就按該家族的表把啟動檔名換成對應組件（同目錄）。
/// 目前支援 WPS（wps／et／wpp）與 MS Office（WinWord／Excel／PowerPnt）。
const COMPONENT_FAMILIES: &[&[(&str, &str)]] = &[
    &[
        ("et.exe", "xls xlsx xlsm csv"),
        ("wpp.exe", "ppt pptx pps ppsx"),
        ("wps.exe", "doc docx docm dot dotx pdf"),
    ],
    &[
        ("excel.exe", "xls xlsx xlsm csv"),
        ("powerpnt.exe", "ppt pptx pps ppsx"),
        ("winword.exe", "doc docx docm dot dotx"),
    ],
];

/// 是否為已知辦公軟體家族的組件（WPS 三組件或 MS Office 三組件）。
fn is_office_component(path: &Path) -> bool {
    path.file_name().is_some_and(|n| {
        let name = n.to_string_lossy().to_ascii_lowercase();
        COMPONENT_FAMILIES
            .iter()
            .any(|family| family.iter().any(|(component, _)| *component == name))
    })
}

/// 給定家族組件路徑與檔案副檔名，回傳該副檔名應使用的組件檔名。
/// 先由路徑檔名識別所屬家族，再在該家族的表裡查副檔名。
/// 不屬於任何家族（或家族不管轄此副檔名）回傳 None。
fn component_for_ext(path: &Path, ext: &str) -> Option<&'static str> {
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().to_ascii_lowercase())?;
    let family = COMPONENT_FAMILIES
        .iter()
        .find(|family| family.iter().any(|(component, _)| *component == name))?;
    let ext = ext.trim_start_matches('.').to_ascii_lowercase();
    family
        .iter()
        .find(|(_, exts)| exts.split(' ').any(|e| e.trim_start_matches('.') == ext))
        .map(|(component, _)| *component)
}

/// 是否為 WPS 三組件之一（wps.exe／et.exe／wpp.exe，不分大小寫）。
fn is_wps_component(path: &Path) -> bool {
    path.file_name()
        .map(|n| {
            matches!(
                n.to_string_lossy().to_ascii_lowercase().as_str(),
                "wps.exe" | "et.exe" | "wpp.exe"
            )
        })
        .unwrap_or(false)
}

/// 把辦公軟體家族的組件路徑（如 wps.exe／et.exe／WINWORD.EXE）換成 `ext`
/// 對應的組件（同目錄下換檔名）。配置的不是已知家族組件時原樣返回（通用
/// 外部工具不做替換）。
pub fn swap_wps_component(path: &Path, ext: &str) -> PathBuf {
    match component_for_ext(path, ext) {
        Some(component) => {
            // 目標組件與現有組件同名（僅大小寫不同）時保持原路徑不動，
            // 保留使用者配置（或原安裝）的大小寫風格。
            let same = path
                .file_name()
                .map(|n| n.to_string_lossy().to_ascii_lowercase() == component)
                .unwrap_or(false);
            if same {
                path.to_path_buf()
            } else {
                path.with_file_name(component)
            }
        }
        None => path.to_path_buf(),
    }
}

/// 把「設定的外部工具路徑」解析成 `ext` 實際要啟動的組件 exe。設定可以指向
/// 任意一層：組件 exe 本身、`office6` 目錄、版本目錄、甚至安裝根目錄的
/// `ksolaunch.exe`（版本目錄會隨升級變動，因此解析不到時再做整體掃描兜底）。
/// 通用外部工具（非 WPS 組件的 exe）原樣返回。解析不到回傳 None。
pub fn resolve_tool_exe(configured: &Path, ext: &str) -> Option<PathBuf> {
    if configured.is_file() {
        if is_wps_component(configured) {
            return Some(swap_wps_component(configured, ext));
        }
        if configured
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
        {
            // 通用工具（notepad.exe 等）：不做任何目錄推導。
            return Some(configured.to_path_buf());
        }
    }
    // 目錄或非組件檔案（如 ksolaunch.exe）：往上／往下找 office6\<組件>。
    let mut bases: Vec<PathBuf> = Vec::new();
    if configured.is_dir() {
        bases.push(configured.to_path_buf());
    } else if let Some(parent) = configured.parent() {
        bases.push(parent.to_path_buf());
        if let Some(grand) = parent.parent() {
            bases.push(grand.to_path_buf());
        }
    }
    for base in bases {
        let exe = swap_wps_component(&base.join("office6").join("wps.exe"), ext);
        if exe.exists() {
            return Some(exe);
        }
        let exe = swap_wps_component(&base.join("wps.exe"), ext);
        if exe.exists() {
            return Some(exe);
        }
    }
    // 最後兜底：整體掃描（涵蓋「配的是舊版路徑，WPS 已升級」的情況）。只在
    // 配置看起來確實指向 WPS（組件檔名，或路徑含 Kingsoft／WPS 字樣）時才做，
    // 一般無效路徑不掃描，避免測試等場景意外啟動真實程式。
    let lowered = configured.to_string_lossy().to_ascii_lowercase();
    if !(is_office_component(configured)
        || lowered.contains("kingsoft")
        || lowered.contains("wps")
        || lowered.contains("microsoft office")
        || lowered.contains("office16"))
    {
        return None;
    }
    find_wps_exe()
}

/// 自動尋找已安裝的 WPS（Windows）：掃描 Kingsoft 安裝根目錄（LocalAppData、
/// ProgramFiles、ProgramFiles(x86)）下各版本目錄的 `office6\wps.exe`，取版本
/// 目錄名最高的一個。找不到（未安裝或非 Windows）回傳 None。
pub fn find_wps_exe() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        let mut roots = Vec::new();
        if let Some(d) = std::env::var_os("LOCALAPPDATA") {
            roots.push(PathBuf::from(d).join("Kingsoft").join("WPS Office"));
        }
        if let Some(d) = std::env::var_os("ProgramFiles") {
            roots.push(PathBuf::from(d).join("Kingsoft").join("WPS Office"));
        }
        if let Some(d) = std::env::var_os("ProgramFiles(x86)") {
            roots.push(PathBuf::from(d).join("Kingsoft").join("WPS Office"));
        }
        let mut found: Vec<(String, PathBuf)> = Vec::new();
        for root in roots {
            let Ok(entries) = std::fs::read_dir(&root) else {
                continue;
            };
            for entry in entries.flatten() {
                let exe = entry.path().join("office6").join("wps.exe");
                if exe.exists()
                    && let Some(name) = entry.file_name().to_str()
                {
                    found.push((name.to_string(), exe));
                }
            }
        }
        found.sort_by(|a, b| a.0.cmp(&b.0));
        found.last().map(|(_, exe)| exe.clone())
    }
    #[cfg(not(windows))]
    None
}

/// 優雅關閉所有 WPS 組件（wps.exe／et.exe／wpp.exe）的可見頂層視窗：逐個送
/// WM_CLOSE（有未存檔修改時 WPS 會自己彈提示讓使用者決定，不強殺），然後在
/// `timeout` 內輪詢視窗是否全部消失。`timeout` 到了仍有視窗（例如未存檔提示
/// 在等使用者點擊）回傳 false，呼叫端應放棄本次批量開啟。非 Windows 平台
/// 恆為 true（本功能僅在 Windows 驗證）。
#[cfg(windows)]
pub fn close_office_windows(timeout: std::time::Duration) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::WM_CLOSE;

    post_close_to_office_windows();
    let deadline = std::time::Instant::now() + timeout;
    loop {
        if !has_visible_office_windows() {
            return true;
        }
        if std::time::Instant::now() >= deadline {
            return !has_visible_office_windows();
        }
        std::thread::sleep(std::time::Duration::from_millis(300));
        // 補送一輪：WPS 的次視窗（如歡迎頁）可能後到。
        post_close_to_office_windows();
        let _ = WM_CLOSE;
    }
}

/// 非 Windows 平台：無 WPS 視窗可關，直接視為完成。
#[cfg(not(windows))]
pub fn close_office_windows(_timeout: std::time::Duration) -> bool {
    true
}

/// 目前在跑的 WPS 組件行程 PID 清單（Toolhelp 行程快照）。
#[cfg(windows)]
fn office_window_pids() -> Vec<u32> {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };

    let names = ["wps.exe", "et.exe", "wpp.exe"];
    let mut pids = Vec::new();
    unsafe {
        let snapshot = match CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) {
            Ok(h) => h,
            Err(_) => return pids,
        };
        let mut entry = PROCESSENTRY32W {
            dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        if Process32FirstW(snapshot, &mut entry).is_ok() {
            loop {
                let len = entry
                    .szExeFile
                    .iter()
                    .position(|c| *c == 0)
                    .unwrap_or(entry.szExeFile.len());
                let name = String::from_utf16_lossy(&entry.szExeFile[..len]).to_ascii_lowercase();
                if names.contains(&name.as_str()) {
                    pids.push(entry.th32ProcessID);
                }
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }
        }
        let _ = CloseHandle(snapshot);
    }
    pids
}

/// 枚舉所有屬於 WPS 組件行程的可見頂層視窗。
#[cfg(windows)]
fn collect_office_windows(pids: &[u32]) -> Vec<windows::Win32::Foundation::HWND> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindowThreadProcessId, IsWindowVisible,
    };

    // 回呼在 EnumWindows 呼叫期間同步執行，指向本地清單的指標是安全的。
    let mut all: Vec<HWND> = Vec::new();
    unsafe extern "system" fn enum_proc(hwnd: HWND, lparam: LPARAM) -> windows::core::BOOL {
        let list = unsafe { &mut *(lparam.0 as *mut Vec<HWND>) };
        list.push(hwnd);
        windows::core::BOOL(1)
    }
    unsafe {
        let _ = EnumWindows(Some(enum_proc), LPARAM(&mut all as *mut Vec<HWND> as isize));
    }
    all.into_iter()
        .filter(|hwnd| unsafe {
            let mut pid = 0u32;
            let _ = GetWindowThreadProcessId(*hwnd, Some(&mut pid));
            pids.contains(&pid) && IsWindowVisible(*hwnd).as_bool()
        })
        .collect()
}

/// 對 WPS 組件的所有可見頂層視窗送 WM_CLOSE（優雅關閉）。
#[cfg(windows)]
fn post_close_to_office_windows() {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

    let pids = office_window_pids();
    for hwnd in collect_office_windows(&pids) {
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
}

/// 是否還有 WPS 組件的可見頂層視窗。
#[cfg(windows)]
fn has_visible_office_windows() -> bool {
    let pids = office_window_pids();
    !collect_office_windows(&pids).is_empty()
}

/// Windows 的 canonicalize 會加上 `\\?\` 前綴；收藏顯示與儲存時去掉，仍然指向同一個檔案。
/// UNC 路徑的 `\\?\UNC\server\share` 還原成 `\\server\share`。
/// 去除 Windows 的 verbatim 前綴（`\\?\`、`\\?\UNC\`）；cmd 等外部程式不認得這種路徑
pub(crate) fn clean_path(path: PathBuf) -> PathBuf {
    #[cfg(windows)]
    if let Some(s) = path.to_str() {
        if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
            return PathBuf::from(format!(r"\\{rest}"));
        }
        if let Some(rest) = s.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    path
}

/// 兩個路徑是否指向同一個檔案。檔案不存在或無法存取時退回字面比較。
pub(crate) fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(x), Ok(y)) => x == y,
        _ => a == b,
    }
}

impl FavoriteGroup {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            expanded: true,
            items: Vec::new(),
        }
    }

    pub fn contains(&self, path: &Path) -> bool {
        self.items.iter().any(|item| same_file(&item.path, path))
    }

    /// 加入檔案；已經在群組裡時不重複加入並回傳 false
    pub fn add(&mut self, path: PathBuf) -> bool {
        self.add_item(FavoriteItem::new(path))
    }

    pub fn add_item(&mut self, mut item: FavoriteItem) -> bool {
        item.path = clean_path(item.path);
        if self.contains(&item.path) {
            return false;
        }
        self.items.push(item);
        true
    }

    /// 移除指定項目；索引超出範圍時回傳 false
    pub fn remove(&mut self, index: usize) -> bool {
        if index < self.items.len() {
            self.items.remove(index);
            true
        } else {
            false
        }
    }

    /// 重新命名群組；名稱會去除前後空白
    pub fn rename(&mut self, name: &str) {
        self.name = name.trim().to_string();
    }
}

/// 跨群組移動一個收藏項目（面板拖動排序的資料層）：自訂顯示名跟著項目走，
/// 目標群組已含同一檔案時拒絕並回傳 false；`insertion` 為 `None` 時追加到末尾。
/// 來源群組用 `Vec::remove` 收合，不會留下空位。同群組內排序請用 [`reorder_item`]。
pub fn move_item_between_groups(
    source: &mut FavoriteGroup,
    index: usize,
    target: &mut FavoriteGroup,
    insertion: Option<usize>,
) -> bool {
    let Some(item) = source.items.get(index) else {
        return false;
    };
    if target.contains(&item.path) {
        return false;
    }
    let item = source.items.remove(index);
    let at = insertion.map_or(target.items.len(), |i| i.min(target.items.len()));
    target.items.insert(at, item);
    true
}

/// 群組內排序：把 `from` 位置的項目移動到插入點 `insertion`（懸停列索引 + 上半/下半），
/// 並做死區補償（`from` 與 `from + 1` 的插入點數學上就是原位，回傳 false 不動）。
pub fn reorder_item(group: &mut FavoriteGroup, from: usize, insertion: usize) -> bool {
    let n = group.items.len();
    if from >= n {
        return false;
    }
    let target = insertion.min(n);
    if target == from || target == from + 1 {
        return false;
    }
    let item = group.items.remove(from);
    let to = if from < target { target - 1 } else { target };
    group.items.insert(to, item);
    true
}

/// 群組排序：與 [`reorder_item`] 同一套死區補償，作用於設定檔的群組列表。
/// 換位成功時回傳被拖動群組的新索引。
pub fn reorder_group(
    groups: &mut Vec<FavoriteGroup>,
    from: usize,
    insertion: usize,
) -> Option<usize> {
    if from >= groups.len() {
        return None;
    }
    let target = insertion.min(groups.len());
    if target == from || target == from + 1 {
        return None;
    }
    let group = groups.remove(from);
    let to = if from < target { target - 1 } else { target };
    groups.insert(to, group);
    Some(to)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_split_external_matches_extensions_case_insensitively() {
        let paths = [
            PathBuf::from("/p/a.docx"),
            PathBuf::from("/p/B.XLSX"),
            PathBuf::from("/p/c.pdf"),
            PathBuf::from("/p/d.txt"),
            PathBuf::from("/p/noext"),
        ];
        let (tool, rest) = split_external(&paths, "docx, .xlsx; PDF ");
        assert_eq!(
            tool,
            vec![
                PathBuf::from("/p/a.docx"),
                PathBuf::from("/p/B.XLSX"),
                PathBuf::from("/p/c.pdf"),
            ]
        );
        assert_eq!(
            rest,
            vec![PathBuf::from("/p/d.txt"), PathBuf::from("/p/noext"),]
        );
        // 空白清單 → 全部留在 MadEdit。
        let (tool, rest) = split_external(&paths, "  ");
        assert!(tool.is_empty());
        assert_eq!(rest.len(), 5);
        // 清單裡的空白項（多餘分隔號）被忽略。
        let (tool, _) = split_external(&paths, ",docx,,");
        assert_eq!(tool.len(), 1);
        assert_eq!(tool[0], PathBuf::from("/p/a.docx"));
    }

    #[test]
    fn test_component_swap_covers_wps_and_ms_office_families() {
        let wps = PathBuf::from(r"C:\WPS\12.1.0.30321\office6\wps.exe");
        assert_eq!(
            swap_wps_component(&wps, "xlsx"),
            PathBuf::from(r"C:\WPS\12.1.0.30321\office6\et.exe")
        );
        assert_eq!(
            swap_wps_component(&wps, "pptx"),
            PathBuf::from(r"C:\WPS\12.1.0.30321\office6\wpp.exe")
        );
        assert_eq!(swap_wps_component(&wps, "doc"), wps);
        assert_eq!(swap_wps_component(&wps, "txt"), wps);
        // MS Office 家族：同一套「同目錄換組件」邏輯。
        let word = PathBuf::from(r"C:\Office\OFFICE16\WINWORD.EXE");
        assert_eq!(
            swap_wps_component(&word, "xlsx"),
            PathBuf::from(r"C:\Office\OFFICE16\excel.exe")
        );
        assert_eq!(
            swap_wps_component(&word, "PPTX"),
            PathBuf::from(r"C:\Office\OFFICE16\powerpnt.exe")
        );
        assert_eq!(swap_wps_component(&word, "doc"), word);
        assert_eq!(swap_wps_component(&word, "pdf"), word);
        // 非 WPS 組件路徑（通用外部工具）不做替換。
        let notepad = PathBuf::from(r"C:\Windows\notepad.exe");
        assert_eq!(swap_wps_component(&notepad, "xlsx"), notepad);
    }

    #[test]
    fn test_group_adds_each_file_once_and_keeps_the_original_name() {
        let mut group = FavoriteGroup::new("專案");
        assert!(group.add(PathBuf::from("/work/a.txt")));
        assert!(
            !group.add(PathBuf::from("/work/a.txt")),
            "同一個檔案不應重複加入"
        );
        assert!(group.add(PathBuf::from("/work/b.txt")));
        assert_eq!(group.items.len(), 2);
        assert_eq!(group.items[0].path, PathBuf::from("/work/a.txt"));
        assert!(group.remove(0));
        assert!(!group.remove(9));
        assert_eq!(group.items.len(), 1);
    }

    #[test]
    fn test_item_label_prefers_rename_then_file_name_or_full_path() {
        let mut item = FavoriteItem::new(PathBuf::from("/work/some/dir/a.txt"));
        assert_eq!(item.label(true), "a.txt");
        assert_eq!(item.label(false), "/work/some/dir/a.txt");
        item.rename("  報價單  ");
        assert_eq!(item.label(true), "報價單");
        assert_eq!(item.label(false), "報價單");
        // 空白名稱恢復預設顯示
        item.rename("   ");
        assert_eq!(item.name, None);
        assert_eq!(item.label(true), "a.txt");
    }

    #[test]
    fn test_group_serde_roundtrip_keeps_order_names_and_fold_state() {
        let mut group = FavoriteGroup::new("常用");
        group.add(PathBuf::from("/a.txt"));
        group.add(PathBuf::from("/b.txt"));
        group.items[1].rename("乙檔案");
        group.expanded = false;
        let text = serde_json::to_string(&group).unwrap();
        let back: FavoriteGroup = serde_json::from_str(&text).unwrap();
        assert_eq!(back, group);
        // 舊版資料沒有 name 或 expanded：使用預設值，不會讓整份設定失效
        let legacy: FavoriteGroup =
            serde_json::from_str(r#"{"name":"舊群組","items":[{"path":"/a.txt"}]}"#).unwrap();
        assert!(legacy.items[0].name.is_none());
        assert!(!legacy.expanded);
    }

    #[test]
    fn test_rename_trims_whitespace() {
        let mut group = FavoriteGroup::new(" 舊名稱 ");
        group.rename("  新名稱  ");
        assert_eq!(group.name, "新名稱");
    }

    #[test]
    fn test_group_dedupes_the_same_file_spelled_differently() {
        let dir =
            std::env::temp_dir().join(format!("madedit-favorites-same-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("a.txt");
        std::fs::write(&file, "a").unwrap();
        let mut group = FavoriteGroup::new("工作");
        assert!(group.add(file.clone()));
        std::fs::create_dir(dir.join("sub")).unwrap();
        let spelled = dir.join("sub").join("..").join("a.txt");
        assert!(!group.add(spelled), "同一個檔案的不同寫法不應重複加入");
        assert_eq!(group.items.len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(windows)]
    #[test]
    fn test_windows_verbatim_prefix_is_removed_from_favorite_paths() {
        assert_eq!(
            FavoriteItem::new(PathBuf::from(r"\\?\C:\work\a.txt")).path,
            PathBuf::from(r"C:\work\a.txt")
        );
        assert_eq!(
            FavoriteItem::new(PathBuf::from(r"\\?\UNC\server\share\a.txt")).path,
            PathBuf::from(r"\\server\share\a.txt")
        );
    }

    #[test]
    fn test_move_item_between_groups_keeps_name_and_refuses_duplicates() {
        let mut a = FavoriteGroup::new("甲");
        let mut b = FavoriteGroup::new("乙");
        a.add(PathBuf::from("/1.txt"));
        a.add(PathBuf::from("/2.txt"));
        b.add(PathBuf::from("/3.txt"));
        a.items[1].rename("乙檔案");

        // 跨組：插入到乙組開頭，自訂名稱跟著走
        assert!(move_item_between_groups(&mut a, 1, &mut b, Some(0)));
        assert_eq!(
            a.items.iter().map(|i| i.file_name()).collect::<Vec<_>>(),
            vec!["1.txt"]
        );
        assert_eq!(b.items[0].file_name(), "2.txt");
        assert_eq!(b.items[0].name.as_deref(), Some("乙檔案"));

        // 目標已含同一檔案 → 拒絕，來源不動（造一個兩組共有的路徑）
        let mut x = FavoriteGroup::new("丙");
        let mut y = FavoriteGroup::new("丁");
        x.add(PathBuf::from("/dup.txt"));
        y.add(PathBuf::from("/dup.txt"));
        assert!(!move_item_between_groups(&mut x, 0, &mut y, None));
        assert_eq!(x.items.len(), 1);
        assert_eq!(y.items.len(), 1);

        // insertion None → 追加到末尾
        assert!(move_item_between_groups(&mut a, 0, &mut b, None));
        assert_eq!(
            b.items.iter().map(|i| i.file_name()).collect::<Vec<_>>(),
            vec!["2.txt", "3.txt", "1.txt"]
        );
        assert_eq!(a.items.len(), 0);
    }

    #[test]
    fn test_reorder_helpers_skip_dead_zones_and_compensate_index() {
        let mut g = FavoriteGroup::new("組");
        for name in ["/1.txt", "/2.txt", "/3.txt", "/4.txt"] {
            g.add(PathBuf::from(name));
        }
        // 死區：插入點等於原位（頭頂/腳底）→ false 不動
        assert!(!reorder_item(&mut g, 1, 1));
        assert!(!reorder_item(&mut g, 1, 2));
        // 1 移到 4 之後（插入點 4）→ remove 後補償為 3
        assert!(reorder_item(&mut g, 1, 4));
        assert_eq!(
            g.items.iter().map(|i| i.file_name()).collect::<Vec<_>>(),
            vec!["1.txt", "3.txt", "4.txt", "2.txt"]
        );
        assert!(!reorder_item(&mut g, 9, 0), "索引超出範圍 → false");

        let mut groups = vec![
            FavoriteGroup::new("A"),
            FavoriteGroup::new("B"),
            FavoriteGroup::new("C"),
        ];
        // 死區
        assert_eq!(reorder_group(&mut groups, 0, 0), None);
        assert_eq!(reorder_group(&mut groups, 0, 1), None);
        // A 拖到 C 之後
        assert_eq!(reorder_group(&mut groups, 0, 3), Some(2));
        assert_eq!(
            groups.iter().map(|g| g.name.as_str()).collect::<Vec<_>>(),
            vec!["B", "C", "A"]
        );
        assert_eq!(reorder_group(&mut groups, 5, 0), None);
    }
}
