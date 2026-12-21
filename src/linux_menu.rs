//! Linux global menu.
//!
//! Exports the shared menu model (`app::menus`) as `com.canonical.dbusmenu` on the session
//! bus, then points the desktop at it: the `_KDE_NET_WM_APPMENU_*` properties of the X11
//! window (KDE Plasma's global menu) and `com.canonical.AppMenu.Registrar` (desktops with
//! an AppMenu registrar). Wayland has no common way to register a window's menu, so there
//! the in-window menu bar stays the only menu. Clicks come back as menu actions.

use std::collections::HashMap;
use std::sync::mpsc::{self, Receiver, Sender};

use eframe::egui;
use zbus::zvariant::{ObjectPath, OwnedValue, Value};

use crate::app::menus::{MenuAction, MenuNode, flatten};

/// Object path of the menu, as libdbusmenu names it.
const MENU_PATH: &str = "/MenuBar";
const MENU_INTERFACE: &str = "com.canonical.dbusmenu";
const REGISTRAR: &str = "com.canonical.AppMenu.Registrar";
const REGISTRAR_PATH: &str = "/com/canonical/AppMenu/Registrar";

type PropMap = HashMap<String, OwnedValue>;
/// A dbusmenu layout node: (id, properties, children as variants of the same type).
type LayoutNode = (i32, PropMap, Vec<OwnedValue>);
type Wake = Box<dyn Fn() + Send + Sync>;

enum Request {
    Model(Vec<MenuNode>),
    Window(u32),
}

/// The global menu service, running on its own thread.
pub struct NativeMenu {
    requests: Sender<Request>,
    actions: Receiver<MenuAction>,
    model: Vec<MenuNode>,
    /// The window was handed to the service, or has no X11 id (Wayland).
    window_done: bool,
}

impl NativeMenu {
    /// Starts the service; without a session bus its thread just ends and the in-window
    /// menu bar is unaffected.
    pub fn install(ctx: &egui::Context) -> Option<Self> {
        let (requests, request_rx) = mpsc::channel();
        let (action_tx, actions) = mpsc::channel();
        let ctx = ctx.clone();
        let menu = DbusMenu::new(action_tx, Box::new(move || ctx.request_repaint()));
        std::thread::Builder::new()
            .name("dbus-menu".to_string())
            .spawn(move || serve(request_rx, menu))
            .ok()?;
        Some(Self {
            requests,
            actions,
            model: Vec::new(),
            window_done: false,
        })
    }

    /// Actions of the items clicked since the last call.
    pub fn take_actions(&mut self) -> Vec<MenuAction> {
        self.actions.try_iter().collect()
    }

    pub fn update(&mut self, model: Vec<MenuNode>) {
        if model != self.model {
            let _ = self.requests.send(Request::Model(model.clone()));
            self.model = model;
        }
    }

    /// Registers the X11 window once its handle is available.
    pub fn register_window(&mut self, frame: &eframe::Frame) {
        use raw_window_handle::HasWindowHandle;
        if self.window_done {
            return;
        }
        // The first frames may come before the window has a handle.
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        self.window_done = true;
        if let Some(window) = x11_window_id(handle.as_raw()) {
            let _ = self.requests.send(Request::Window(window));
        }
    }
}

fn x11_window_id(handle: raw_window_handle::RawWindowHandle) -> Option<u32> {
    use raw_window_handle::RawWindowHandle;
    match handle {
        RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
        RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
        _ => None,
    }
}

fn serve(requests: Receiver<Request>, menu: DbusMenu) -> zbus::Result<()> {
    // Only the connection's unique name is used, so several instances can run at once.
    let connection = zbus::blocking::connection::Builder::session()?
        .serve_at(MENU_PATH, menu)?
        .build()?;
    let menu = connection
        .object_server()
        .interface::<_, DbusMenu>(MENU_PATH)?;
    // Ends when the app drops `NativeMenu`.
    for request in requests {
        match request {
            Request::Model(model) => {
                let revision = {
                    let mut menu = menu.get_mut();
                    menu.model = model;
                    menu.revision += 1;
                    menu.revision
                };
                connection.emit_signal(
                    None::<()>,
                    MENU_PATH,
                    MENU_INTERFACE,
                    "LayoutUpdated",
                    &(revision, 0i32),
                )?;
            }
            Request::Window(window) => {
                let name = connection
                    .unique_name()
                    .map(|name| name.to_string())
                    .unwrap_or_default();
                let _ = set_window_properties(window, &name);
                // The registrar takes the menu's bus name from the sender, so call it on
                // this connection. Most desktops have no registrar; that is fine.
                let _ = connection.call_method(
                    Some(REGISTRAR),
                    REGISTRAR_PATH,
                    Some(REGISTRAR),
                    "RegisterWindow",
                    &(window, ObjectPath::from_static_str_unchecked(MENU_PATH)),
                );
            }
        }
    }
    Ok(())
}

/// Points KDE's global menu at the exported menu.
fn set_window_properties(window: u32, bus_name: &str) -> Result<(), Box<dyn std::error::Error>> {
    use x11rb::connection::Connection;
    use x11rb::protocol::xproto::{ConnectionExt as _, PropMode};
    use x11rb::wrapper::ConnectionExt as _;

    let (conn, _) = x11rb::rust_connection::RustConnection::connect(None)?;
    let utf8 = conn.intern_atom(false, b"UTF8_STRING")?.reply()?.atom;
    for (name, value) in [
        ("_KDE_NET_WM_APPMENU_SERVICE_NAME", bus_name),
        ("_KDE_NET_WM_APPMENU_OBJECT_PATH", MENU_PATH),
    ] {
        let atom = conn.intern_atom(false, name.as_bytes())?.reply()?.atom;
        conn.change_property8(PropMode::REPLACE, window, atom, utf8, value.as_bytes())?;
    }
    conn.flush()?;
    Ok(())
}

/// `com.canonical.dbusmenu` over the menu model. Item ids are pre-order positions plus
/// one (`flatten`); 0 is the root, whose children are the top-level menus.
struct DbusMenu {
    model: Vec<MenuNode>,
    revision: u32,
    actions: Sender<MenuAction>,
    wake: Wake,
}

impl DbusMenu {
    fn new(actions: Sender<MenuAction>, wake: Wake) -> Self {
        Self {
            model: Vec::new(),
            revision: 0,
            actions,
            wake,
        }
    }

    fn node(&self, id: i32) -> Option<&MenuNode> {
        let index = usize::try_from(id).ok()?.checked_sub(1)?;
        flatten(&self.model).get(index).copied()
    }

    fn layout_of(&self, id: i32, depth: i32) -> Option<LayoutNode> {
        if id == 0 {
            return Some(layout(0, None, &self.model, depth));
        }
        let node = self.node(id)?;
        Some(layout(id, Some(node), children_of(node), depth))
    }

    fn props_of(&self, id: i32) -> Option<PropMap> {
        if id == 0 {
            return Some(props(None));
        }
        self.node(id).map(|node| props(Some(node)))
    }

    /// Sends a clicked item's action; returns false for an unknown id.
    fn click(&self, id: i32, event: &str) -> bool {
        let Some(node) = self.node(id) else {
            return id == 0;
        };
        if event == "clicked"
            && let MenuNode::Item {
                action,
                enabled: true,
                ..
            } = node
        {
            let _ = self.actions.send(action.clone());
            (self.wake)();
        }
        true
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl DbusMenu {
    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        _property_names: Vec<String>,
    ) -> zbus::fdo::Result<(u32, LayoutNode)> {
        let node = self
            .layout_of(parent_id, recursion_depth)
            .ok_or_else(|| unknown(parent_id))?;
        Ok((self.revision, node))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, PropMap)> {
        ids.into_iter()
            .filter_map(|id| {
                let mut props = self.props_of(id)?;
                if !property_names.is_empty() {
                    props.retain(|name, _| property_names.contains(name));
                }
                Some((id, props))
            })
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        self.props_of(id)
            .and_then(|mut props| props.remove(&name))
            .ok_or_else(|| unknown(id))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        self.click(id, &event_id);
    }

    /// Returns the ids that were not found.
    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        events
            .into_iter()
            .filter(|(id, event, _, _)| !self.click(*id, event))
            .map(|(id, ..)| id)
            .collect()
    }

    /// The layout is always current, so no update is needed before showing a menu.
    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> String {
        "ltr".to_string()
    }

    #[zbus(property)]
    fn status(&self) -> String {
        "normal".to_string()
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }
}

fn unknown(id: i32) -> zbus::fdo::Error {
    zbus::fdo::Error::InvalidArgs(format!("unknown menu item {id}"))
}

fn children_of(node: &MenuNode) -> &[MenuNode] {
    match node {
        MenuNode::Sub { children, .. } => children,
        _ => &[],
    }
}

/// Number of nodes in a subtree, its root included.
fn subtree_len(node: &MenuNode) -> i32 {
    1 + children_of(node).iter().map(subtree_len).sum::<i32>()
}

/// The layout of node `id` and of its children down to `depth` levels (-1: all).
fn layout(id: i32, node: Option<&MenuNode>, children: &[MenuNode], depth: i32) -> LayoutNode {
    let mut values = Vec::new();
    if depth != 0 {
        let mut child_id = id + 1;
        for child in children {
            let child_layout = layout(child_id, Some(child), children_of(child), depth - 1);
            if let Ok(value) = Value::new(child_layout).try_to_owned() {
                values.push(value);
            }
            child_id += subtree_len(child);
        }
    }
    (id, props(node), values)
}

/// dbusmenu properties of a node (`None`: the root). Defaults (visible, enabled, standard
/// type) are left out.
fn props(node: Option<&MenuNode>) -> PropMap {
    let mut map = PropMap::new();
    let mut put = |name: &str, value: Value| {
        if let Ok(value) = value.try_to_owned() {
            map.insert(name.to_string(), value);
        }
    };
    // dbusmenu labels mark mnemonics with "_"; double it to show a literal one.
    let label = |text: &str| Value::from(text.replace('_', "__"));
    match node {
        None => put("children-display", Value::from("submenu")),
        Some(MenuNode::Separator) => put("type", Value::from("separator")),
        Some(MenuNode::Note(text)) => {
            put("label", label(text));
            put("enabled", Value::from(false));
        }
        Some(MenuNode::Sub { label: text, .. }) => {
            put("label", label(text));
            put("children-display", Value::from("submenu"));
        }
        Some(MenuNode::Item {
            label: text,
            enabled,
            checked,
            ..
        }) => {
            put("label", label(text));
            if !enabled {
                put("enabled", Value::from(false));
            }
            if let Some(checked) = checked {
                put("toggle-type", Value::from("checkmark"));
                put("toggle-state", Value::from(i32::from(*checked)));
            }
        }
    }
    map
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::commands::C;
    use zbus::zvariant::Type;

    fn item(label: &str, checked: Option<bool>, enabled: bool, c: C) -> MenuNode {
        MenuNode::Item {
            label: label.to_string(),
            shortcut: String::new(),
            enabled,
            checked,
            action: MenuAction::Cmd(c),
        }
    }

    /// File { New, —, Recent { Note } }, View { Hex ✔, Undo (disabled) }
    fn model() -> Vec<MenuNode> {
        vec![
            MenuNode::Sub {
                label: "File".into(),
                children: vec![
                    item("New_file", None, true, C::New),
                    MenuNode::Separator,
                    MenuNode::Sub {
                        label: "Recent".into(),
                        children: vec![MenuNode::Note("(none)".into())],
                    },
                ],
            },
            MenuNode::Sub {
                label: "View".into(),
                children: vec![
                    item("Hex", Some(true), true, C::HexMode),
                    item("Undo", None, false, C::Undo),
                ],
            },
        ]
    }

    fn menu() -> (DbusMenu, Receiver<MenuAction>) {
        let (tx, rx) = mpsc::channel();
        let mut menu = DbusMenu::new(tx, Box::new(|| {}));
        menu.model = model();
        (menu, rx)
    }

    fn string(props: &PropMap, name: &str) -> String {
        let value = props.get(name).unwrap_or_else(|| panic!("no {name}"));
        String::try_from(value.try_clone().unwrap()).unwrap()
    }

    #[test]
    fn get_layout_reply_matches_dbusmenu_signature() {
        assert_eq!(
            <(u32, LayoutNode) as Type>::SIGNATURE.to_string(),
            "(u(ia{sv}av))"
        );
    }

    #[test]
    fn layout_ids_follow_flatten_order() {
        let (menu, _) = menu();
        let (root, _, top) = menu.layout_of(0, -1).unwrap();
        assert_eq!(root, 0);
        assert_eq!(top.len(), 2);
        // File = 1, New = 2, separator = 3, Recent = 4, note = 5, View = 6, Hex = 7, Undo = 8.
        let (view, view_props, view_children) = menu.layout_of(6, 1).unwrap();
        assert_eq!(view, 6);
        assert_eq!(string(&view_props, "label"), "View");
        assert_eq!(view_children.len(), 2);
        assert_eq!(string(&menu.props_of(7).unwrap(), "label"), "Hex");
        assert_eq!(string(&menu.props_of(5).unwrap(), "label"), "(none)");
        assert!(menu.props_of(9).is_none());
        assert!(menu.props_of(-1).is_none());
        assert!(menu.get_layout(9, -1, Vec::new()).is_err());
    }

    #[test]
    fn depth_limits_children() {
        let (menu, _) = menu();
        let (_, _, top) = menu.layout_of(0, 0).unwrap();
        assert!(top.is_empty());
        let (_, _, file) = menu.layout_of(1, 1).unwrap();
        assert_eq!(file.len(), 3);
    }

    #[test]
    fn properties_describe_kinds_and_states() {
        let (menu, _) = menu();
        assert_eq!(
            string(&menu.props_of(0).unwrap(), "children-display"),
            "submenu"
        );
        assert_eq!(string(&menu.props_of(2).unwrap(), "label"), "New__file");
        assert!(!menu.props_of(2).unwrap().contains_key("toggle-type"));
        assert_eq!(string(&menu.props_of(3).unwrap(), "type"), "separator");
        let hex = menu.props_of(7).unwrap();
        assert_eq!(string(&hex, "toggle-type"), "checkmark");
        assert_eq!(i32::try_from(hex.get("toggle-state").unwrap()).unwrap(), 1);
        let undo = menu.props_of(8).unwrap();
        assert!(!bool::try_from(undo.get("enabled").unwrap()).unwrap());
        let filtered = menu.get_group_properties(vec![7, 99], vec!["label".into()]);
        assert_eq!(filtered.len(), 1);
        assert_eq!(filtered[0].1.keys().collect::<Vec<_>>(), ["label"]);
    }

    #[test]
    fn only_clicks_on_enabled_items_send_actions() {
        let (menu, rx) = menu();
        let data = || OwnedValue::from(0i32);
        menu.event(1, "clicked".into(), data(), 0); // submenu
        menu.event(7, "hovered".into(), data(), 0);
        menu.event(8, "clicked".into(), data(), 0); // disabled
        menu.event(5, "clicked".into(), data(), 0); // note
        assert!(rx.try_recv().is_err());
        menu.event(7, "clicked".into(), data(), 0);
        assert_eq!(rx.try_recv().unwrap(), MenuAction::Cmd(C::HexMode));
        let missing = menu.event_group(vec![
            (2, "clicked".into(), data(), 0),
            (42, "clicked".into(), data(), 0),
        ]);
        assert_eq!(missing, [42]);
        assert_eq!(rx.try_recv().unwrap(), MenuAction::Cmd(C::New));
    }
}
