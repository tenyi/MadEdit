//! 選單列與工具列（結構對應原版 MadEdit 的 CommandTable）

use std::path::PathBuf;

use eframe::egui::{self, Button};

use super::commands::{C, plain_label};
use super::{App, form};
use crate::core::encoding::{self, ALL_ENCODINGS, COMMON_ENCODINGS};
use crate::core::model::{EditMode, NewLineFormat};
use crate::core::settings::{ThemeChoice, UiLanguage, WrapMode};
use crate::core::syntax;

/// Room the zoom / theme / quick-search controls need at the right of the menu bar
/// (widest language included); with less free space they stay in the toolbar.
pub(super) const QUICK_CONTROLS_WIDTH: f32 = 340.0;

/// Minimum widths of top-level menus and of submenus / context menus. egui sizes every popup
/// to its widest item, so without a floor Help (one item) is a sliver next to Search and
/// widths jump around.
const MENU_MIN_WIDTH: f32 = 240.0;
pub(super) const SUBMENU_MIN_WIDTH: f32 = 180.0;

/// `ui.menu_button` with a minimum width, whose items scroll when they do not fit between the
/// popup's top and the window bottom: egui menus never scroll on their own, so long menus
/// (View, font sizes, all encodings) used to run off the window.
fn menu<'a>(ui: &mut egui::Ui, title: impl egui::IntoAtoms<'a>, add: impl FnOnce(&mut egui::Ui)) {
    let submenu = egui::containers::menu::is_in_menu(ui);
    let min_width = if submenu {
        SUBMENU_MIN_WIDTH
    } else {
        MENU_MIN_WIDTH
    };
    // Submenus may move above their parent item to fit the screen. Deriving their height
    // from that moving popup position makes height and placement oscillate every frame.
    // Give them the viewport height; top-level menus keep the room below the menu bar.
    let top = if submenu {
        ui.ctx().content_rect().top()
    } else {
        ui.next_widget_position().y + ui.spacing().interact_size.y
    };
    let room = (ui.ctx().content_rect().bottom() - top - 12.0).max(160.0);
    ui.menu_button(title, |ui| {
        ui.set_min_width(min_width);
        // A popup's first (sizing) pass is capped at 400 pt and later passes at the last frame's
        // size, so `max_height` alone would freeze long menus there; `min_scrolled_height` lets
        // them grow to the room below (short menus still shrink to their content).
        egui::ScrollArea::vertical()
            .max_height(room)
            .min_scrolled_height(room)
            .show(ui, |ui| {
                ui.set_min_width(min_width);
                add(ui);
            });
    });
}

/// 選單項目的勾選標記
pub(super) fn check_label(checked: bool, text: &str) -> String {
    format!("{} {}", if checked { "✔" } else { "　" }, text)
}

/// Draws the theme toggle icon with shapes rather than glyphs, so it looks the same in every
/// font: a sun for the light theme and a crescent moon for the dark one.
fn paint_theme_icon(
    painter: &egui::Painter,
    c: egui::Pos2,
    r: f32,
    color: egui::Color32,
    dark: bool,
) {
    use std::f32::consts::{PI, TAU};
    let at =
        |center: egui::Pos2, radius: f32, angle: f32| center + radius * egui::Vec2::angled(angle);
    if dark {
        // Outer disc minus a smaller disc shifted right (then the whole shape tilted).
        // Both arcs run from the upper tip around the left side to the lower tip, so
        // matching samples form a triangle strip that fills the (non-convex) crescent.
        let (d, r1) = (0.55 * r, 0.8 * r);
        let x = (d * d + r * r - r1 * r1) / (2.0 * d);
        let y = (r * r - x * x).sqrt();
        let (outer0, inner0) = (y.atan2(x), y.atan2(x - d));
        let tilt = -PI / 5.0;
        let rot = egui::Vec2::angled(tilt);
        let inner_c = c + d * rot;
        let n = 24;
        let mut mesh = egui::Mesh::default();
        let mut outline = Vec::with_capacity(2 * n + 2);
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let o = at(c, r, tilt + outer0 + t * (TAU - 2.0 * outer0));
            let p = at(inner_c, r1, tilt + inner0 + t * (TAU - 2.0 * inner0));
            mesh.colored_vertex(o, color);
            mesh.colored_vertex(p, color);
            if i > 0 {
                let k = 2 * i as u32;
                mesh.add_triangle(k - 2, k - 1, k);
                mesh.add_triangle(k - 1, k + 1, k);
            }
            outline.push(o);
        }
        for i in (0..=n).rev() {
            let t = i as f32 / n as f32;
            outline.push(at(inner_c, r1, tilt + inner0 + t * (TAU - 2.0 * inner0)));
        }
        painter.add(egui::Shape::mesh(mesh));
        // A thin outline anti-aliases the mesh edges.
        painter.add(egui::Shape::closed_line(
            outline,
            egui::Stroke::new(1.0, color),
        ));
    } else {
        painter.circle_filled(c, r * 0.5, color);
        for i in 0..8 {
            let a = TAU * i as f32 / 8.0;
            painter.line_segment(
                [at(c, r * 0.75, a), at(c, r * 1.1, a)],
                egui::Stroke::new(1.5, color),
            );
        }
    }
}

/// What a menu item does. Commands go through `App::run`; the other actions carry the
/// choice made in a list submenu (recent file, encoding, font, ...).
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuAction {
    Cmd(C),
    OpenRecent(PathBuf),
    Encoding(&'static str),
    Syntax(String),
    FontFamily(String),
    FontSize(u32),
    TabSize(usize),
    LineSpacing(u32),
    Language(UiLanguage),
    Theme(ThemeChoice),
    CheckUpdates,
    AutoCheckUpdates,
    LoadMacro(PathBuf),
    ActivatePage(usize),
    /// macOS application-menu items that AppKit handles itself.
    #[cfg(target_os = "macos")]
    System(SystemItem),
}

/// Standard macOS application-menu items.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SystemItem {
    Services,
    Hide,
    HideOthers,
    ShowAll,
}

/// One entry of the menu model. The egui menu bar and the native menus (macOS main menu,
/// Linux D-Bus global menu) are all built from the same model.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum MenuNode {
    Item {
        label: String,
        /// Shortcut text shown by the egui menus; native menus leave it empty.
        shortcut: String,
        enabled: bool,
        /// `Some` for items with a check mark (checked or not).
        checked: Option<bool>,
        action: MenuAction,
    },
    Sub {
        label: String,
        children: Vec<MenuNode>,
    },
    /// Disabled explanatory text.
    Note(String),
    Separator,
}

#[cfg(any(target_os = "macos", test))]
impl MenuNode {
    /// The node's own label; separators have none.
    pub(crate) fn label(&self) -> &str {
        match self {
            MenuNode::Item { label, .. } | MenuNode::Sub { label, .. } | MenuNode::Note(label) => {
                label
            }
            MenuNode::Separator => "",
        }
    }
}

/// All nodes in depth-first pre-order; native menus number their items by this position.
#[cfg(any(target_os = "macos", target_os = "linux", test))]
pub(crate) fn flatten(nodes: &[MenuNode]) -> Vec<&MenuNode> {
    fn walk<'a>(nodes: &'a [MenuNode], out: &mut Vec<&'a MenuNode>) {
        for node in nodes {
            out.push(node);
            if let MenuNode::Sub { children, .. } = node {
                walk(children, out);
            }
        }
    }
    let mut out = Vec::new();
    walk(nodes, &mut out);
    out
}

/// Whether two models have the same tree of node kinds, so a native menu built for one can
/// be updated in place (labels, enabled and check states) to show the other.
#[cfg(any(target_os = "macos", test))]
pub(crate) fn same_shape(a: &[MenuNode], b: &[MenuNode]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (MenuNode::Sub { children: x, .. }, MenuNode::Sub { children: y, .. }) => {
                same_shape(x, y)
            }
            (MenuNode::Item { action: x, .. }, MenuNode::Item { action: y, .. }) => {
                // System items are built differently from ordinary ones.
                is_system(x) == is_system(y)
            }
            (MenuNode::Note(_), MenuNode::Note(_)) | (MenuNode::Separator, MenuNode::Separator) => {
                true
            }
            _ => false,
        })
}

#[cfg(any(target_os = "macos", test))]
fn is_system(_action: &MenuAction) -> bool {
    #[cfg(target_os = "macos")]
    if let MenuAction::System(item) = _action {
        return matches!(item, SystemItem::Services);
    }
    false
}

/// Collects the nodes of one menu.
struct MenuBuilder<'a> {
    app: &'a App,
    /// Set when the egui menus draw the model, to show shortcut text.
    ctx: Option<&'a egui::Context>,
    out: Vec<MenuNode>,
}

impl<'a> MenuBuilder<'a> {
    fn cmd(&mut self, c: C, enabled: bool, checked: Option<bool>) {
        let shortcut = self
            .ctx
            .map(|ctx| self.app.shortcut_text(c, ctx))
            .unwrap_or_default();
        let label = self.app.cmd_text(c);
        // Native menus have no "(X)" mnemonics.
        let label = if self.ctx.is_some() {
            label
        } else {
            native_label(&label)
        };
        self.out.push(MenuNode::Item {
            label,
            shortcut,
            enabled,
            checked,
            action: MenuAction::Cmd(c),
        });
    }

    fn item(&mut self, c: C) {
        self.cmd(c, true, None);
    }

    fn item_enabled(&mut self, c: C, enabled: bool) {
        self.cmd(c, enabled, None);
    }

    fn check(&mut self, c: C, checked: bool) {
        self.cmd(c, true, Some(checked));
    }

    /// A non-command item; `checked` is `Some` for one choice of a list.
    fn action(
        &mut self,
        label: impl Into<String>,
        enabled: bool,
        checked: Option<bool>,
        action: MenuAction,
    ) {
        self.out.push(MenuNode::Item {
            label: label.into(),
            shortcut: String::new(),
            enabled,
            checked,
            action,
        });
    }

    fn choice(&mut self, label: impl Into<String>, checked: bool, action: MenuAction) {
        self.action(label, true, Some(checked), action);
    }

    fn note(&mut self, text: impl Into<String>) {
        self.out.push(MenuNode::Note(text.into()));
    }

    fn sep(&mut self) {
        self.out.push(MenuNode::Separator);
    }

    fn sub(&mut self, label: impl Into<String>, add: impl FnOnce(&mut MenuBuilder<'a>)) {
        let mut sub = MenuBuilder {
            app: self.app,
            ctx: self.ctx,
            out: Vec::new(),
        };
        add(&mut sub);
        self.out.push(MenuNode::Sub {
            label: label.into(),
            children: sub.out,
        });
    }
}

type BuildMenu = fn(&mut MenuBuilder);

/// A command label without its "(X)" mnemonic, keeping a trailing ellipsis as "…".
fn native_label(label: &str) -> String {
    let base = plain_label(label);
    let label = label.trim_end();
    if label.ends_with("...") || label.ends_with('…') {
        format!("{base}…")
    } else {
        base
    }
}

/// Draws model nodes as egui menu entries and records the clicked item.
fn draw_menu_nodes(ui: &mut egui::Ui, nodes: &[MenuNode], picked: &mut Option<MenuAction>) {
    for node in nodes {
        match node {
            MenuNode::Separator => {
                ui.separator();
            }
            MenuNode::Note(text) => {
                ui.label(text.as_str());
            }
            MenuNode::Sub { label, children } => {
                menu(ui, check_label(false, label), |ui| {
                    draw_menu_nodes(ui, children, picked)
                });
            }
            MenuNode::Item {
                label,
                shortcut,
                enabled,
                checked,
                action,
            } => {
                // Commands and list choices keep the check-mark column; recent files and
                // macros are plain buttons.
                let command = matches!(action, MenuAction::Cmd(_));
                let text = if command || checked.is_some() {
                    check_label(checked.unwrap_or(false), label)
                } else {
                    label.clone()
                };
                let mut button = Button::new(text);
                if command {
                    button = button.shortcut_text(shortcut.as_str());
                }
                if ui.add_enabled(*enabled, button).clicked() {
                    *picked = Some(action.clone());
                    ui.close();
                }
            }
        }
    }
}

/// The macOS application menu.
#[cfg(target_os = "macos")]
fn app_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::About);
    b.sep();
    b.item(C::Options);
    b.sep();
    b.action(
        app.t("mac.services", "服務"),
        true,
        None,
        MenuAction::System(SystemItem::Services),
    );
    b.sep();
    b.action(
        app.t("mac.hide", "隱藏 MadEdit"),
        true,
        None,
        MenuAction::System(SystemItem::Hide),
    );
    b.action(
        app.t("mac.hide_others", "隱藏其他"),
        true,
        None,
        MenuAction::System(SystemItem::HideOthers),
    );
    b.action(
        app.t("mac.show_all", "顯示全部"),
        true,
        None,
        MenuAction::System(SystemItem::ShowAll),
    );
    b.sep();
    b.item(C::Exit);
}

fn file_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::New);
    b.item(C::Open);
    b.sep();
    b.item(C::Save);
    b.item(C::SaveAs);
    b.item(C::SaveACopy);
    b.item(C::SaveAll);
    b.sep();
    b.item_enabled(C::Reload, app.doc().path.is_some());
    b.sep();
    b.item(C::Close);
    b.item(C::CloseAll);
    b.item(C::CloseOthers);
    b.item(C::CloseLeft);
    b.item(C::CloseRight);
    b.sep();
    b.check(C::ToggleReadOnly, app.doc().read_only);
    b.sep();
    b.item(C::PageSetup);
    b.item(C::PrintPreview);
    b.item(C::Print);
    b.sep();
    b.sub(app.t("menu.recent", "最近使用的檔案"), |b| {
        let recent = &app.settings.recent_files;
        if recent.is_empty() {
            b.note(app.t("menu.none", "（無）"));
        }
        for (i, p) in recent.iter().enumerate() {
            let label = format!("{} {}", i + 1, crate::core::display_path(p));
            b.action(label, true, None, MenuAction::OpenRecent(p.clone()));
        }
    });
    b.item(C::RecentFilesList);
    b.sep();
    b.item(C::Exit);
}

fn edit_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item_enabled(C::Undo, app.doc().can_undo());
    b.item_enabled(C::Redo, app.doc().can_redo());
    b.sep();
    for c in [C::Cut, C::Copy, C::Paste, C::Delete] {
        b.item(c);
    }
    b.sep();
    for c in [
        C::CutLine,
        C::DeleteLine,
        C::DuplicateLine,
        C::MoveLinesUp,
        C::MoveLinesDown,
        C::JoinLines,
        C::DeleteEmptyLines,
        C::DeleteEmptyLinesWithSpaces,
        C::TrimTrailingSpaces,
        C::TrimLeadingSpaces,
    ] {
        b.item(c);
    }
    b.sep();
    b.item(C::SelectAll);
    b.check(C::StartEndSelecting, app.doc().selecting_mode);
    b.sep();
    b.item(C::InsertTabChar);
    b.item(C::InsertDateTime);
    b.sep();
    b.sub(app.t("menu.bookmarks", "書籤"), |b| {
        for c in [
            C::BookmarkCopy,
            C::BookmarkCut,
            C::BookmarkDel,
            C::BookmarkCopyUnmarked,
            C::BookmarkCutUnmarked,
            C::BookmarkDelUnmarked,
            C::BookmarkReplace,
        ] {
            b.item(c);
        }
    });
    b.sep();
    b.sub(app.t("menu.advanced", "進階"), |b| {
        let groups: [&[C]; 8] = [
            &[
                C::CopyAsHexString,
                C::CopyAsHexStringWithSpace,
                C::CopyRevertHex,
            ],
            &[C::IncreaseIndent, C::DecreaseIndent],
            &[C::Comment, C::Uncomment],
            &[C::WordWrapToNewLine, C::NewLineToWordWrap],
            &[C::ToUpperCase, C::ToLowerCase, C::InvertCase, C::Capitalize],
            &[
                C::ToHalfWidth,
                C::ToHalfWidthByOptions,
                C::ToFullWidth,
                C::ToFullWidthByOptions,
            ],
            &[C::TabToSpace, C::SpaceToTab],
            &[C::InsertNumbers, C::ColumnAlignLeft, C::ColumnAlignRight],
        ];
        for (i, group) in groups.iter().enumerate() {
            if i > 0 {
                b.sep();
            }
            for &c in *group {
                b.item(c);
            }
        }
    });
    b.sep();
    b.sub(app.t("menu.sort", "排序"), |b| {
        b.item(C::SortAscending);
        b.item(C::SortDescending);
        b.sep();
        b.item(C::SortAscendingCase);
        b.item(C::SortDescendingCase);
        b.sep();
        b.item(C::SortByOptions);
        b.item(C::SortOptions);
    });
}

fn search_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::Find);
    b.item(C::FindNext);
    b.item(C::FindPrevious);
    b.item(C::QuickFind);
    b.sep();
    b.item(C::Replace);
    b.sep();
    b.item(C::FindInFiles);
    b.check(C::ShowFindInFilesResults, app.fif.show_results);
    b.check(C::CollapseAllResults, app.fif.collapsed);
    b.sep();
    b.item(C::GoToLine);
    b.item(C::GoToPosition);
    b.sep();
    b.item(C::GoBack);
    b.item(C::GoForward);
    b.sep();
    b.item(C::LeftBrace);
    b.item(C::RightBrace);
    b.sep();
    b.item(C::ToggleBookmark);
    b.item(C::NextBookmark);
    b.item(C::PreviousBookmark);
    b.item(C::ClearAllBookmarks);
}

/// The View menu is grouped so its top level stays short: edit modes, document type,
/// editor appearance (font / layout / show submenus), preview, then window chrome.
/// Toggles with well-known shortcuts (full screen, always on top) stay at the top level.
fn view_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let s = &app.settings;
    edit_mode_items(b);
    b.sep();
    encoding_menu(b);
    syntax_menu(b);
    b.sep();
    b.sub(app.t("menu.font", "字型"), font_menu);
    b.sub(app.t("menu.layout", "排版"), layout_menu);
    b.sub(app.t("menu.show", "顯示"), show_menu);
    b.sep();
    // 切換目前分頁的預覽（依副檔名分發到 Markdown／HTML／圖形預覽）
    b.check(C::PreviewAuto, app.is_tab_preview_open(app.active));
    b.sep();
    b.sub(app.t("menu.fold", "代碼折疊"), |b| {
        b.check(C::ToggleCodeFolding, s.code_folding);
        b.sep();
        b.item(C::FoldToggle);
        b.item(C::FoldAll);
        b.item(C::UnfoldAll);
    });
    // 檢視選單：立刻切換介面語言並寫入設定
    let lang = app.ui_lang();
    b.sub(app.t("menu.language", "介面語言"), |b| {
        for choice in UiLanguage::ALL {
            let label = super::i18n::language_choice_label(lang, choice);
            b.choice(label, s.ui_language == choice, MenuAction::Language(choice));
        }
    });
    // View > Theme: System / Light / Dark, applied and saved immediately.
    let theme = *app.appearance_value(|s| &s.theme);
    b.sub(app.t("menu.theme", "介面主題"), |b| {
        for (choice, label) in app.theme_choices() {
            b.choice(label, theme == choice, MenuAction::Theme(choice));
        }
        b.sep();
        b.item(C::EditTheme);
    });
    b.sub(app.t("menu.toolbars", "工具列"), |b| {
        b.check(C::ToggleToolbar, s.show_toolbar);
        if !app.menubar_is_native() {
            b.check(C::ToggleMenubar, s.show_menubar);
        }
        b.check(C::ToggleStatusbar, s.show_statusbar);
    });
    b.check(C::ToggleFileView, s.show_file_view);
    // 運行輸出面板也能像文件視圖一樣手動顯示/隱藏；執行腳本時會自動打開。
    b.check(C::ToggleScriptOutput, app.runner.show);
    b.check(C::FullScreen, app.fullscreen);
    b.check(C::AlwaysOnTop, s.always_on_top);
    b.check(C::PostIt, app.post_it);
}

/// Text / Column / Hex mode; text and column are unavailable for hex-only (binary) files.
fn edit_mode_items(b: &mut MenuBuilder) {
    let mode = b.app.doc().mode;
    let hex_only = b.app.doc().hex_only;
    b.cmd(C::TextMode, !hex_only, Some(mode == EditMode::Text));
    b.cmd(C::ColumnMode, !hex_only, Some(mode == EditMode::Column));
    b.check(C::HexMode, mode == EditMode::Hex);
}

fn encoding_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let enc_name = app.doc().encoding.name();
    b.sub(
        app.tf("menu.encoding", "編碼：{q}", None, Some(enc_name)),
        |b| {
            for &e in COMMON_ENCODINGS {
                b.choice(e, e == enc_name, MenuAction::Encoding(e));
            }
            b.sep();
            b.sub(app.t("menu.all_encodings", "所有編碼"), |b| {
                for &e in ALL_ENCODINGS {
                    b.choice(e, e == enc_name, MenuAction::Encoding(e));
                }
            });
        },
    );
}

fn syntax_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let syn = &app.doc().syntax;
    b.sub(
        app.tf("menu.syntax", "語法類型：{q}", None, Some(syn)),
        |b| {
            for name in syntax::syntax_names() {
                b.choice(name.clone(), name == *syn, MenuAction::Syntax(name));
            }
        },
    );
}

/// View > Font: family, size, zoom and fixed-width mode.
fn font_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let s = &app.settings;
    let fam = if s.font_family.is_empty() {
        &app.fonts.editor_family
    } else {
        &s.font_family
    };
    b.sub(
        app.tf("menu.font_name", "字型名稱：{q}", None, Some(fam)),
        |b| {
            type Group = (&'static str, fn(char) -> bool);
            let groups: [Group; 7] = [
                ("[@]", |c| c == '@'),
                ("[ABCDE]", |c| ('A'..='E').contains(&c)),
                ("[FGHIJ]", |c| ('F'..='J').contains(&c)),
                ("[KLMNO]", |c| ('K'..='O').contains(&c)),
                ("[PQRST]", |c| ('P'..='T').contains(&c)),
                ("[UVWXYZ]", |c| ('U'..='Z').contains(&c)),
                (app.t("menu.other", "[其他]"), |c| {
                    !c.is_ascii_alphabetic() && c != '@'
                }),
            ];
            for (label, pred) in groups {
                b.sub(label, |b| {
                    for f in &app.fonts.families {
                        let first = f.chars().next().unwrap_or(' ').to_ascii_uppercase();
                        if pred(first) {
                            b.choice(f.clone(), f == fam, MenuAction::FontFamily(f.clone()));
                        }
                    }
                });
            }
        },
    );
    let size_label = app.tf(
        "menu.font_size",
        "字型大小：{q}",
        None,
        Some(&s.font_size.to_string()),
    );
    b.sub(size_label, |b| {
        for n in 1..=72u32 {
            b.choice(
                n.to_string(),
                s.font_size as u32 == n,
                MenuAction::FontSize(n),
            );
        }
    });
    b.item(C::SetFont);
    b.sep();
    b.item(C::ZoomIn);
    b.item(C::ZoomOut);
    b.sep();
    b.check(C::FixedWidthMode, s.fixed_width);
}

/// View > Layout: word wrap, tab width, line spacing and text direction.
fn layout_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let s = &app.settings;
    b.check(C::NoWrap, s.wrap_mode == WrapMode::NoWrap);
    b.check(C::WrapByWindow, s.wrap_mode == WrapMode::ByWindow);
    b.check(C::WrapByColumn, s.wrap_mode == WrapMode::ByColumn);
    b.sep();
    let tab_label = app.tf(
        "menu.tab_width",
        "Tab 欄數：{q}",
        None,
        Some(&s.tab_size.to_string()),
    );
    b.sub(tab_label, |b| {
        for n in 1..=16 {
            b.choice(n.to_string(), s.tab_size == n, MenuAction::TabSize(n));
        }
    });
    let spacing_label = app.tf(
        "menu.line_spacing",
        "行距：{q}%",
        None,
        Some(&s.line_spacing.to_string()),
    );
    b.sub(spacing_label, |b| {
        for n in (100..=250).step_by(5) {
            b.choice(
                format!("{n}%"),
                s.line_spacing == n,
                MenuAction::LineSpacing(n),
            );
        }
    });
    b.sep();
    b.check(C::RightToLeft, s.right_to_left);
    b.check(C::TypewriterMode, s.typewriter_mode);
}

/// View > Show: gutter and guides, invisible characters, highlights and spell check.
fn show_menu(b: &mut MenuBuilder) {
    let s = &b.app.settings;
    b.check(C::DisplayLineNumber, s.show_line_numbers);
    b.check(C::DisplayBookmark, s.show_bookmarks);
    b.check(C::Display80ColHint, s.show_col_hint);
    b.check(C::ShowRuler, s.show_ruler);
    b.sep();
    b.check(C::ShowEndOfLine, s.show_eol);
    b.check(C::ShowTabChar, s.show_tab);
    b.check(C::ShowSpaceChar, s.show_space);
    b.check(C::ShowAllChar, s.show_eol && s.show_tab && s.show_space);
    b.sep();
    b.check(C::MarkActiveLine, s.mark_active_line);
    b.check(C::MarkBracePair, s.mark_brace_pair);
    b.check(C::SpellCheck, s.spell_check);
}

fn macro_menu(b: &mut MenuBuilder) {
    let app = b.app;
    let rec = app.macros.recording;
    let has = !app.macros.steps.is_empty();
    b.item(C::RunTempMacro);
    b.item(C::LoadMacro);
    b.sep();
    b.item_enabled(C::StartRecMacro, !rec);
    b.item_enabled(C::StopRecMacro, rec);
    b.item_enabled(C::PlayRecMacro, !rec && has);
    b.item_enabled(C::SaveRecMacro, !rec && has);
    b.sep();
    b.sub(app.t("menu.local_macros", "本機巨集清單"), |b| {
        b.item(C::EditMacroFile);
        b.sep();
        let list = super::macros::list_macros();
        if list.is_empty() {
            b.note(app.t("menu.no_macros", "（尚無已儲存的巨集）"));
        }
        for p in list {
            let name = p
                .file_stem()
                .map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_default();
            b.action(name, true, None, MenuAction::LoadMacro(p));
        }
    });
}

fn tools_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::Options);
    b.sep();
    b.item(C::RunScript);
    b.sep();
    b.item(C::CompareFiles);
    b.item(C::CompareBinary);
    b.sep();
    b.item(C::FileAssociation);
    b.item(C::SourceFormatter);
    b.item(C::PurgeHistories);
    b.sep();
    let can_bom = encoding::supports_bom(app.doc().encoding);
    let bom_state = if app.doc().has_bom {
        app.t("menu.bom_yes", "有")
    } else {
        app.t("menu.bom_no", "無")
    };
    b.sub(
        app.tf("menu.bom", "Unicode BOM：{q}", None, Some(bom_state)),
        |b| {
            b.item_enabled(C::ToggleBOM, can_bom);
        },
    );
    b.sep();
    let nl = app.doc().newline;
    let nl_name = match nl {
        NewLineFormat::Dos => "CRLF",
        NewLineFormat::Unix => "LF",
        NewLineFormat::Mac => "CR",
    };
    b.sub(
        app.tf(
            "menu.newline",
            "換行字元（檔案格式）：{q}",
            None,
            Some(nl_name),
        ),
        |b| {
            b.check(C::ConvertToDOS, nl == NewLineFormat::Dos);
            b.check(C::ConvertToMac, nl == NewLineFormat::Mac);
            b.check(C::ConvertToUNIX, nl == NewLineFormat::Unix);
        },
    );
    b.sub(
        app.tf(
            "menu.newline_enter",
            "按 Enter 插入的換行字元：{q}",
            None,
            Some(nl_name),
        ),
        |b| {
            b.note(app.t(
                "menu.newline_same",
                "本程式整份文件使用同一種換行字元，此設定與上方的檔案格式相同。",
            ));
            b.check(C::InsertDOS, nl == NewLineFormat::Dos);
            b.check(C::InsertMac, nl == NewLineFormat::Mac);
            b.check(C::InsertUNIX, nl == NewLineFormat::Unix);
        },
    );
    b.sep();
    b.item(C::ConvertEncoding);
    b.sep();
    b.sub(app.t("menu.chinese", "簡繁轉換"), |b| {
        b.check(C::ChineseSafeMode, app.chinese_safe);
        b.sep();
        for c in [
            C::Simp2TradChinese,
            C::Trad2SimpChinese,
            C::Kanji2TradChinese,
            C::Kanji2SimpChinese,
            C::Chinese2Kanji,
        ] {
            b.item(c);
        }
        b.sep();
        for c in [
            C::Simp2TradClipboard,
            C::Trad2SimpClipboard,
            C::Kanji2TradClipboard,
            C::Kanji2SimpClipboard,
            C::Chinese2KanjiClipboard,
        ] {
            b.item(c);
        }
    });
    b.sep();
    b.sub(app.t("menu.convert", "文字轉換／格式化"), |b| {
        b.item(C::Markdown2Html);
        b.item(C::Html2PlainText);
        b.sep();
        b.item(C::AstyleFormat);
        b.item(C::XmlFormat);
        b.item(C::JsonFormat);
        b.item(C::DprintFormat);
    });
    b.sep();
    b.item(C::WordCount);
}

fn window_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::ToggleWindow);
    b.item(C::PreviousWindow);
    b.item(C::NextWindow);
    b.item(C::WindowList);
    b.sep();
    for (i, (index, preview)) in app.tab_pages().into_iter().enumerate() {
        let doc = &app.tabs[index].doc;
        let suffix = if preview {
            format!(" — {}", app.t("md.title", "Markdown 預覽"))
        } else {
            String::new()
        };
        let name = format!(
            "{} {}{}{}",
            i + 1,
            doc.display_name(),
            if doc.is_modified() { " *" } else { "" },
            suffix
        );
        let current = index == app.active && preview == app.is_preview_tab();
        b.choice(name, current, MenuAction::ActivatePage(i));
    }
}

fn help_menu(b: &mut MenuBuilder) {
    let app = b.app;
    b.item(C::KeyboardShortcuts);
    b.sep();
    let busy = app.updates.is_checking();
    b.action(
        app.t("updates.check", "檢查更新"),
        !busy,
        None,
        MenuAction::CheckUpdates,
    );
    b.choice(
        app.t("updates.auto", "自動檢查更新（每日）"),
        app.settings.auto_check_updates,
        MenuAction::AutoCheckUpdates,
    );
    b.item(C::About);
}

impl App {
    /// 可勾選的命令項目
    fn check(&mut self, ui: &mut egui::Ui, c: C, checked: bool) {
        let sc = self.shortcut_text(c, ui.ctx());
        if ui
            .add(Button::new(check_label(checked, &self.cmd_text(c))).shortcut_text(sc))
            .clicked()
        {
            self.pending.push(c);
            ui.close();
        }
    }

    /// 原生選單列（非 Windows 平台仍在用；Windows 上選單已移進自繪標題欄）。
    #[cfg_attr(windows, allow(dead_code))]
    pub fn menu_bar(&mut self, ui: &mut egui::Ui) {
        egui::MenuBar::new().ui(ui, |ui| {
            self.menus(ui);
            // Zoom, theme and quick search sit at the right end of the menu bar, so the toolbar
            // stays a single row of icons. Below this width they would overlap the menus. They do
            // not depend on the toolbar being shown, or hiding it would remove the theme toggle.
            if ui.available_width() >= QUICK_CONTROLS_WIDTH {
                self.quick_in_menubar = true;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    self.quick_controls(ui, true)
                });
            }
        });
    }

    /// The eight top-level menus with their builders.
    fn top_menus(&self) -> [(&'static str, BuildMenu); 8] {
        [
            (self.t("menu.file", "檔案(F)"), file_menu),
            (self.t("menu.edit", "編輯(E)"), edit_menu),
            (self.t("menu.search", "搜尋(S)"), search_menu),
            (self.t("menu.view", "檢視(V)"), view_menu),
            (self.t("menu.macro", "巨集(M)"), macro_menu),
            (self.t("menu.tools", "工具(T)"), tools_menu),
            (self.t("menu.window", "視窗(W)"), window_menu),
            (self.t("menu.help", "說明(H)"), help_menu),
        ]
    }

    fn menu_nodes(&self, ctx: Option<&egui::Context>, build: BuildMenu) -> Vec<MenuNode> {
        let mut builder = MenuBuilder {
            app: self,
            ctx,
            out: Vec::new(),
        };
        build(&mut builder);
        builder.out
    }

    /// 八個下拉選單本体（不含容器與右側快捷控制項），供原生選單列與 Windows 自繪標題欄共用。
    /// A menu's model is built only while it is open.
    pub fn menus(&mut self, ui: &mut egui::Ui) {
        let mut picked = None;
        for (title, build) in self.top_menus() {
            menu(ui, title, |ui| {
                let nodes = self.menu_nodes(Some(ui.ctx()), build);
                draw_menu_nodes(ui, &nodes, &mut picked);
            });
        }
        if let Some(action) = picked {
            self.run_menu_action(ui.ctx(), action);
        }
    }

    /// The whole menu model for a native menu bar, without shortcut text; on macOS the
    /// application menu comes first.
    #[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
    pub(crate) fn native_menu_model(&self) -> Vec<MenuNode> {
        let mut out = Vec::new();
        #[cfg(target_os = "macos")]
        out.push(MenuNode::Sub {
            label: "MadEdit".to_string(),
            children: self.menu_nodes(None, app_menu),
        });
        for (title, build) in self.top_menus() {
            out.push(MenuNode::Sub {
                label: plain_label(title),
                children: self.menu_nodes(None, build),
            });
        }
        out
    }

    /// Whether the system menu bar replaces the in-window one (macOS).
    pub(super) fn menubar_is_native(&self) -> bool {
        #[cfg(target_os = "macos")]
        return self.native_menu.is_some();
        #[cfg(not(target_os = "macos"))]
        false
    }

    /// Runs a menu item chosen in the egui or the native menus.
    pub(crate) fn run_menu_action(&mut self, ctx: &egui::Context, action: MenuAction) {
        match action {
            MenuAction::Cmd(c) => self.pending.push(c),
            MenuAction::OpenRecent(path) => {
                self.open_path(&path);
            }
            MenuAction::Encoding(name) => self.reinterpret(name),
            MenuAction::Syntax(name) => {
                let doc = self.doc_mut();
                doc.syntax = name;
                doc.syntax_cache.clear();
            }
            MenuAction::FontFamily(family) => {
                self.settings.font_family = family;
                self.save_settings();
            }
            MenuAction::FontSize(n) => {
                self.settings.font_size = n as f32;
                self.save_settings();
            }
            MenuAction::TabSize(n) => {
                self.settings.tab_size = n;
                self.save_settings();
            }
            MenuAction::LineSpacing(n) => {
                self.settings.line_spacing = n;
                self.save_settings();
            }
            MenuAction::Language(choice) => {
                self.settings.ui_language = choice;
                let _ = self.settings.save();
            }
            MenuAction::Theme(choice) => self.set_theme(ctx, choice),
            MenuAction::CheckUpdates => self.start_update_check(ctx, true),
            MenuAction::AutoCheckUpdates => {
                self.settings.auto_check_updates = !self.settings.auto_check_updates;
                self.save_settings();
            }
            MenuAction::LoadMacro(path) => self.load_macro_file(&path),
            MenuAction::ActivatePage(page) => self.activate_page(page),
            #[cfg(target_os = "macos")]
            MenuAction::System(_) => {}
        }
    }

    /// Runs the items chosen in the native menu since the last frame, before the frame's
    /// pending commands.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn poll_native_menu(&mut self, ctx: &egui::Context, _frame: &eframe::Frame) {
        let Some(native) = self.native_menu.as_mut() else {
            return;
        };
        #[cfg(target_os = "linux")]
        native.register_window(_frame);
        let actions = native.take_actions();
        // Commands run in `ui`, which eframe skips while the window is minimized.
        if !actions.is_empty() && ctx.input(|i| i.viewport().minimized) == Some(true) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        }
        for action in actions {
            self.run_menu_action(ctx, action);
        }
    }

    /// Keeps the native menu in step with the app state, at the end of a frame. The model is
    /// rebuilt at most every `NATIVE_MENU_REFRESH` seconds; a skipped refresh schedules a
    /// repaint, so the last change still reaches the native menu.
    #[cfg(any(target_os = "macos", target_os = "linux"))]
    pub(super) fn refresh_native_menu(&mut self, ctx: &egui::Context) {
        const NATIVE_MENU_REFRESH: f64 = 0.5;
        if self.native_menu.is_none() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let wait = self.native_menu_synced + NATIVE_MENU_REFRESH - now;
        if wait > 0.0 {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(wait));
            return;
        }
        self.native_menu_synced = now;
        let model = self.native_menu_model();
        if let Some(native) = self.native_menu.as_mut() {
            native.update(model);
        }
    }

    /// Font zoom, theme switch and quick search. `rtl` is set inside a right-to-left layout,
    /// where widgets are placed from the right edge and must therefore be added in reverse.
    pub(super) fn quick_controls(&mut self, ui: &mut egui::Ui, rtl: bool) {
        let zoom_out = ("A−", self.t("zoom.out", "縮小字型"), C::ZoomOut);
        let zoom_in = ("A+", self.t("zoom.in", "放大字型"), C::ZoomIn);
        let size = self.editor_font_size().to_string();
        let mut zooms = [zoom_out, zoom_in];
        let mut parts = [0, 1, 2];
        if rtl {
            zooms.reverse();
            parts.reverse();
        }
        let quick = self.t("find.quick", "快速尋找");
        for part in parts.into_iter() {
            match part {
                0 => {
                    for (i, (label, tip, c)) in zooms.into_iter().enumerate() {
                        if i == 1 {
                            ui.label(&size);
                        }
                        // 閒置時底色透明（深淺主題都與標題欄底色融為一體），保留邊框與懸停高亮。
                        ui.scope(|ui| {
                            ui.style_mut().visuals.widgets.inactive.weak_bg_fill =
                                egui::Color32::TRANSPARENT;
                            if form::icon_button(ui, Button::new(label), tip, tip).clicked() {
                                self.pending.push(c);
                            }
                        });
                    }
                }
                1 => self.theme_toggle(ui),
                _ => {
                    // The query is shared with the find window's multiline box. A single-line
                    // field cannot show line breaks: it displays them as `\n` and is read-only
                    // then, since writing the display text back would turn each break into `\n`.
                    let multiline = self.find.query.contains(['\n', '\r']);
                    let shown = super::find::shown_one_line(&self.find.query);
                    let mut read_only = shown.as_str();
                    let mut quick_query = shown.clone();
                    let buf: &mut dyn egui::TextBuffer = if multiline {
                        &mut read_only
                    } else {
                        &mut quick_query
                    };
                    let resp = ui.add(
                        egui::TextEdit::singleline(buf)
                            .desired_width(140.0)
                            .hint_text(quick),
                    );
                    if resp.changed() && !multiline {
                        self.find.query = quick_query;
                    }
                    if resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        let back = ui.input(|i| i.modifiers.shift);
                        self.find_next(back);
                        resp.request_focus();
                    }
                    // 與查找／取代浮窗同一套歷史下拉（chevron 疊在框內右端）
                    let tip = self.t("find.history", "尋找歷史");
                    let remove = self.t("find.history_remove", "移除此紀錄");
                    let clear = self.t("find.history_clear", "清空搜尋紀錄");
                    match super::find::history_chevron_dropdown(
                        ui,
                        "quick-history",
                        resp.rect,
                        &mut self.find.quick_history_open,
                        &self.settings.recent_finds,
                        &tip,
                        &remove,
                        &clear,
                    ) {
                        super::find::HistAction::Pick(h) => self.find.query = h,
                        super::find::HistAction::Remove(h) => {
                            self.settings.recent_finds.retain(|x| *x != h)
                        }
                        super::find::HistAction::Clear => self.settings.recent_finds.clear(),
                        super::find::HistAction::None => {}
                    }
                }
            }
        }
    }

    /// Theme choices with their translated labels for the View menu.
    fn theme_choices(&self) -> [(ThemeChoice, &'static str); 3] {
        [
            (ThemeChoice::System, self.t("opt.theme_system", "跟隨系統")),
            (ThemeChoice::Light, self.t("opt.theme_light", "淺色")),
            (ThemeChoice::Dark, self.t("opt.theme_dark", "深色")),
        ]
    }

    /// One icon button that switches between the light and dark themes. The icon shows the
    /// theme in use (also when following the system), and the tooltip / accessible label name
    /// it and the theme a click switches to.
    fn theme_toggle(&mut self, ui: &mut egui::Ui) {
        let dark = App::is_dark(ui.ctx());
        let (light_name, dark_name) = (
            self.t("opt.theme_light", "淺色"),
            self.t("opt.theme_dark", "深色"),
        );
        let (current, next) = if dark {
            (dark_name, light_name)
        } else {
            (light_name, dark_name)
        };
        let mut label = self.tf("tb.theme_toggle", "介面主題：{q}", None, Some(current));
        // A click ends following the system, so say when that is what happens now.
        if *self.appearance_value(|s| &s.theme) == ThemeChoice::System {
            label = format!("{label} · {}", self.t("opt.theme_system", "跟隨系統"));
        }
        let tip = format!(
            "{label}\n{}",
            self.tf("tb.theme_next", "按一下切換為「{q}」", None, Some(next))
        );
        let side = ui.spacing().interact_size.y;
        let (rect, resp) = ui.allocate_exact_size(egui::vec2(side, side), egui::Sense::click());
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
        if ui.is_rect_visible(rect) {
            let visuals = ui.style().interact(&resp);
            if resp.hovered() || resp.has_focus() {
                ui.painter().rect(
                    rect,
                    visuals.corner_radius,
                    visuals.bg_fill,
                    visuals.bg_stroke,
                    egui::StrokeKind::Inside,
                );
            }
            paint_theme_icon(
                ui.painter(),
                rect.center(),
                side * 0.32,
                visuals.fg_stroke.color,
                dark,
            );
        }
        if resp.on_hover_text(tip).clicked() {
            self.toggle_theme(ui.ctx());
        }
    }

    /// 以指定編碼重新解碼目前文件
    pub fn reinterpret(&mut self, name: &str) {
        let Some(enc) = encoding::encoding_for_name(name) else {
            return;
        };
        if self.doc().hex_only {
            self.doc_mut().encoding = enc;
            return;
        }
        if self.doc().is_modified() && self.doc().has_decode_error {
            self.message(
                "無法重新解碼",
                "文件已修改且原本解碼有誤，無法取得原始位元組；請先重新載入檔案。",
            );
            return;
        }
        let was_hex = self.doc().mode == EditMode::Hex;
        if was_hex {
            self.doc_mut().encoding = enc;
            return;
        }
        match self.doc_mut().reinterpret(enc) {
            Ok(()) => {
                let msg = if self.doc().has_decode_error {
                    format!("以 {name} 解碼時有無法辨識的位元組")
                } else {
                    format!("已改用 {name} 解碼")
                };
                self.set_status(msg);
            }
            Err(e) => self.message("無法重新解碼", e),
        }
    }

    pub fn toolbar(&mut self, ui: &mut egui::Ui) {
        let custom_items = self.appearance_value(|s| &s.toolbar_items).clone();
        let resp = ui
            .horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 2.0;
                let wrap = self.settings.wrap_mode;
                let mut any_group_drawn = false;
                for group in TOOLBAR_GROUPS {
                    let mut active_cmds: Vec<(&str, C, Option<bool>)> = Vec::new();
                    let mut show_edit_modes = false;
                    for entry in group.items {
                        if !toolbar_item_enabled(&custom_items, entry.id()) {
                            continue;
                        }
                        match *entry {
                            ToolbarEntry::Cmd { icon, cmd, .. } => {
                                let selected = match cmd {
                                    C::NoWrap => Some(wrap == WrapMode::NoWrap),
                                    C::WrapByWindow => Some(wrap == WrapMode::ByWindow),
                                    C::WrapByColumn => Some(wrap == WrapMode::ByColumn),
                                    _ => None,
                                };
                                active_cmds.push((icon, cmd, selected));
                            }
                            ToolbarEntry::EditModes => show_edit_modes = true,
                        }
                    }
                    if active_cmds.is_empty() && !show_edit_modes {
                        continue;
                    }
                    if any_group_drawn {
                        ui.separator();
                    }
                    if !active_cmds.is_empty() {
                        self.icon_group(ui, &active_cmds);
                    }
                    if show_edit_modes {
                        self.edit_mode_group(ui);
                    }
                    any_group_drawn = true;
                }
                if !self.quick_in_menubar {
                    if any_group_drawn {
                        ui.separator();
                    }
                    self.quick_controls(ui, false);
                }
            })
            .response;
        resp.context_menu(|ui| {
            ui.set_min_width(SUBMENU_MIN_WIDTH);
            let s = self.settings.clone();
            self.check(ui, C::ToggleToolbar, s.show_toolbar);
            if !self.menubar_is_native() {
                self.check(ui, C::ToggleMenubar, s.show_menubar);
            }
            self.check(ui, C::ToggleStatusbar, s.show_statusbar);
            ui.separator();
            if ui
                .button(self.t("toolbar.customize", "自訂工具列…"))
                .clicked()
            {
                let mut st = super::dialogs::OptionsState::default();
                st.tab = super::dialogs::OPTIONS_TOOLBAR_TAB;
                self.dialog = Some(super::dialogs::Dialog::Options(Box::new(st)));
                ui.close();
            }
        });
    }

    /// One group of toolbar icons, separated from its neighbours by a divider.
    fn icon_group(&mut self, ui: &mut egui::Ui, group: &[(&str, C, Option<bool>)]) {
        let can_undo = self.doc().can_undo();
        let can_redo = self.doc().can_redo();
        let is_md = self.doc().is_markdown();
        let icon_px = self.appearance_value(|s| &s.toolbar_icon_size).px();
        for &(icon, c, selected) in group {
            let Some((light, dark)) = self.icons.get(icon) else {
                continue;
            };
            let tex = if ui.visuals().dark_mode { dark } else { light };
            let img = egui::Image::new((tex.id(), egui::vec2(icon_px, icon_px)));
            let mut btn = Button::image(img).frame_when_inactive(false);
            if let Some(sel) = selected {
                btn = btn.selected(sel);
            }
            let enabled = match c {
                C::Undo => can_undo,
                C::Redo => can_redo,
                C::PreviewMarkdown => is_md,
                _ => true,
            };
            let sc = self.shortcut_text(c, ui.ctx());
            let tip = if sc.is_empty() {
                self.cmd_text(c)
            } else {
                format!("{} ({sc})", self.cmd_text(c))
            };
            // Announced without the menu's "(&F)" mnemonic and trailing "...".
            let name = plain_label(&self.cmd_text(c));
            if ui
                .add_enabled_ui(enabled, |ui| form::icon_button(ui, btn, &tip, &name))
                .inner
                .clicked()
            {
                self.pending.push(c);
            }
        }
    }

    /// The text / column / hex edit modes as one three-way choice, so the toolbar shows which
    /// one is in use instead of three unrelated buttons.
    fn edit_mode_group(&mut self, ui: &mut egui::Ui) {
        let mode = self.doc().mode;
        let icon_px = self.appearance_value(|s| &s.toolbar_icon_size).px();
        let choices = [
            (C::TextMode, EditMode::Text, "textmode"),
            (C::ColumnMode, EditMode::Column, "columnmode"),
            (C::HexMode, EditMode::Hex, "hexmode"),
        ];
        let mut items = Vec::with_capacity(choices.len());
        for &(c, m, icon) in &choices {
            let Some((light, dark)) = self.icons.get(icon) else {
                return;
            };
            let tex = if ui.visuals().dark_mode { dark } else { light };
            let sc = self.shortcut_text(c, ui.ctx());
            let tip = if sc.is_empty() {
                self.cmd_text(c)
            } else {
                format!("{} ({sc})", self.cmd_text(c))
            };
            items.push(form::IconChoice {
                image: egui::Image::new((tex.id(), egui::vec2(icon_px, icon_px))),
                tip,
                name: plain_label(&self.cmd_text(c)),
                selected: mode == m,
            });
        }
        if let Some(index) = form::icon_choices(ui, &items, icon_px) {
            self.pending.push(choices[index].0);
        }
    }
}

/// One customizable entry in the toolbar.
#[derive(Clone, Copy)]
pub(super) enum ToolbarEntry {
    Cmd {
        id: &'static str,
        icon: &'static str,
        cmd: C,
    },
    /// Three-way Text / Column / Hex edit mode toggle strip.
    EditModes,
}

impl ToolbarEntry {
    pub(super) const fn id(self) -> &'static str {
        match self {
            Self::Cmd { id, .. } => id,
            Self::EditModes => "edit_modes",
        }
    }

    pub(super) const fn icon(self) -> &'static str {
        match self {
            Self::Cmd { icon, .. } => icon,
            Self::EditModes => "textmode",
        }
    }
}

/// A logical group of toolbar entries; non-empty adjacent groups are separated by dividers.
pub(super) struct ToolbarGroup {
    pub(super) key: &'static str,
    pub(super) fallback: &'static str,
    pub(super) items: &'static [ToolbarEntry],
}

pub(super) const TOOLBAR_GROUPS: &[ToolbarGroup] = &[
    ToolbarGroup {
        key: "opt.tb.group.file",
        fallback: "檔案",
        items: &[
            ToolbarEntry::Cmd {
                id: "new",
                icon: "new",
                cmd: C::New,
            },
            ToolbarEntry::Cmd {
                id: "fileopen",
                icon: "fileopen",
                cmd: C::Open,
            },
            ToolbarEntry::Cmd {
                id: "filesave",
                icon: "filesave",
                cmd: C::Save,
            },
            ToolbarEntry::Cmd {
                id: "saveall",
                icon: "saveall",
                cmd: C::SaveAll,
            },
            ToolbarEntry::Cmd {
                id: "fileclose",
                icon: "fileclose",
                cmd: C::Close,
            },
            ToolbarEntry::Cmd {
                id: "closeall",
                icon: "closeall",
                cmd: C::CloseAll,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.print",
        fallback: "列印",
        items: &[ToolbarEntry::Cmd {
            id: "print",
            icon: "print",
            cmd: C::Print,
        }],
    },
    ToolbarGroup {
        key: "opt.tb.group.history",
        fallback: "復原／重做",
        items: &[
            ToolbarEntry::Cmd {
                id: "undo",
                icon: "undo",
                cmd: C::Undo,
            },
            ToolbarEntry::Cmd {
                id: "redo",
                icon: "redo",
                cmd: C::Redo,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.clipboard",
        fallback: "剪貼簿",
        items: &[
            ToolbarEntry::Cmd {
                id: "cut",
                icon: "cut",
                cmd: C::Cut,
            },
            ToolbarEntry::Cmd {
                id: "copy",
                icon: "copy",
                cmd: C::Copy,
            },
            ToolbarEntry::Cmd {
                id: "paste",
                icon: "paste",
                cmd: C::Paste,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.format",
        fallback: "縮排與註解",
        items: &[
            ToolbarEntry::Cmd {
                id: "indent",
                icon: "indent",
                cmd: C::IncreaseIndent,
            },
            ToolbarEntry::Cmd {
                id: "unindent",
                icon: "unindent",
                cmd: C::DecreaseIndent,
            },
            ToolbarEntry::Cmd {
                id: "comment",
                icon: "comment",
                cmd: C::Comment,
            },
            ToolbarEntry::Cmd {
                id: "uncomment",
                icon: "uncomment",
                cmd: C::Uncomment,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.search",
        fallback: "搜尋與跳轉",
        items: &[
            ToolbarEntry::Cmd {
                id: "find",
                icon: "find",
                cmd: C::Find,
            },
            ToolbarEntry::Cmd {
                id: "findnext",
                icon: "findnext",
                cmd: C::FindNext,
            },
            ToolbarEntry::Cmd {
                id: "findprev",
                icon: "findprev",
                cmd: C::FindPrevious,
            },
            ToolbarEntry::Cmd {
                id: "replace",
                icon: "replace",
                cmd: C::Replace,
            },
            ToolbarEntry::Cmd {
                id: "goposition",
                icon: "goposition",
                cmd: C::GoToLine,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.wrap",
        fallback: "換行模式",
        items: &[
            ToolbarEntry::Cmd {
                id: "nowrap",
                icon: "nowrap",
                cmd: C::NoWrap,
            },
            ToolbarEntry::Cmd {
                id: "wrapbywin",
                icon: "wrapbywin",
                cmd: C::WrapByWindow,
            },
            ToolbarEntry::Cmd {
                id: "wrapbycol",
                icon: "wrapbycol",
                cmd: C::WrapByColumn,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.mode",
        fallback: "編輯模式",
        items: &[ToolbarEntry::EditModes],
    },
    ToolbarGroup {
        key: "opt.tb.group.bookmarks",
        fallback: "書籤",
        items: &[
            ToolbarEntry::Cmd {
                id: "bookmark_toggle",
                icon: "bookmark_toggle",
                cmd: C::ToggleBookmark,
            },
            ToolbarEntry::Cmd {
                id: "bookmark_next",
                icon: "bookmark_next",
                cmd: C::NextBookmark,
            },
            ToolbarEntry::Cmd {
                id: "bookmark_prev",
                icon: "bookmark_prev",
                cmd: C::PreviousBookmark,
            },
            ToolbarEntry::Cmd {
                id: "bookmark_clear",
                icon: "bookmark_clear",
                cmd: C::ClearAllBookmarks,
            },
        ],
    },
    ToolbarGroup {
        key: "opt.tb.group.preview",
        fallback: "預覽",
        items: &[ToolbarEntry::Cmd {
            id: "preview",
            icon: "preview",
            cmd: C::PreviewMarkdown,
        }],
    },
];

/// Compact preset: the most frequently used actions so larger toolbar icons fit comfortably.
const TOOLBAR_COMPACT_IDS: &[&str] = &[
    "new",
    "fileopen",
    "filesave",
    "undo",
    "redo",
    "cut",
    "copy",
    "paste",
    "find",
    "edit_modes",
    "preview",
];

pub(super) fn toolbar_item_enabled(items: &Option<Vec<String>>, id: &str) -> bool {
    match items {
        None => true,
        Some(list) => list.iter().any(|s| s == id),
    }
}

pub(super) fn all_toolbar_ids() -> Vec<String> {
    TOOLBAR_GROUPS
        .iter()
        .flat_map(|g| g.items.iter().map(|e| e.id().to_string()))
        .collect()
}

pub(super) fn compact_toolbar_ids() -> Vec<String> {
    TOOLBAR_COMPACT_IDS
        .iter()
        .map(|s| (*s).to_string())
        .collect()
}

pub(super) fn set_toolbar_item_enabled(items: &mut Option<Vec<String>>, id: &str, enabled: bool) {
    let list = items.get_or_insert_with(all_toolbar_ids);
    if enabled {
        if !list.iter().any(|s| s == id) {
            list.push(id.to_string());
        }
    } else {
        list.retain(|s| s != id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(label: &str, checked: Option<bool>) -> MenuNode {
        MenuNode::Item {
            label: label.to_string(),
            shortcut: String::new(),
            enabled: true,
            checked,
            action: MenuAction::Cmd(C::New),
        }
    }

    fn sub(label: &str, children: Vec<MenuNode>) -> MenuNode {
        MenuNode::Sub {
            label: label.to_string(),
            children,
        }
    }

    #[test]
    fn native_labels_drop_mnemonics_and_keep_ellipses() {
        assert_eq!(native_label("結束(X)"), "結束");
        assert_eq!(native_label("選項(O)..."), "選項…");
        assert_eq!(native_label("New (N)"), "New");
        assert_eq!(native_label("Save As..."), "Save As…");
        assert_eq!(native_label("Word Count"), "Word Count");
    }

    #[test]
    fn flatten_lists_nodes_in_pre_order() {
        let model = vec![
            sub(
                "A",
                vec![item("a1", None), sub("B", vec![item("b1", None)])],
            ),
            MenuNode::Separator,
            sub("C", vec![MenuNode::Note("n".into())]),
        ];
        let labels: Vec<&str> = flatten(&model).iter().map(|n| n.label()).collect();
        assert_eq!(labels, ["A", "a1", "B", "b1", "", "C", "n"]);
    }

    #[test]
    fn same_shape_ignores_labels_and_states_but_not_structure() {
        let model = vec![sub("A", vec![item("a", Some(false)), MenuNode::Separator])];
        let relabelled = vec![sub("Z", vec![item("z", Some(true)), MenuNode::Separator])];
        assert!(same_shape(&model, &relabelled));
        let longer = vec![sub(
            "A",
            vec![item("a", None), MenuNode::Separator, item("b", None)],
        )];
        assert!(!same_shape(&model, &longer));
        let other_kind = vec![sub("A", vec![item("a", None), MenuNode::Note("n".into())])];
        assert!(!same_shape(&model, &other_kind));
        let nested = vec![sub("A", vec![sub("a", Vec::new()), MenuNode::Separator])];
        assert!(!same_shape(&model, &nested));
    }
}
