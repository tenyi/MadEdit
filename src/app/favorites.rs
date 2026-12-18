//! 左側「文件視圖」面板：頁籤 → 收藏樹與最近開啟的檔案。
//!
//! The panel is a thin view over `Settings::favorites`; every change is written to the settings
//! file at once, like the other View preferences. Only the 「列表」 tab exists for now; adding
//! another tab (for example the open files) means adding a `FileViewTab` variant, its label and
//! a drawing branch in `file_view_panel`.

use std::path::PathBuf;

use eframe::egui::{self, RichText};

use super::form;
use super::{App, menus};
use crate::core::favorites::{
    FavoriteGroup, move_item_between_groups, reorder_group, reorder_item,
};

/// Number of recently opened files listed under the favorites tree.
const RECENT_LIMIT: usize = 15;

/// Cap for "add the files in this folder": a folder such as node_modules must not turn into
/// thousands of favorites in one click.
const FOLDER_LIMIT: usize = 500;

pub(crate) const ROW_HEIGHT: f32 = 24.0;
pub(crate) const GROUP_INDENT: f32 = 12.0;
const ITEM_INDENT: f32 = 30.0;
const RECENT_ITEM_INDENT: f32 = 18.0;

/// 文件視圖的頁籤。新增頁籤時在這裡加一個變體，補上 `label` 與 `file_view_panel` 的繪製分支，
/// 並把它加進 `ALL` 即可。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum FileViewTab {
    List,
    Explorer,
}

impl FileViewTab {
    const ALL: [FileViewTab; 2] = [FileViewTab::List, FileViewTab::Explorer];

    fn label(self, app: &App) -> &'static str {
        match self {
            FileViewTab::List => app.t("view.tab_list", "歷史檔案"),
            FileViewTab::Explorer => app.t("view.tab_explorer", "資源管理器"),
        }
    }
}

/// What a rename dialog acts on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FavTarget {
    NewGroup,
    Group(usize),
    Item(usize, usize),
}

/// 歷史檔案面板正在拖動的條目。拖動跨多幀，狀態放在 `App`（會話級），松手才落位。
/// 索引在拖動期間不會失效：所有落庫都只發生在松手那一刻，松手即清空拖動狀態。
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum FavDrag {
    /// 拖某個群組（組排序）
    Group(usize),
    /// 拖群組內的檔案（組內排序／跨組）
    Item { group: usize, index: usize },
    /// 拖「最近存取」的一行（拖入群組，落地後從最近清單移除）
    Recent(PathBuf),
}

/// A panel interaction, applied after drawing so no settings borrow is held while the lists
/// are painted.
/// 外部工具背景啟動的類型化結果；狀態列文案在主執行緒收割時翻譯。
pub(super) enum ExtToolOutcome {
    /// 有檔案啟動外部程式失敗。
    SpawnFailed,
    /// 有檔案解析不到可用的外部程式（路徑無效且自動尋找失敗）。
    ResolveFailed,
    /// 先關閉外部程式視窗時超時（例如未存檔提示在等待使用者）。
    CloseTimeout,
    /// 全部啟動成功；附成功數量。
    Opened(usize),
}

enum FavAction {
    ToggleRoot,
    /// 展開／收起某群組（僅行首箭頭區觸發）
    ToggleGroup(usize),
    OpenGroup(usize),
    OpenFavorite(usize, usize),
    OpenRecent(PathBuf),
    /// Remove a file from the recent list (the file itself is untouched).
    RemoveRecent(PathBuf),
    NewGroup,
    RenameGroup(usize),
    DeleteGroup(usize),
    AddFiles(Option<usize>),
    AddFolder(Option<usize>),
    AddActive(Option<usize>),
    AddOpen(Option<usize>),
    RenameItem(usize, usize),
    DeleteItem(usize, usize),
    ToggleShowNames,
    ToggleRecent,
    /// 起拖／結束拖動（渲染中採集，渲染後統一寫回）
    SetDrag(Option<FavDrag>),
    /// 群組排序：把 `from` 群組移動到插入點 `insertion`（死區在資料層跳過）
    ReorderGroup {
        from: usize,
        insertion: usize,
    },
    /// 檔案在群組間移動（同群組即組內排序）；`insertion` 為 None 表示追加到末尾（落在群組標題行）
    MoveItem {
        from_group: usize,
        index: usize,
        to_group: usize,
        insertion: Option<usize>,
    },
    /// 「最近存取」的一行拖入群組；落地後從最近清單移除（該檔案也從「重新打開」選單消失）
    RecentToGroup {
        path: PathBuf,
        to_group: usize,
        insertion: Option<usize>,
    },
}

impl App {
    pub(super) fn file_view_panel(&mut self, ui: &mut egui::Ui) {
        let mut action = None;
        // The panel frame has no margins: the tab strip paints itself edge to edge, and the
        // content below is inset here, so the selected tab can merge into the list.
        let full = ui.max_rect();
        let visuals = ui.visuals().clone();
        ui.painter().rect_filled(full, 0, visuals.panel_fill);
        let strip =
            egui::Rect::from_min_size(full.min, egui::vec2(full.width(), form::TAB_STRIP_HEIGHT));
        ui.painter().rect_filled(strip, 0, form::tab_strip_bg(ui));

        let tab_rect = egui::Rect::from_min_max(
            egui::pos2(full.left() + 8.0, strip.top() + 2.0),
            egui::pos2(full.right() - 8.0, strip.bottom()),
        );
        let mut tab_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("file-view-tabs")
                .max_rect(tab_rect)
                .layout(egui::Layout::left_to_right(egui::Align::Center)),
        );
        tab_ui.spacing_mut().item_spacing.x = 0.0;
        let mut active_rect = None;
        for &tab in &FileViewTab::ALL {
            let selected = self.file_view_tab == tab;
            let item = form::flat_tab(
                &mut tab_ui,
                ("file-view-tab", tab as u8),
                tab.label(self),
                selected,
                visuals.panel_fill,
                None,
            );
            if item.body.clicked() {
                self.file_view_tab = tab;
            }
            if selected {
                active_rect = Some(item.rect);
            }
        }
        form::tab_strip_baseline(ui, strip, active_rect);

        let content = egui::Rect::from_min_max(
            egui::pos2(full.left() + 8.0, strip.bottom() + 2.0),
            egui::pos2(full.right() - 8.0, full.bottom() - 2.0),
        );
        let mut list_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("file-view-content")
                .max_rect(content)
                .layout(egui::Layout::top_down(egui::Align::LEFT)),
        );
        match self.file_view_tab {
            FileViewTab::List => self.file_view_list(&mut list_ui, &mut action),
            FileViewTab::Explorer => self.explorer_panel(&mut list_ui),
        }
        ui.advance_cursor_after_rect(full);
        if let Some(action) = action {
            self.apply_favorites_action(action);
        }
    }

    fn file_view_list(&mut self, ui: &mut egui::Ui, action: &mut Option<FavAction>) {
        let names_only = self.settings.favorites_show_names_only;
        // 當前使用中文件的路徑：收藏列表裡對應的項目行高亮顯示，方便對照正在編輯的檔案。
        let active_path = self.doc().path.clone();
        // 激活文件切換時，把包含它的群組自動展開；只在切換時觸發一次，手動收起不被搶。
        if let Some(p) = &active_path {
            if self.fav_active_expanded.as_ref() != Some(p) {
                for group in &mut self.settings.favorites {
                    if group
                        .items
                        .iter()
                        .any(|it| crate::core::favorites::same_file(&it.path, p))
                    {
                        group.expanded = true;
                    }
                }
                self.fav_active_expanded = Some(p.clone());
            }
        }
        let root_open = self.fav_root_open;
        let recent_open = self.settings.favorites_recent_expanded;
        // 渲染前快照拖動狀態；渲染中只採集落點，渲染後統一落位與清理。
        let drag = self.favorites_drag.clone();
        // 光標只在確認拖動中顯示四向箭頭（Windows 把 Grabbing 映射成四向移動箭頭）；
        // 懸停保持普通箭頭。拒絕行會在同一幀稍後覆蓋成禁止光標。
        if drag.is_some() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        let mut drop: Option<FavAction> = None;
        // 兩個方向都可捲動：內容以自然寬度排版，面板壓窄時長名稱撐開並出現橫向捲軸
        //（捲軸用 egui 預設 floating 樣式：滑鼠靠近區域才現形，靠上捲軸才加粗）。
        egui::ScrollArea::both().id_salt("file-view-list").auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 2.0;

            // 一級節點「收藏」；群組是它的子節點。
            let root = self.t("fav.title", "快速開啟");
            let root_w = group_row_natural_width(ui, &root, 0, 0.0, &RowIcon::Folder);
            let resp = group_row(ui, root, 0, root_open, false, 0.0, &RowIcon::Folder, Some(root_w), false, false);
            // 展開／收起只認行首箭頭區（MFC 樹控件分區語義）；行主體不切換。
            if clicked_arrow(ui, &resp, 0.0) {
                *action = Some(FavAction::ToggleRoot);
            }
            let resp = resp.on_hover_text(self.t("fav.root_hint", "收藏群組與檔案；在節點上按右鍵新增"));
            resp.context_menu(|ui| {
                ui.set_min_width(menus::SUBMENU_MIN_WIDTH);
                add_menu_items(ui, self, None, action);
                ui.separator();
                show_names_item(ui, self, action);
            });

            if root_open {
                if self.settings.favorites.is_empty() {
                    ui.add_space(4.0);
                    let hint = self.t("fav.empty", "還沒有收藏。在此按右鍵即可新增群組。");
                    ui.horizontal(|ui| {
                        ui.add_space(GROUP_INDENT + 6.0);
                        ui.add(egui::Label::new(RichText::new(hint).weak()).wrap());
                    });
                }
                for gi in 0..self.settings.favorites.len() {
                    let (name, expanded, count) = {
                        let group = &self.settings.favorites[gi];
                        (group.name.clone(), group.expanded, group.items.len())
                    };
                    let group_w = group_row_natural_width(ui, &name, count, GROUP_INDENT, &RowIcon::Folder);
                    // 群組行不畫選中高亮：項目行的激活高亮已足以定位文件所在群組，
                    // fav_selected 仍記錄選中群組供「新增…」等操作使用，只是不再著色。
                    let resp = group_row(ui, &name, count, expanded, false, GROUP_INDENT, &RowIcon::Folder, Some(group_w), true, false);
                    let rect = resp.rect;
                    // MFC 樹控件分區語義（與 MTT sidebar_panel/list.rs 一致）：雙擊整行只批量
                    // 開啟（獨立動作，不伴隨展開切換、不閃）；箭頭區單擊展開／收起；其餘單擊慣性。
                    if resp.double_clicked() {
                        *action = Some(FavAction::OpenGroup(gi));
                    } else if clicked_arrow(ui, &resp, GROUP_INDENT) {
                        *action = Some(FavAction::ToggleGroup(gi));
                    } else if resp.drag_started() {
                        *action = Some(FavAction::SetDrag(Some(FavDrag::Group(gi))));
                    }
                    // 拖動中的行淡藍著色；其他行成為落點時畫插入線／拒絕框。
                    match &drag {
                        Some(FavDrag::Group(from)) if *from == gi => drag_tint(ui, rect),
                        Some(FavDrag::Group(from)) if row_hit(ui, rect) => {
                            let after = drop_line(ui, rect, GROUP_INDENT, false);
                            drop = Some(FavAction::ReorderGroup { from: *from, insertion: gi + after as usize });
                        }
                        Some(FavDrag::Item { group, index }) if row_hit(ui, rect) => {
                            let refused = self.settings.favorites[gi].contains(&self.settings.favorites[*group].items[*index].path);
                            drop_frame(ui, rect, refused);
                            if !refused {
                                drop = Some(FavAction::MoveItem { from_group: *group, index: *index, to_group: gi, insertion: None });
                            }
                        }
                        Some(FavDrag::Recent(path)) if row_hit(ui, rect) => {
                            let refused = self.settings.favorites[gi].contains(path);
                            drop_frame(ui, rect, refused);
                            if !refused {
                                drop = Some(FavAction::RecentToGroup { path: path.clone(), to_group: gi, insertion: None });
                            }
                        }
                        _ => {}
                    }
                    let resp = resp.on_hover_text(self.t("fav.group_hint", "按兩下開啟群組中的所有檔案（取代目前開啟的分頁）"));
                    resp.context_menu(|ui| {
                        ui.set_min_width(menus::SUBMENU_MIN_WIDTH);
                        if ui.button(menus::check_label(false, self.t("fav.open_group", "開啟群組中的所有檔案（取代目前開啟的分頁）"))).clicked() {
                            *action = Some(FavAction::OpenGroup(gi));
                            ui.close();
                        }
                        ui.separator();
                        add_menu_items(ui, self, Some(gi), action);
                        ui.separator();
                        show_names_item(ui, self, action);
                        ui.separator();
                        if ui.button(menus::check_label(false, self.t("fav.rename_group", "重新命名群組…"))).clicked() {
                            *action = Some(FavAction::RenameGroup(gi));
                            ui.close();
                        }
                        if ui.button(menus::check_label(false, self.t("fav.delete_group", "刪除群組"))).clicked() {
                            *action = Some(FavAction::DeleteGroup(gi));
                            ui.close();
                        }
                    });

                    if expanded {
                        for ii in 0..count {
                            let (label, path) = {
                                let item = &self.settings.favorites[gi].items[ii];
                                (item.label(names_only), item.path.clone())
                            };
                            let remove_label = self.t("fav.remove_favorite", "移除此收藏");
                            let item_w = item_row_natural_width(ui, &label, ITEM_INDENT, true, &RowIcon::File);
                            let active_here = active_path.as_deref().is_some_and(|p| crate::core::favorites::same_file(p, &path));
                            let (resp, remove) = item_row(ui, &label, ITEM_INDENT, active_here, true, &remove_label, &RowIcon::File, Some(item_w), true);
                            let rect = resp.rect;
                            if resp.drag_started() {
                                *action = Some(FavAction::SetDrag(Some(FavDrag::Item { group: gi, index: ii })));
                            } else if resp.clicked() {
                                *action = Some(FavAction::OpenFavorite(gi, ii));
                            }
                            if matches!(&drag, Some(FavDrag::Item { group, index }) if *group == gi && *index == ii) {
                                drag_tint(ui, rect);
                            }
                            // 群組不能落在檔案行上（不是有效落點，不畫線）；檔案與最近行按位置插入。
                            match &drag {
                                Some(FavDrag::Group(_)) => {}
                                Some(FavDrag::Item { group, index }) if row_hit(ui, rect) => {
                                    let same = *group == gi;
                                    let refused = !same && self.settings.favorites[gi].contains(&self.settings.favorites[*group].items[*index].path);
                                    let after = drop_line(ui, rect, ITEM_INDENT, refused);
                                    if !refused {
                                        drop = Some(FavAction::MoveItem { from_group: *group, index: *index, to_group: gi, insertion: Some(ii + after as usize) });
                                    }
                                }
                                Some(FavDrag::Recent(path)) if row_hit(ui, rect) => {
                                    let refused = self.settings.favorites[gi].contains(path);
                                    let after = drop_line(ui, rect, ITEM_INDENT, refused);
                                    if !refused {
                                        drop = Some(FavAction::RecentToGroup { path: path.clone(), to_group: gi, insertion: Some(ii + after as usize) });
                                    }
                                }
                                _ => {}
                            }
                            let resp = resp.on_hover_text(path.display().to_string());
                            // 懸停在列尾的紅色「×」：只把這一項從收藏移除，不刪除檔案。
                            if remove.is_some_and(|c| c.clicked()) {
                                *action = Some(FavAction::DeleteItem(gi, ii));
                            }
                            resp.context_menu(|ui| {
                                ui.set_min_width(menus::SUBMENU_MIN_WIDTH);
                                if ui.button(menus::check_label(false, self.t("fav.open", "開啟"))).clicked() {
                                    *action = Some(FavAction::OpenFavorite(gi, ii));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button(menus::check_label(false, self.t("fav.rename_item", "重新命名檔案…"))).clicked() {
                                    *action = Some(FavAction::RenameItem(gi, ii));
                                    ui.close();
                                }
                                if ui.button(menus::check_label(false, self.t("fav.delete_item", "刪除選定項目"))).clicked() {
                                    *action = Some(FavAction::DeleteItem(gi, ii));
                                    ui.close();
                                }
                            });
                        }
                    }
                }
            }

            // 最近開啟的檔案是與「收藏」並列的另一個一級節點。
            ui.add_space(10.0);
            let recent_len = self.settings.recent_files.len();
            let recent_w = group_row_natural_width(ui, self.t("fav.recent", "最近存取"), recent_len, 0.0, &RowIcon::Folder);
            let resp = group_row(ui, self.t("fav.recent", "最近存取"), recent_len, recent_open, false, 0.0, &RowIcon::Folder, Some(recent_w), false, false);
            // 展開／收起只認行首箭頭區（與快速開啟根、群組一致）。
            if clicked_arrow(ui, &resp, 0.0) {
                *action = Some(FavAction::ToggleRecent);
            }
            if recent_open {
                if recent_len == 0 {
                    ui.add_space(4.0);
                    ui.horizontal(|ui| {
                        ui.add_space(RECENT_ITEM_INDENT);
                        ui.add(egui::Label::new(RichText::new(self.t("fav.none", "（無）")).weak()).wrap());
                    });
                }
                for path in self.settings.recent_files.iter().take(RECENT_LIMIT) {
                    let label = if names_only {
                        path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| path.display().to_string())
                    } else {
                        path.display().to_string()
                    };
                    let remove_label = self.t("fav.remove_recent", "從最近清單移除");
                    let recent_item_w = item_row_natural_width(ui, &label, RECENT_ITEM_INDENT, true, &RowIcon::File);
                    let (resp, remove) = item_row(ui, &label, RECENT_ITEM_INDENT, false, true, &remove_label, &RowIcon::File, Some(recent_item_w), true);
                    let rect = resp.rect;
                    if resp.drag_started() {
                        *action = Some(FavAction::SetDrag(Some(FavDrag::Recent(path.clone()))));
                    } else if resp.double_clicked() {
                        // 第一擊已開啟；雙擊的第二擊跳過，不重複 open_path（MTT 同款）。
                    } else if resp.clicked() {
                        *action = Some(FavAction::OpenRecent(path.clone()));
                    }
                    if matches!(&drag, Some(FavDrag::Recent(dragged)) if dragged == path) {
                        drag_tint(ui, rect);
                    }
                    resp.on_hover_text(path.display().to_string());
                    // 懸停在列尾的紅色「×」：只從最近清單移除這一項，不刪除檔案。
                    if remove.is_some_and(|c| c.clicked()) {
                        *action = Some(FavAction::RemoveRecent(path.clone()));
                    }
                }
            }
            ui.add_space(4.0);
        });
        // 松手落位：落點命中檢測不要求按住，所以松手幀仍保有落點；拒絕態的落點不落庫。
        let released = ui.input(|i| i.pointer.primary_released());
        let primary_down = ui.input(|i| i.pointer.primary_down());
        if released && let Some(act) = drop {
            *action = Some(act);
        }
        // 拖動只在松開時結束；落庫與否都不在這裡之外清狀態，避免「拖動被靜默清除」。
        if drag.is_some() && (released || !primary_down) {
            self.favorites_drag = None;
        }
    }

    /// 「開啟」頁籤已移除：目前開啟的分頁清單由頁籤列右端的「頁籤管理」按鈕提供。

    fn apply_favorites_action(&mut self, action: FavAction) {
        match action {
            FavAction::ToggleRoot => self.fav_root_open = !self.fav_root_open,
            FavAction::ToggleGroup(gi) => {
                if let Some(group) = self.settings.favorites.get_mut(gi) {
                    group.expanded = !group.expanded;
                    self.fav_selected = Some(gi);
                    self.save_settings();
                }
            }
            FavAction::OpenGroup(gi) => self.open_favorite_group(gi),
            FavAction::OpenFavorite(gi, ii) => {
                let path = self
                    .settings
                    .favorites
                    .get(gi)
                    .and_then(|g| g.items.get(ii))
                    .map(|item| item.path.clone());
                if let Some(path) = path {
                    self.fav_selected = Some(gi);
                    self.open_path(&path);
                }
            }
            FavAction::OpenRecent(path) => {
                self.open_path(&path);
            }
            FavAction::RemoveRecent(path) => {
                self.settings.recent_files.retain(|p| p != &path);
                self.save_settings();
            }
            FavAction::NewGroup => self.open_favorite_name_dialog(FavTarget::NewGroup),
            FavAction::RenameGroup(gi) => self.open_favorite_name_dialog(FavTarget::Group(gi)),
            FavAction::RenameItem(gi, ii) => {
                self.open_favorite_name_dialog(FavTarget::Item(gi, ii))
            }
            FavAction::DeleteGroup(gi) => {
                if gi < self.settings.favorites.len() {
                    self.settings.favorites.remove(gi);
                    self.fav_selected = match self.fav_selected {
                        Some(s) if s > gi => Some(s - 1),
                        Some(s) if s == gi => None,
                        other => other,
                    };
                    self.save_settings();
                }
            }
            FavAction::DeleteItem(gi, ii) => {
                if let Some(group) = self.settings.favorites.get_mut(gi)
                    && group.remove(ii)
                {
                    self.save_settings();
                }
            }
            FavAction::AddActive(target) => self.add_active_to_favorites(target),
            FavAction::AddOpen(target) => {
                let paths: Vec<PathBuf> = self
                    .tabs
                    .iter()
                    .filter_map(|tab| tab.doc.path.clone())
                    .collect();
                if paths.is_empty() {
                    self.set_status(self.t("fav.no_paths", "沒有已開啟且已儲存的檔案可供加入"));
                    return;
                }
                let added = self.add_favorite_paths(target, paths);
                self.report_favorites_added(added);
            }
            FavAction::AddFiles(target) => {
                let title = self.t("fav.add_file", "新增檔案…").to_string();
                if let Some(files) = rfd::FileDialog::new().set_title(&title).pick_files() {
                    let added = self.add_favorite_paths(target, files);
                    self.report_favorites_added(added);
                }
            }
            FavAction::AddFolder(target) => self.add_folder_to_favorites(target),
            FavAction::ToggleShowNames => {
                self.settings.favorites_show_names_only = !self.settings.favorites_show_names_only;
                self.save_settings();
            }
            FavAction::ToggleRecent => {
                self.settings.favorites_recent_expanded = !self.settings.favorites_recent_expanded;
                self.save_settings();
            }
            FavAction::SetDrag(drag) => self.favorites_drag = drag,
            FavAction::ReorderGroup { from, insertion } => {
                let groups = &mut self.settings.favorites;
                if let Some(to) = reorder_group(groups, from, insertion) {
                    self.fav_selected = Some(to);
                    self.save_settings();
                }
            }
            FavAction::MoveItem {
                from_group,
                index,
                to_group,
                insertion,
            } => {
                let groups = &mut self.settings.favorites;
                if from_group == to_group {
                    if let Some(group) = groups.get_mut(from_group)
                        && reorder_item(group, index, insertion.unwrap_or(usize::MAX))
                    {
                        self.save_settings();
                    }
                } else if from_group.min(to_group) < groups.len()
                    && to_group.max(from_group) < groups.len()
                {
                    let (left, right) = groups.split_at_mut(from_group.max(to_group));
                    let (src, dst) = if from_group < to_group {
                        (&mut left[from_group], &mut right[0])
                    } else {
                        (&mut right[0], &mut left[to_group])
                    };
                    // 落點已在渲染期檢查過重複；資料層仍拒絕重複，雙保險
                    if move_item_between_groups(src, index, dst, insertion) {
                        self.fav_selected = Some(to_group);
                        self.save_settings();
                    }
                }
            }
            FavAction::RecentToGroup {
                path,
                to_group,
                insertion,
            } => {
                let Some(group) = self.settings.favorites.get_mut(to_group) else {
                    return;
                };
                if group.contains(&path) {
                    return; // 落點渲染期已畫拒絕態；不會走到這裡
                }
                let item = crate::core::favorites::FavoriteItem::new(path.clone());
                let at = insertion.map_or(group.items.len(), |i| i.min(group.items.len()));
                group.items.insert(at, item);
                // 照搬 MTT 語義：落地後從最近清單移除（該檔案也從「重新打開」選單消失）
                self.settings.recent_files.retain(|p| p != &path);
                self.fav_selected = Some(to_group);
                self.fav_root_open = true;
                self.save_settings();
            }
        }
    }

    /// Adds the active document (when it has a path) to a favorites group.
    pub(super) fn add_active_to_favorites(&mut self, target: Option<usize>) {
        let Some(path) = self.doc().path.clone() else {
            self.set_status(self.t("fav.no_active", "使用中的檔案尚未儲存，無法加入收藏"));
            return;
        };
        let added = self.add_favorite_paths(target, [path]);
        self.report_favorites_added(added);
    }

    fn report_favorites_added(&mut self, added: usize) {
        let msg = if added == 0 {
            self.t("fav.added_none", "沒有新增任何檔案（可能已在收藏中）")
                .to_string()
        } else {
            self.tf("fav.added", "已加入 {n} 個檔案", Some(added), None)
        };
        self.set_status(msg);
    }

    fn open_favorite_name_dialog(&mut self, target: FavTarget) {
        let value = match target {
            FavTarget::Group(gi) => self
                .settings
                .favorites
                .get(gi)
                .map(|g| g.name.clone())
                .unwrap_or_default(),
            FavTarget::Item(gi, ii) => self
                .settings
                .favorites
                .get(gi)
                .and_then(|g| g.items.get(ii))
                .and_then(|item| item.name.clone())
                .unwrap_or_default(),
            FavTarget::NewGroup => String::new(),
        };
        self.dialog = Some(super::dialogs::Dialog::FavoriteName {
            target,
            value,
            invalid: false,
        });
    }

    /// Applies a name from the rename dialog. Group names must not be blank (the dialog checks
    /// that); an empty item name restores the default file name / path display.
    pub(super) fn apply_favorite_name(&mut self, target: FavTarget, name: &str) {
        let name = name.trim();
        if name.is_empty() && !matches!(target, FavTarget::Item(..)) {
            return;
        }
        match target {
            FavTarget::NewGroup => {
                self.settings.favorites.push(FavoriteGroup::new(name));
                self.fav_selected = Some(self.settings.favorites.len() - 1);
            }
            FavTarget::Group(gi) => {
                if let Some(group) = self.settings.favorites.get_mut(gi) {
                    group.rename(name);
                }
            }
            FavTarget::Item(gi, ii) => {
                if let Some(item) = self
                    .settings
                    .favorites
                    .get_mut(gi)
                    .and_then(|g| g.items.get_mut(ii))
                {
                    item.rename(name);
                }
            }
        }
        self.save_settings();
    }

    /// Target group of an "add" action: the clicked group, else the selected one, else a new
    /// default group. Creating it only on demand keeps a first run free of empty groups.
    fn favorite_target_group(&mut self, target: Option<usize>) -> usize {
        if let Some(gi) = target.filter(|&i| i < self.settings.favorites.len()) {
            return gi;
        }
        if let Some(gi) = self
            .fav_selected
            .filter(|&i| i < self.settings.favorites.len())
        {
            return gi;
        }
        let name = self.t("fav.default_group", "常用").to_string();
        self.settings.favorites.push(FavoriteGroup::new(name));
        self.settings.favorites.len() - 1
    }

    /// Adds `paths` to the target group, skipping duplicates; returns how many were added.
    pub(super) fn add_favorite_paths(
        &mut self,
        target: Option<usize>,
        paths: impl IntoIterator<Item = PathBuf>,
    ) -> usize {
        let gi = self.favorite_target_group(target);
        let group = &mut self.settings.favorites[gi];
        group.expanded = true;
        self.fav_root_open = true;
        let mut added = 0;
        for path in paths {
            if group.add(path) {
                added += 1;
            }
        }
        self.fav_selected = Some(gi);
        self.save_settings();
        added
    }

    fn add_folder_to_favorites(&mut self, target: Option<usize>) {
        let title = self.t("fav.add_folder", "新增資料夾中的檔案…").to_string();
        let Some(dir) = rfd::FileDialog::new().set_title(&title).pick_folder() else {
            return;
        };
        let entries = match std::fs::read_dir(&dir) {
            Ok(entries) => entries,
            Err(e) => {
                let title = self.t("fav.folder_failed", "無法讀取資料夾").to_string();
                self.message(&title, e.to_string());
                return;
            }
        };
        let mut paths: Vec<PathBuf> = entries
            .filter_map(|e| e.ok())
            .map(|e| e.path())
            .filter(|p| p.is_file())
            .collect();
        let total = paths.len();
        paths.sort_by_cached_key(|p| {
            p.file_name()
                .map(|n| n.to_string_lossy().to_lowercase())
                .unwrap_or_default()
        });
        paths.truncate(FOLDER_LIMIT);
        let added = self.add_favorite_paths(target, paths);
        let msg = if total == 0 {
            self.t("fav.added_none", "沒有新增任何檔案（可能已在收藏中）")
                .to_string()
        } else if total > FOLDER_LIMIT {
            self.tf(
                "fav.added_folder_capped",
                "已加入前 {n} 個檔案（資料夾檔案過多）",
                Some(added),
                None,
            )
        } else {
            self.tf(
                "fav.added_folder",
                "已從資料夾加入 {n} 個檔案",
                Some(added),
                None,
            )
        };
        self.set_status(msg);
    }

    pub(super) fn open_favorite_group(&mut self, gi: usize) {
        let paths: Option<Vec<PathBuf>> = self
            .settings
            .favorites
            .get(gi)
            .map(|g| g.items.iter().map(|item| item.path.clone()).collect());
        let Some(paths) = paths else {
            return;
        };
        if paths.is_empty() {
            self.set_status(self.t("fav.empty_group", "群組中沒有檔案"));
            return;
        }
        self.fav_selected = Some(gi);
        // 取代開啟：先關閉目前所有分頁（有未存檔修改走既有的儲存確認流程），
        // 流程結束後由 pending_open_group 接續開啟群組；使用者取消則不開啟。
        self.pending_open_group = Some(gi);
        let ids: Vec<u64> = self.tabs.iter().map(|t| t.doc.id).collect();
        self.request_close(ids, false);
        if self.confirm.is_none() && self.pending_close.is_none() {
            self.pending_open_group = None;
            self.open_group_now(gi);
        }
    }

    /// 實際開啟群組中的所有檔案（取代開啟流程的第二步）：副檔名符合「外部工具」
    /// 設定的檔案逐個啟動外部程式（單實例程式如 WPS 會併進同一視窗的頁籤），
    /// 其餘檔案仍在 MadEdit 開啟。啟動不等待外部程式結束；失敗只記狀態列訊息。
    pub(super) fn open_group_now(&mut self, gi: usize) {
        // 上一次的外部工具啟動還在背景進行時忽略本次（避免兩個啟動執行緒互相
        // 搶順序、重複關閉視窗）。
        if self.ext_tool_status.is_some() {
            self.set_status(
                self.t("fav.ext_in_progress", "上一次的群組開啟仍在進行中…")
                    .to_string(),
            );
            return;
        }
        let paths: Option<Vec<PathBuf>> = self
            .settings
            .favorites
            .get(gi)
            .map(|g| g.items.iter().map(|item| item.path.clone()).collect());
        let Some(paths) = paths else {
            return;
        };
        self.fav_selected = Some(gi);
        // 依「外部工具」設定的副檔名分流：符合的交給外部程式，其餘留在 MadEdit。
        let exts = self.settings.ext_tool_exts.clone();
        let (mut for_tool, rest) = crate::core::favorites::split_external(&paths, &exts);
        let missing_tool = for_tool.iter().filter(|p| !p.exists()).count();
        for_tool.retain(|p| p.exists());

        let mut opened = 0;
        let mut missing = 0;
        for path in rest {
            if !path.exists() {
                missing += 1;
            } else if self.open_path(&path) {
                opened += 1;
            }
        }

        let mut parts: Vec<String> = Vec::new();
        if for_tool.is_empty() {
            parts.push(
                self.t("fav.ext_none", "群組中沒有符合外部工具副檔名的檔案")
                    .to_string(),
            );
        } else {
            let configured = self.settings.ext_tool_path.trim().to_string();
            // 啟動放背景執行緒：串行握手（等上一個行程移交完成，3 秒封頂）會
            // 佔用數秒，不能卡住介面。狀態列先顯示正在打開的檔案清單；完成後
            // 經 channel 收割最終狀態（logic 每幀收割，最小化時也會醒）。
            let names = for_tool
                .iter()
                .map(|p| {
                    p.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default()
                })
                .collect::<Vec<_>>()
                .join("、");
            self.set_status(
                self.tf("fav.ext_opening", "正在打開:{q}……", None, Some(&names))
                    .to_string(),
            );
            // 最終狀態的附加片段（MadEdit 側開啟數與不存在數）在主執行緒先譯好。
            let mut extra: Vec<String> = Vec::new();
            if opened > 0 {
                extra.push(
                    self.tf(
                        "fav.ext_also",
                        "另有 {n} 個檔案在 MadEdit 開啟",
                        Some(opened),
                        None,
                    )
                    .to_string(),
                );
            }
            let missing = missing + missing_tool;
            if missing > 0 {
                extra.push(
                    self.tf("fav.ext_missing", "{n} 個檔案不存在", Some(missing), None)
                        .to_string(),
                );
            }

            let (tx, rx) = std::sync::mpsc::channel();
            self.ext_tool_status = Some(rx);
            std::thread::Builder::new()
                .name("ext-tool-launch".into())
                .spawn(move || {
                    // 先優雅關閉 WPS 目前打開的所有視窗（等同「取代目前分頁」語
                    // 义；有未存檔修改時 WPS 會自己提示，使用者處理後視窗才會
                    // 消失）。超時仍有視窗就放棄本次批量開啟，避免指令撞上對話框。
                    if !crate::core::favorites::close_office_windows(
                        std::time::Duration::from_secs(15),
                    ) {
                        crate::probe::record("EXT_TOOL_CLOSE_TIMEOUT".to_string());
                        let _ = tx.send((ExtToolOutcome::CloseTimeout, extra));
                        return;
                    }
                    // 逐檔解析組件 exe：組內可能同時有文字／表格／簡報，各走各的
                    // 組件（wps.exe／et.exe／wpp.exe）。路徑留空時自動尋找已安裝的
                    // WPS（升級換版本目錄也不用重新設定）；填了路徑則以使用者設定
                    // 優先（可指向組件 exe、office6、版本目錄或 ksolaunch.exe）。
                    let mut failed_spawn = 0;
                    let mut failed_resolve = 0;
                    // 嚴格按收藏順序裝載：每啟動一個行程就等它移交完成（行程退出 =
                    // WPS 已接單）再啟動下一個；冷啟動時第一個行程本身就是常駐實例、
                    // 不會退出，等待以 3 秒封頂後繼續（此時實例已在依到達順序排隊）。
                    let mut prev_child: Option<std::process::Child> = None;
                    for path in &for_tool {
                        let ext = path
                            .extension()
                            .map(|e| e.to_string_lossy().to_string())
                            .unwrap_or_default();
                        let exe = if configured.is_empty() {
                            crate::core::favorites::find_wps_exe()
                                .map(|p| crate::core::favorites::swap_wps_component(&p, &ext))
                        } else {
                            crate::core::favorites::resolve_tool_exe(
                                std::path::Path::new(&configured),
                                &ext,
                            )
                        };
                        let Some(exe) = exe else {
                            failed_resolve += 1;
                            continue;
                        };
                        if let Some(mut prev) = prev_child.take() {
                            let deadline =
                                std::time::Instant::now() + std::time::Duration::from_secs(3);
                            loop {
                                match prev.try_wait() {
                                    Ok(Some(_)) => break, // 已移交（或已退出）
                                    Ok(None) if std::time::Instant::now() < deadline => {
                                        std::thread::sleep(std::time::Duration::from_millis(50));
                                    }
                                    _ => break, // 超時（常駐實例）或偵測失敗：繼續下一個
                                }
                            }
                        }
                        match std::process::Command::new(&exe).arg(path).spawn() {
                            Ok(child) => prev_child = Some(child),
                            Err(e) => {
                                failed_spawn += 1;
                                crate::probe::record(format!(
                                    "EXT_TOOL_SPAWN_FAILED exe={} path={} err={e}",
                                    exe.display(),
                                    path.display()
                                ));
                            }
                        }
                    }
                    drop(prev_child);
                    // 類型化結果：翻譯與附加片段（also／missing）由主執行緒處理。
                    let outcome = if failed_spawn > 0 {
                        ExtToolOutcome::SpawnFailed
                    } else if failed_resolve > 0 {
                        ExtToolOutcome::ResolveFailed
                    } else {
                        ExtToolOutcome::Opened(for_tool.len())
                    };
                    let _ = tx.send((outcome, extra));
                })
                .ok();
            return;
        }
        if opened > 0 {
            parts.push(
                self.tf(
                    "fav.ext_also",
                    "另有 {n} 個檔案在 MadEdit 開啟",
                    Some(opened),
                    None,
                )
                .to_string(),
            );
        }
        let missing = missing + missing_tool;
        if missing > 0 {
            parts.push(
                self.tf("fav.ext_missing", "{n} 個檔案不存在", Some(missing), None)
                    .to_string(),
            );
        }
        self.set_status(parts.join("；"));
    }
}

/// The "add …" entries shared by the favorites root and group context menus.
fn add_menu_items(
    ui: &mut egui::Ui,
    app: &App,
    target: Option<usize>,
    action: &mut Option<FavAction>,
) {
    for (label, act) in [
        (app.t("fav.add_group", "新增群組…"), FavAction::NewGroup),
        (
            app.t("fav.add_folder", "新增資料夾中的檔案…"),
            FavAction::AddFolder(target),
        ),
        (
            app.t("fav.add_file", "新增檔案…"),
            FavAction::AddFiles(target),
        ),
        (
            app.t("fav.add_active", "新增使用中的檔案"),
            FavAction::AddActive(target),
        ),
        (
            app.t("fav.add_open", "新增所有開啟的檔案"),
            FavAction::AddOpen(target),
        ),
    ] {
        if ui.button(menus::check_label(false, label)).clicked() {
            *action = Some(act);
            ui.close();
        }
    }
}

fn show_names_item(ui: &mut egui::Ui, app: &App, action: &mut Option<FavAction>) {
    if ui
        .button(menus::check_label(
            app.settings.favorites_show_names_only,
            app.t("fav.show_names", "僅顯示名稱"),
        ))
        .clicked()
    {
        *action = Some(FavAction::ToggleShowNames);
        ui.close();
    }
}

/// 樹／列表列的裝飾圖示。`Tex` 攜帶 Windows Shell 系統圖示貼圖；
/// 其餘為向量繪製的備援（非 Windows 平台或 Shell 取圖失敗時使用）。
#[derive(Clone, Copy)]
pub(crate) enum RowIcon<'a> {
    None,
    Folder,
    File,
    Drive,
    Tex(&'a egui::TextureHandle),
}

/// 在 `center`（圖示中心）繪製圖示，回傳佔用的寬度（含右側間距）。
pub(crate) fn paint_row_icon(ui: &mut egui::Ui, center: egui::Pos2, kind: &RowIcon<'_>) -> f32 {
    const SLOT: f32 = 18.0;
    let painter = ui.painter();
    if let RowIcon::Tex(tex) = kind {
        // Shell 系統圖示貼圖（32px 來源）繪製在 16pt 槽位，高 DPI 清晰。
        let rect = egui::Rect::from_center_size(center, egui::vec2(16.0, 16.0));
        painter.image(
            tex.id(),
            rect,
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        return SLOT + 2.0;
    }
    if matches!(kind, RowIcon::None) {
        return 0.0;
    }
    let (x, y) = (center.x - SLOT / 2.0, center.y);
    match kind {
        RowIcon::None => unreachable!(),
        RowIcon::Tex(_) => unreachable!(),
        RowIcon::Folder => {
            // 仿 Windows 檔案總管黃色資料夾：深色標籤片 + 淺色本體 + 描邊
            let tab = egui::Rect::from_min_size(egui::pos2(x, y - 5.0), egui::vec2(7.0, 4.0));
            let body = egui::Rect::from_min_size(egui::pos2(x, y - 3.0), egui::vec2(15.0, 10.0));
            painter.rect_filled(tab, 1.5, egui::Color32::from_rgb(224, 164, 20));
            painter.rect_filled(body, 2.0, egui::Color32::from_rgb(255, 213, 79));
            painter.rect_stroke(
                body,
                2.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(197, 144, 12)),
                egui::StrokeKind::Outside,
            );
        }
        RowIcon::File => {
            // 白色頁面 + 摺角 + 灰描邊
            let sheet =
                egui::Rect::from_min_size(egui::pos2(x + 2.0, y - 6.0), egui::vec2(11.0, 13.0));
            painter.rect_filled(sheet, 1.0, egui::Color32::from_rgb(252, 252, 252));
            painter.rect_stroke(
                sheet,
                1.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(150, 150, 155)),
                egui::StrokeKind::Outside,
            );
            let fold = [
                egui::pos2(sheet.right() - 4.0, sheet.top()),
                egui::pos2(sheet.right(), sheet.top() + 4.0),
                egui::pos2(sheet.right() - 4.0, sheet.top() + 4.0),
            ];
            painter.add(egui::Shape::convex_polygon(
                vec![fold[0], fold[1], fold[2]],
                egui::Color32::from_rgb(215, 218, 224),
                egui::Stroke::new(1.0, egui::Color32::from_rgb(150, 150, 155)),
            ));
            for i in 0..3 {
                let ly = sheet.top() + 6.0 + i as f32 * 2.5;
                painter.line_segment(
                    [
                        egui::pos2(sheet.left() + 2.5, ly),
                        egui::pos2(sheet.right() - 4.5, ly),
                    ],
                    egui::Stroke::new(1.0, egui::Color32::from_rgb(190, 195, 205)),
                );
            }
        }
        RowIcon::Drive => {
            let body = egui::Rect::from_min_size(egui::pos2(x, y - 5.0), egui::vec2(15.0, 10.0));
            painter.rect_filled(body, 2.0, egui::Color32::from_rgb(225, 228, 235));
            painter.rect_stroke(
                body,
                2.0,
                egui::Stroke::new(1.0, egui::Color32::from_rgb(140, 145, 155)),
                egui::StrokeKind::Outside,
            );
            painter.line_segment(
                [
                    egui::pos2(body.left() + 2.0, body.bottom() - 2.5),
                    egui::pos2(body.right() - 6.0, body.bottom() - 2.5),
                ],
                egui::Stroke::new(1.5, egui::Color32::from_rgb(160, 165, 175)),
            );
            painter.circle_filled(
                egui::pos2(body.right() - 3.0, body.bottom() - 2.5),
                1.2,
                egui::Color32::from_rgb(96, 176, 96),
            );
        }
    }
    SLOT + 2.0
}

/// Measure a string's natural (untruncated) width in the current style, in pixels.
pub(crate) fn text_width(ui: &egui::Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(
            text.to_owned(),
            egui::TextStyle::Body.resolve(ui.style()),
            ui.visuals().text_color(),
        )
        .size()
        .x
}

/// Horizontal slot a row reserves for `kind` (0 when `None`).
fn row_icon_slot(kind: &RowIcon<'_>) -> f32 {
    match kind {
        RowIcon::None => 0.0,
        _ => 20.0,
    }
}

/// Natural content width of a `group_row` (arrow zone, icon, name, child count),
/// for horizontally scrolling lists that pass it as the row's minimum width.
pub(crate) fn group_row_natural_width(
    ui: &egui::Ui,
    name: &str,
    count: usize,
    indent: f32,
    icon: &RowIcon<'_>,
) -> f32 {
    // Text starts at indent + arrow glyph (14) + icon center offset (16) + half slot (10) + gap (4).
    let mut w = indent + 44.0 + row_icon_slot(icon) + text_width(ui, name);
    if count > 0 {
        // Count galley + 8 px gap + right margin 6.
        w += 14.0 + text_width(ui, &count.to_string());
    } else {
        w += 6.0;
    }
    w
}

/// Natural content width of an `item_row` (indent, icon, label, optional close slot),
/// for horizontally scrolling lists that pass it as the row's minimum width.
pub(crate) fn item_row_natural_width(
    ui: &egui::Ui,
    label: &str,
    indent: f32,
    closable: bool,
    icon: &RowIcon<'_>,
) -> f32 {
    let close = if closable { 30.0 } else { 14.0 };
    indent + 6.0 + row_icon_slot(icon) + text_width(ui, label) + close
}

/// A tree heading: fold arrow, name, and the number of children dimmed at the right.
/// Reused by the Explorer tab for its directory rows.
/// MFC 樹控件分區語義：展開／收起只認行首箭頭區（`clicked_arrow`），行主體的單擊是慣性的；
/// 雙擊整行由呼叫端另行處理（如批量開啟群組）。
/// `width`: 列的最小內容寬度（None = 填滿可用寬度）。橫向捲動的樹／列表傳入自然寬度，
/// 讓長路徑撐開內容並出現橫向捲軸。
pub(crate) fn group_row(
    ui: &mut egui::Ui,
    name: &str,
    count: usize,
    expanded: bool,
    selected: bool,
    indent: f32,
    icon: &RowIcon<'_>,
    width: Option<f32>,
    draggable: bool,
    filled_arrow: bool,
) -> egui::Response {
    let row_w = width
        .unwrap_or(ui.available_width())
        .max(ui.available_width());
    let sense = if draggable {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(row_w, ROW_HEIGHT), sense);
    // 無障礙資訊在裁剪與否都註冊（樹很長時列會被 ScrollArea 裁剪，但節點仍須可查詢）。
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::accesskit::Role::Button,
            ui.is_enabled(),
            selected,
            name,
        )
    });
    if ui.is_rect_visible(rect) {
        let weak = ui.visuals().weak_text_color();
        let strong = ui.visuals().strong_text_color();
        let hover_fill = ui.visuals().widgets.hovered.weak_bg_fill;
        let sel_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
        let painter = ui.painter().clone();
        if selected {
            painter.rect_filled(rect, 4.0, sel_fill);
        } else if response.hovered() {
            painter.rect_filled(rect, 4.0, hover_fill);
        }
        let y = rect.center().y;
        // Arrow hover highlight (like the editor fold handles): the chevron
        // brightens while the pointer rests on its zone, signaling clickability.
        let arrow_zone = egui::Rect::from_min_max(
            egui::pos2(rect.left() + indent, rect.top()),
            egui::pos2(rect.left() + indent + ARROW_ZONE_WIDTH, rect.bottom()),
        );
        let arrow_hover = ui.rect_contains_pointer(arrow_zone);
        // A vector chevron (Explorer style) replaces the ▾/▸ font glyphs, which
        // look faint at small sizes. arrow_rect is an imaginary glyph box that
        // the icon and text layout align with.
        let arrow_rect = egui::Rect::from_min_max(
            egui::pos2(rect.left() + indent + 5.0, y - 5.0),
            egui::pos2(rect.left() + indent + 14.0, y + 5.0),
        );
        if arrow_hover {
            painter.rect_filled(
                egui::Rect::from_center_size(
                    arrow_rect.center(),
                    egui::vec2(ARROW_ZONE_WIDTH, ROW_HEIGHT - 8.0),
                ),
                3.0,
                ui.visuals().selection.bg_fill.gamma_multiply(0.15),
            );
        }
        let arrow_color = if arrow_hover { strong } else { weak };
        if filled_arrow {
            // Filled triangle (used by the Explorer tree, consistent with the
            // disk/folder icon language).
            let c = arrow_rect.center();
            let s = 6.0;
            let offsets: [(f32, f32); 3] = if expanded {
                [(-0.5, -0.4), (0.5, -0.4), (0.0, 0.5)]
            } else {
                [(-0.4, -0.5), (0.5, 0.0), (-0.4, 0.5)]
            };
            let points: Vec<egui::Pos2> = offsets
                .iter()
                .map(|(ox, oy)| egui::pos2(c.x + ox * s, c.y + oy * s))
                .collect();
            painter.add(egui::Shape::convex_polygon(
                points,
                arrow_color,
                egui::Stroke::NONE,
            ));
        } else {
            paint_chevron(&painter, arrow_rect.center(), expanded, arrow_color);
        }
        // Icon between the arrow and the name (zero width when `None`, layout
        // unchanged). The icon's center sits 16 px right of the arrow glyph so
        // a mis-click near the arrow does not hit the icon; the text starts
        // after the icon's right edge with the same 4 px gap.
        let icon_cx = arrow_rect.right() + 16.0;
        let icon_w = paint_row_icon(ui, egui::pos2(icon_cx, y), icon);
        let x = if icon_w > 0.0 {
            icon_cx + icon_w / 2.0 + 4.0
        } else {
            arrow_rect.right() + 4.0
        };
        let count_galley = (count > 0).then(|| {
            painter.layout_no_wrap(count.to_string(), egui::FontId::proportional(11.0), weak)
        });
        // The count badge pins to the visible right edge (not the row's own end), so
        // counts stay aligned in a horizontally scrolling list no matter the row length.
        let pin_right = rect.right().min(ui.clip_rect().right());
        let right = count_galley
            .as_ref()
            .map_or(pin_right - 6.0, |g| pin_right - 6.0 - g.size().x - 8.0);
        let body = egui::TextStyle::Body.resolve(ui.style());
        let mut job = egui::text::LayoutJob {
            wrap: egui::text::TextWrapping::truncate_at_width((right - x).max(0.0)),
            ..Default::default()
        };
        job.append(name, 0.0, egui::TextFormat::simple(body, strong));
        let galley = painter.layout_job(job);
        painter.galley(egui::pos2(x, y - galley.size().y / 2.0), galley, strong);
        if let Some(count) = count_galley {
            painter.galley(
                egui::pos2(pin_right - 6.0 - count.size().x, y - count.size().y / 2.0),
                count,
                weak,
            );
        }
    }
    response
}

/// Width of the row-leading arrow hot zone (MFC tree semantics).
pub(crate) const ARROW_ZONE_WIDTH: f32 = 15.0;

/// Explorer-style chevron: a sharp vector V (not a font glyph, which goes soft
/// at small sizes) — points down when expanded, right when collapsed. Mirrors
/// MTT's `paint_explorer_chevron`: 1.4 px stroke, ~7 px wide.
pub(crate) fn paint_chevron(
    painter: &egui::Painter,
    center: egui::Pos2,
    expanded: bool,
    color: egui::Color32,
) {
    let stroke = egui::Stroke::new(1.4, color);
    let points: Vec<egui::Pos2> = if expanded {
        vec![
            egui::pos2(center.x - 3.5, center.y - 1.5),
            egui::pos2(center.x, center.y + 2.0),
            egui::pos2(center.x + 3.5, center.y - 1.5),
        ]
    } else {
        vec![
            egui::pos2(center.x - 1.5, center.y - 3.5),
            egui::pos2(center.x + 2.0, center.y),
            egui::pos2(center.x - 1.5, center.y + 3.5),
        ]
    };
    painter.add(egui::epaint::Shape::line(points, stroke));
}

/// Whether a click landed in the row's leading arrow zone (MFC tree semantics: only that
/// zone toggles expand/collapse; clicks on the label are inert). Mirrors the proven
/// helper in MTT's `sidebar_panel/list.rs`: `clicked()` pre-check plus a 15 px zone at
/// the row's left edge (after the indent), tested against `pointer.latest_pos()`.
pub(crate) fn clicked_arrow(ui: &egui::Ui, response: &egui::Response, indent: f32) -> bool {
    if !response.clicked() {
        return false;
    }
    let arrow_zone = egui::Rect::from_min_max(
        egui::pos2(response.rect.left() + indent, response.rect.top()),
        egui::pos2(
            response.rect.left() + indent + ARROW_ZONE_WIDTH,
            response.rect.bottom(),
        ),
    );
    ui.input(|input| {
        input
            .pointer
            .latest_pos()
            .is_some_and(|pointer| arrow_zone.contains(pointer))
    })
}

/// A file row: indented under its group, truncated with the full path on hover.
/// When `closable`, a "×" close button appears at the right end on hover or selection;
/// it owns its own rectangle (never overlapping the row hit rect) with a derived Id
/// so the row click and the close click never fight over the same widget state.
pub(crate) fn item_row(
    ui: &mut egui::Ui,
    label: &str,
    indent: f32,
    selected: bool,
    closable: bool,
    close_label: &str,
    icon: &RowIcon<'_>,
    width: Option<f32>,
    draggable: bool,
) -> (egui::Response, Option<egui::Response>) {
    const CLOSE_WIDTH: f32 = 20.0;
    let row_w = width
        .unwrap_or(ui.available_width())
        .max(ui.available_width());
    let sense = if draggable {
        egui::Sense::click_and_drag()
    } else {
        egui::Sense::click()
    };
    let (rect, response) = ui.allocate_exact_size(egui::vec2(row_w, ROW_HEIGHT), sense);
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::accesskit::Role::Button,
            ui.is_enabled(),
            selected,
            label,
        )
    });
    let mut close = None;
    // Pointer-in-rect instead of response.hovered(): the close button's interact rect sits
    // on top of the row inside it, which would steal "hovered" and make the button flicker.
    let row_hovered = ui.rect_contains_pointer(rect);
    if ui.is_rect_visible(rect) {
        let sel_fill = ui.visuals().selection.bg_fill.gamma_multiply(0.35);
        let hover_fill = ui.visuals().widgets.hovered.weak_bg_fill;
        let weak = ui.visuals().weak_text_color();
        let painter = ui.painter().clone();
        if selected {
            painter.rect_filled(rect, 4.0, sel_fill);
        } else if row_hovered {
            painter.rect_filled(rect, 4.0, hover_fill);
        }
        let show_close = closable && row_hovered;
        let x_w = if closable { CLOSE_WIDTH } else { 0.0 };
        let body = egui::TextStyle::Body.resolve(ui.style());
        let color = if selected {
            ui.visuals().strong_text_color()
        } else {
            ui.visuals().text_color()
        };
        // 圖示在文字左側（None 時佔 0 寬）
        let icon_w = paint_row_icon(
            ui,
            egui::pos2(rect.left() + indent + 6.0 + 9.0, rect.center().y),
            icon,
        );
        let x = rect.left() + indent + 6.0 + icon_w;
        // The close slot pins to the visible right edge (not the row's own end): in a
        // horizontally scrolling list every × stays aligned and clickable without
        // scrolling, and the label truncates just left of the pinned slot.
        let pin_right = rect.right().min(ui.clip_rect().right());
        let close_left = pin_right - 4.0 - x_w;
        let mut layout = egui::text::LayoutJob {
            // truncate_at_width already appends the "…" overflow character; keep a
            // 2 px gap so the elided text never touches the pinned × slot.
            wrap: egui::text::TextWrapping::truncate_at_width((close_left - 2.0 - x).max(0.0)),
            ..Default::default()
        };
        layout.append(label, 0.0, egui::TextFormat::simple(body, color));
        let galley = painter.layout_job(layout);
        painter.galley(
            egui::pos2(x, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        if show_close {
            // Independent interact rect at the pinned right end; Id derived from the row Id.
            let x_rect = egui::Rect::from_min_size(
                egui::pos2(close_left, rect.top()),
                egui::vec2(CLOSE_WIDTH, ROW_HEIGHT),
            );
            let resp = ui.interact(x_rect, response.id.with("close"), egui::Sense::click());
            resp.widget_info(|| {
                egui::WidgetInfo::labeled(egui::accesskit::Role::Button, true, close_label)
            });
            resp.clone().on_hover_text(close_label);
            // No button chrome of its own: only the glyph turns red on hover, like the
            // editor tab's close button.
            let tint = if resp.hovered() {
                egui::Color32::from_rgb(232, 17, 35)
            } else {
                weak
            };
            ui.painter().text(
                x_rect.center(),
                egui::Align2::CENTER_CENTER,
                "×",
                egui::FontId::proportional(13.0),
                tint,
            );
            close = Some(resp);
        }
    }
    (response, close)
}

/// 插入線的可落點顏色（Windows 慣用藍）與拒絕紅。
const DROP_LINE: egui::Color32 = egui::Color32::from_rgb(0, 120, 215);
const DROP_REFUSED: egui::Color32 = egui::Color32::from_rgb(232, 17, 35);

/// 行命中（含行間 2 px 縫隙的上下放寬）：拖動時指標快速移動，落在縫隙裡也必須有落點，
/// 否則插入線會斷續出現。命中檢測【不】要求按住按鍵——松手那一幀按鍵已抬起，仍要能命中落點。
fn row_hit(ui: &egui::Ui, rect: egui::Rect) -> bool {
    ui.input(|i| i.pointer.latest_pos()).is_some_and(|p| {
        p.x >= rect.left()
            && p.x <= rect.right()
            && p.y >= rect.top() - 1.0
            && p.y <= rect.bottom() + 2.0
    })
}

/// 插入線：回傳是否插在懸停行的下半沿之後。`refused` 時畫紅色虛線並顯示禁止游標
/// （egui 沒有虛線 stroke，用 `Shape::dashed_line`）。
fn drop_line(ui: &egui::Ui, rect: egui::Rect, indent: f32, refused: bool) -> bool {
    let after = ui
        .input(|i| i.pointer.latest_pos())
        .is_some_and(|p| p.y > rect.center().y);
    let y = if after { rect.bottom() } else { rect.top() };
    let stroke = egui::Stroke::new(2.0, if refused { DROP_REFUSED } else { DROP_LINE });
    let from = egui::pos2(rect.left() + indent, y);
    let to = egui::pos2(rect.right(), y);
    if refused {
        for shape in egui::Shape::dashed_line(&[from, to], stroke, 4.0, 3.0) {
            ui.painter().add(shape);
        }
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    } else {
        ui.painter().line_segment([from, to], stroke);
    }
    after
}

/// 群組標題行的落點框：藍色描邊 = 追加到群組末尾；紅色虛框 = 拒絕（目標群組已含該檔案）。
fn drop_frame(ui: &egui::Ui, rect: egui::Rect, refused: bool) {
    let color = if refused { DROP_REFUSED } else { DROP_LINE };
    let stroke = egui::Stroke::new(2.0, color);
    let inset = 1.0;
    let r = rect.shrink(inset);
    let corners = [
        r.left_top(),
        r.right_top(),
        r.right_bottom(),
        r.left_bottom(),
    ];
    for i in 0..4 {
        let edge = [corners[i], corners[(i + 1) % 4]];
        if refused {
            for shape in egui::Shape::dashed_line(&edge, stroke, 4.0, 3.0) {
                ui.painter().add(shape);
            }
        } else {
            ui.painter().line_segment(edge, stroke);
        }
    }
    if refused {
        ui.ctx().set_cursor_icon(egui::CursorIcon::NotAllowed);
    }
}

/// 被拖動行的淡藍著色（拖動過程的視覺跟蹤，松手即消失）。
fn drag_tint(ui: &egui::Ui, rect: egui::Rect) {
    ui.painter()
        .rect_filled(rect, 4.0, DROP_LINE.gamma_multiply(0.35));
}
