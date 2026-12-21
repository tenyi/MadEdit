//! Finder／Dock 的開啟文件與結束程式原生事件橋接。
//!
//! winit 負責 NSApplication 的 delegate；這裡註冊開檔／結束 Apple Event 並改接
//! 原生 Quit 選單，保留視窗與輸入法機制。所有事件交給 App 處理，結束前才有機會
//! 詢問未儲存文件；啟動初期尚無 egui Context 時先排隊。
//!
//! `NativeMenu` builds the system menu bar from the shared menu model (`app::menus`).

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::Mutex;

use eframe::egui;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::{AnyThread, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDidFinishLaunchingNotification,
    NSApplicationWillFinishLaunchingNotification, NSColor, NSControlStateValueOff,
    NSControlStateValueOn, NSEventModifierFlags, NSImage, NSMenu, NSMenuItem, NSView,
};
use objc2_foundation::{
    MainThreadMarker, NSAppleEventDescriptor, NSAppleEventManager, NSData, NSNotification,
    NSNotificationCenter, NSObject, NSObjectProtocol, NSString,
};

use crate::app::commands::C;
use crate::app::menus::{MenuAction, MenuNode, SystemItem, flatten, same_shape};

// Apple Event 四字元代碼：核心事件、開啟文件、直接參數。
const CORE_EVENT: u32 = u32::from_be_bytes(*b"aevt");
const OPEN_DOCUMENTS: u32 = u32::from_be_bytes(*b"odoc");
const QUIT_APPLICATION: u32 = u32::from_be_bytes(*b"quit");
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

#[derive(Default)]
pub struct TitlebarTint {
    applied: Option<[u8; 3]>,
    original: Option<(Retained<NSColor>, bool)>,
}

impl TitlebarTint {
    /// Let the window background show through its native title bar for custom palettes.
    /// Switching back to the default palette restores AppKit's original decoration.
    pub fn update(&mut self, frame: &eframe::Frame, panel: Option<[u8; 3]>) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if self.applied == panel || MainThreadMarker::new().is_none() {
            return;
        }
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
            return;
        };
        // The borrowed window handle keeps its NSView valid for this call on the main thread.
        let view = unsafe { handle.ns_view.cast::<NSView>().as_ref() };
        let Some(window) = view.window() else { return };
        if let Some([r, g, b]) = panel {
            self.original.get_or_insert_with(|| {
                (
                    window.backgroundColor(),
                    window.titlebarAppearsTransparent(),
                )
            });
            let srgb = |channel| f64::from(channel) / 255.0;
            let color = NSColor::colorWithSRGBRed_green_blue_alpha(srgb(r), srgb(g), srgb(b), 1.0);
            window.setBackgroundColor(Some(&color));
            window.setTitlebarAppearsTransparent(true);
        } else if let Some((color, transparent)) = self.original.take() {
            window.setTitlebarAppearsTransparent(transparent);
            window.setBackgroundColor(Some(&color));
        }
        self.applied = panel;
    }
}

struct OpenState {
    paths: Vec<PathBuf>,
    context: Option<egui::Context>,
    quit_requested: bool,
    /// Tags of the native menu items clicked since the last frame.
    menu_clicks: Vec<isize>,
}

static OPEN_STATE: Mutex<OpenState> = Mutex::new(OpenState {
    paths: Vec::new(),
    context: None,
    quit_requested: false,
    menu_clicks: Vec::new(),
});

thread_local! {
    // NSAppleEventManager 不保證持有 handler；明確保留至主執行緒結束。
    static HANDLER: RefCell<Option<Retained<OpenDocumentsHandler>>> = const { RefCell::new(None) };
}

define_class!(
    // 安全性：NSObject 無額外繼承要求；所有 Objective-C 呼叫限定於主執行緒。
    #[unsafe(super = NSObject)]
    #[thread_kind = MainThreadOnly]
    struct OpenDocumentsHandler;

    unsafe impl NSObjectProtocol for OpenDocumentsHandler {}

    impl OpenDocumentsHandler {
        // 原生選單的 ⌘Q 不經過 egui 鍵盤事件，必須先交給 App 的未存檔確認流程。
        #[unsafe(method(requestQuit:))]
        fn request_quit_action(&self, _sender: Option<&AnyObject>) {
            request_quit();
        }

        // A native menu item: its tag is its position in the menu model.
        #[unsafe(method(menuAction:))]
        fn menu_action(&self, sender: Option<&NSMenuItem>) {
            let Some(item) = sender else { return };
            if let Ok(mut state) = OPEN_STATE.lock() {
                state.menu_clicks.push(item.tag());
                if let Some(ctx) = &state.context {
                    ctx.request_repaint();
                }
            }
        }

        // Dock「結束」送出 Apple Event，與選單走相同的確認流程。
        #[unsafe(method(handleQuit:withReplyEvent:))]
        fn handle_quit(&self, _event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            request_quit();
        }

        // AppKit 在 finishLaunching 期間會安裝自己的核心 Apple Event 處理器。
        // will 通知在冷啟動的文件事件之前送達，did 通知則保證後續熱開檔仍用本處理器。
        #[unsafe(method(applicationLaunching:))]
        fn application_launching(&self, _notification: &NSNotification) {
            self.register();
        }

        // 安全性：簽名符合 NSAppleEventManager 的 handler selector（事件與回覆）。
        #[unsafe(method(handleOpenDocuments:withReplyEvent:))]
        fn handle_open_documents(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            let Some(list) = event.paramDescriptorForKeyword(DIRECT_OBJECT) else { return };
            let paths = paths_from_list(&list);
            if paths.is_empty() {
                return;
            }
            // 先放入佇列再喚醒繪製；不在 Cocoa 回呼中直接借用 App 的可變狀態。
            if let Ok(mut state) = OPEN_STATE.lock() {
                state.paths.extend(paths);
                if let Some(ctx) = &state.context {
                    ctx.request_repaint();
                }
            }
        }
    }
);

impl OpenDocumentsHandler {
    fn register(&self) {
        // 安全性：selector 的兩個參數皆為 NSAppleEventDescriptor，與上方實作一致。
        unsafe {
            NSAppleEventManager::sharedAppleEventManager()
                .setEventHandler_andSelector_forEventClass_andEventID(
                    self,
                    sel!(handleOpenDocuments:withReplyEvent:),
                    CORE_EVENT,
                    OPEN_DOCUMENTS,
                );
            NSAppleEventManager::sharedAppleEventManager()
                .setEventHandler_andSelector_forEventClass_andEventID(
                    self,
                    sel!(handleQuit:withReplyEvent:),
                    CORE_EVENT,
                    QUIT_APPLICATION,
                );
        }
        // winit 建立的原生 Quit 選單直接執行 terminate:，會繞過自繪介面的儲存確認。
        // App 建立時也會呼叫 register，確保 winit 完成建立選單後才改寫該項目。
        let app = NSApplication::sharedApplication(self.mtm());
        if let Some(menu) = app.mainMenu() {
            self.bridge_quit_menu(&menu);
        }
    }

    fn bridge_quit_menu(&self, menu: &NSMenu) {
        for item in menu.itemArray() {
            if item.action() == Some(sel!(terminate:)) {
                // 安全性：target 由 HANDLER 保留，requestQuit: 接受可為 nil 的 sender。
                unsafe {
                    item.setTarget(Some(self));
                    item.setAction(Some(sel!(requestQuit:)));
                }
            }
            if let Some(submenu) = item.submenu() {
                self.bridge_quit_menu(&submenu);
            }
        }
    }
}

/// 在建立 eframe 事件迴圈前呼叫，以保留 Finder 冷啟動時送來的文件。
pub fn install() {
    let mtm = MainThreadMarker::new().expect("macOS 文件事件必須在主執行緒安裝");
    // AppKit 預設事件處理器先完成初始化，再覆寫開啟文件這一種事件。
    let _app = NSApplication::sharedApplication(mtm);
    HANDLER.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        // 安全性：正確呼叫 NSObject 初始化，且 handler 的 selector 簽名如上。
        let handler: Retained<OpenDocumentsHandler> =
            unsafe { msg_send![mtm.alloc::<OpenDocumentsHandler>(), init] };
        handler.register();
        // 安全性：通知 selector 接受一個 NSNotification；觀察者由 HANDLER 保留。
        // 必須在 NSApplication::run 前訂閱，才能攔到冷啟動送來的第一批文件。
        unsafe {
            let center = NSNotificationCenter::defaultCenter();
            for name in [
                NSApplicationWillFinishLaunchingNotification,
                NSApplicationDidFinishLaunchingNotification,
            ] {
                center.addObserver_selector_name_object(
                    &handler,
                    sel!(applicationLaunching:),
                    Some(name),
                    Some(&_app),
                );
            }
        }
        *slot.borrow_mut() = Some(handler);
    });
}

/// App 建立後提供喚醒機制；啟動前已排隊的文件會在第一幀一起開啟。
pub fn attach_context(ctx: &egui::Context) {
    HANDLER.with(|slot| {
        if let Some(handler) = slot.borrow().as_ref() {
            handler.register();
        }
    });
    if let Ok(mut state) = OPEN_STATE.lock() {
        state.context = Some(ctx.clone());
    }
}

/// 由 App 的主迴圈取走待開文件，沿用一般開檔的編碼判斷與錯誤提示。
pub fn take_open_files() -> Vec<PathBuf> {
    OPEN_STATE
        .lock()
        .map(|mut state| std::mem::take(&mut state.paths))
        .unwrap_or_default()
}

fn request_quit() {
    if let Ok(mut state) = OPEN_STATE.lock() {
        state.quit_requested = true;
        if let Some(ctx) = &state.context {
            ctx.request_repaint();
        }
    }
}

/// 由 App 將原生結束請求派送為 C::Exit，完成儲存／取消確認後再關閉視窗。
pub fn take_quit_requested() -> bool {
    OPEN_STATE
        .lock()
        .map(|mut state| std::mem::take(&mut state.quit_requested))
        .unwrap_or(false)
}

/// The application's main menu, built from the menu model.
///
/// Only the standard application-menu items have key equivalents (⌘, ⌘Q ⌘H ⌥⌘H). Every
/// other shortcut stays with egui: an AppKit key equivalent would take keys such as ⌘C
/// from the text fields of dialogs before egui sees them.
pub struct NativeMenu {
    model: Vec<MenuNode>,
    /// The native item of each model node, in `flatten` order.
    items: Vec<Retained<NSMenuItem>>,
}

impl NativeMenu {
    /// Called on the main thread after `install`, whose handler receives the clicks; the
    /// menu appears with the first `update`.
    pub fn install() -> Option<Self> {
        MainThreadMarker::new()?;
        HANDLER.with(|slot| slot.borrow().is_some()).then_some(())?;
        Some(Self {
            model: Vec::new(),
            items: Vec::new(),
        })
    }

    /// Actions of the items clicked since the last call.
    pub fn take_actions(&mut self) -> Vec<MenuAction> {
        let tags = OPEN_STATE
            .lock()
            .map(|mut state| std::mem::take(&mut state.menu_clicks))
            .unwrap_or_default();
        let nodes = flatten(&self.model);
        tags.into_iter()
            .filter_map(|tag| match nodes.get(usize::try_from(tag).ok()?) {
                Some(MenuNode::Item {
                    action,
                    enabled: true,
                    ..
                }) => Some(action.clone()),
                _ => None,
            })
            .collect()
    }

    /// Shows `model`: in place when only labels and states changed, otherwise by building
    /// a new main menu.
    pub fn update(&mut self, model: Vec<MenuNode>) {
        let Some(mtm) = MainThreadMarker::new() else {
            return;
        };
        if model == self.model {
            return;
        }
        if !self.items.is_empty() && same_shape(&self.model, &model) {
            for ((old, new), item) in flatten(&self.model)
                .into_iter()
                .zip(flatten(&model))
                .zip(&self.items)
            {
                apply_state(old, new, item);
            }
        } else {
            self.rebuild(mtm, &model);
        }
        self.model = model;
    }

    fn rebuild(&mut self, mtm: MainThreadMarker, model: &[MenuNode]) {
        let Some(handler) = HANDLER.with(|slot| slot.borrow().clone()) else {
            return;
        };
        let main = new_menu(mtm, "");
        self.items.clear();
        for (i, node) in model.iter().enumerate() {
            // The first submenu is the application menu.
            self.add_node(mtm, &handler, &main, node, i == 0);
        }
        NSApplication::sharedApplication(mtm).setMainMenu(Some(&main));
    }

    fn add_node(
        &mut self,
        mtm: MainThreadMarker,
        handler: &OpenDocumentsHandler,
        menu: &NSMenu,
        node: &MenuNode,
        app_menu: bool,
    ) {
        let tag = self.items.len() as isize;
        let item = match node {
            MenuNode::Separator => NSMenuItem::separatorItem(mtm),
            MenuNode::Note(text) => {
                let item = new_item(mtm, text, None, "");
                item.setEnabled(false);
                item
            }
            MenuNode::Sub { label, children } => {
                let item = new_item(mtm, label, None, "");
                let submenu = new_menu(mtm, label);
                item.setSubmenu(Some(&submenu));
                menu.addItem(&item);
                // Pre-order: the submenu's own item comes before its children.
                self.items.push(item);
                for child in children {
                    self.add_node(mtm, handler, &submenu, child, app_menu);
                }
                return;
            }
            MenuNode::Item {
                label,
                enabled,
                checked,
                action,
                ..
            } => {
                let item = match action {
                    MenuAction::System(SystemItem::Services) => {
                        let item = new_item(mtm, label, None, "");
                        let services = new_menu(mtm, label);
                        item.setSubmenu(Some(&services));
                        NSApplication::sharedApplication(mtm).setServicesMenu(Some(&services));
                        item
                    }
                    // A nil target sends these to NSApplication.
                    MenuAction::System(SystemItem::Hide) => {
                        new_item(mtm, label, Some(sel!(hide:)), "h")
                    }
                    MenuAction::System(SystemItem::HideOthers) => {
                        let item = new_item(mtm, label, Some(sel!(hideOtherApplications:)), "h");
                        item.setKeyEquivalentModifierMask(
                            NSEventModifierFlags::Option | NSEventModifierFlags::Command,
                        );
                        item
                    }
                    MenuAction::System(SystemItem::ShowAll) => {
                        new_item(mtm, label, Some(sel!(unhideAllApplications:)), "")
                    }
                    _ => {
                        let key = match action {
                            MenuAction::Cmd(C::Options) if app_menu => ",",
                            MenuAction::Cmd(C::Exit) if app_menu => "q",
                            _ => "",
                        };
                        let item = new_item(mtm, label, Some(sel!(menuAction:)), key);
                        // SAFETY: HANDLER keeps the target alive for the whole process, and
                        // menuAction: takes the sending NSMenuItem.
                        unsafe { item.setTarget(Some(handler)) };
                        item.setTag(tag);
                        item
                    }
                };
                item.setEnabled(*enabled);
                item.setState(if *checked == Some(true) {
                    NSControlStateValueOn
                } else {
                    NSControlStateValueOff
                });
                item
            }
        };
        menu.addItem(&item);
        self.items.push(item);
    }
}

fn new_menu(mtm: MainThreadMarker, title: &str) -> Retained<NSMenu> {
    let menu = NSMenu::initWithTitle(mtm.alloc::<NSMenu>(), &NSString::from_str(title));
    // Items are enabled from the model, not by AppKit's responder-chain validation.
    menu.setAutoenablesItems(false);
    menu
}

fn new_item(
    mtm: MainThreadMarker,
    title: &str,
    action: Option<objc2::runtime::Sel>,
    key: &str,
) -> Retained<NSMenuItem> {
    // SAFETY: every selector passed here is a valid action method of its target.
    unsafe {
        NSMenuItem::initWithTitle_action_keyEquivalent(
            mtm.alloc::<NSMenuItem>(),
            &NSString::from_str(title),
            action,
            &NSString::from_str(key),
        )
    }
}

/// Updates one native item from `old` to `new`, nodes of the same kind.
fn apply_state(old: &MenuNode, new: &MenuNode, item: &NSMenuItem) {
    if old.label() != new.label() {
        let title = NSString::from_str(new.label());
        item.setTitle(&title);
        if let Some(submenu) = item.submenu() {
            submenu.setTitle(&title);
        }
    }
    if let MenuNode::Item {
        enabled, checked, ..
    } = new
    {
        item.setEnabled(*enabled);
        item.setState(if *checked == Some(true) {
            NSControlStateValueOn
        } else {
            NSControlStateValueOff
        });
    }
}

fn paths_from_list(list: &NSAppleEventDescriptor) -> Vec<PathBuf> {
    // Apple Event 清單索引從 1 開始；fileURLValue 同時接受 Finder 的 alias descriptor，
    // 不自行拆解 file:// 字串，讓空白、百分比與中文檔名保持原貌。
    (1..=list.numberOfItems())
        .filter_map(|i| {
            list.descriptorAtIndex(i)?
                .fileURLValue()?
                .path()
                .map(|p| PathBuf::from(p.to_string()))
        })
        .collect()
}

/// Updates the running macOS Dock icon from encoded PNG bytes.
/// Ignored outside the main thread or in test builds.
pub fn set_app_icon(png_bytes: &[u8]) {
    if cfg!(test) {
        return;
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let data = NSData::with_bytes(png_bytes);
    if let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) {
        let app = NSApplication::sharedApplication(mtm);
        // SAFETY: Passing a freshly allocated NSImage on the main thread to update the Dock icon.
        unsafe {
            app.setApplicationIconImage(Some(&image));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use objc2_foundation::{NSString, NSURL};

    #[test]
    fn open_document_list_preserves_unicode_and_multiple_files() {
        let paths = ["/tmp/中文 檔案%25.txt", "/tmp/second.bin"];
        let list = NSAppleEventDescriptor::listDescriptor();
        for (i, path) in paths.iter().enumerate() {
            let url = NSURL::fileURLWithPath(&NSString::from_str(path));
            list.insertDescriptor_atIndex(
                &NSAppleEventDescriptor::descriptorWithFileURL(&url),
                (i + 1) as isize,
            );
        }
        assert_eq!(paths_from_list(&list), paths.map(PathBuf::from));
    }

    #[test]
    fn open_document_list_ignores_non_file_descriptors() {
        let list = NSAppleEventDescriptor::listDescriptor();
        list.insertDescriptor_atIndex(&NSAppleEventDescriptor::nullDescriptor(), 1);
        assert!(paths_from_list(&list).is_empty());
    }
}
