//! The menu and toolbar share commands, their availability and checked state. Use the same
//! command ids as the palette, both for dispatch and for the user's current shortcuts.

use arke_core::{SortColumn, SortSpec};
use gpui::{App, Context, Window};
use rust_i18n::t;

use super::Workspace;
use crate::assets::Icon;
use crate::explorer::{
    Explorer, ExplorerEvent, OpenSelected, RedoStack, ShowProperties, UndoHistory, ViewMode,
};
use crate::layout::{self, Item, Region};
use crate::settings::{Settings, SettingsStore};
use crate::workspace::catalog::Quick;
use crate::workspace::edit_layout::{self, Editor};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Menu {
    File,
    Edit,
    View,
    Go,
    Tabs,
    Tools,
    Plugins,
    QuickAccess,
    Sort,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action {
    Shortcut(Quick),
    Command(&'static str),
    Drop(Menu),
    Address,
    Filter,
    Open,
    Properties,
    Preview,
    Split,
    ChooseCompare,
    Everything,
    RefreshPlugins,
    InstallPlugin,
    By(SortColumn),
    Direction(bool),
}

use Action::{
    Address, By, ChooseCompare, Command as Cmd, Direction, Drop, Everything, Filter, InstallPlugin,
    Open, Preview, Properties, RefreshPlugins, Split,
};

/// A button or menu row, with a line before the first one of each new group.
#[derive(Clone, Copy)]
pub(super) struct Button {
    pub(super) action: Action,
    pub(super) line: bool,
    /// The editor moves View's five buttons and the two peer commands as single items.
    pub(super) item: Option<Item>,
}

fn group(items: &mut Vec<Button>, actions: impl IntoIterator<Item = Action>) {
    let mut line = !items.is_empty();
    for action in actions {
        items.push(Button {
            action,
            line,
            item: None,
        });
        line = false;
    }
}

pub(super) const HEADINGS: [Menu; 8] = [
    Menu::File,
    Menu::Edit,
    Menu::View,
    Menu::Go,
    Menu::Tabs,
    Menu::Tools,
    Menu::Plugins,
    Menu::QuickAccess,
];

impl Menu {
    pub(super) fn rows(self, view: &Explorer) -> Vec<Button> {
        let mut rows = Vec::new();
        match self {
            Self::File => {
                group(
                    &mut rows,
                    [Open, Cmd("open_in_new_tab"), Cmd("open_in_split")],
                );
                group(
                    &mut rows,
                    [Cmd("new_folder"), Cmd("rename"), Cmd("delete"), Properties],
                );
                group(
                    &mut rows,
                    [Cmd("new_tab"), Cmd("new_window"), Cmd("close_tab")],
                );
            }
            Self::Edit => {
                group(&mut rows, [Cmd("undo"), Cmd("redo")]);
                group(
                    &mut rows,
                    [
                        Cmd("cut"),
                        Cmd("copy"),
                        Cmd("paste"),
                        Cmd("copy_as_path"),
                        Cmd("add_to_shelf"),
                    ],
                );
                group(&mut rows, [Cmd("select_all"), Cmd("invert_selection")]);
            }
            Self::View => {
                group(&mut rows, VIEWS);
                group(
                    &mut rows,
                    [
                        Cmd("toggle_hidden"),
                        Cmd("toggle_extensions"),
                        Cmd("toggle_tree"),
                        Cmd("fit_columns"),
                    ],
                );
                group(&mut rows, [Cmd("toggle_sidebar"), Preview, Split]);
            }
            Self::Go => {
                group(
                    &mut rows,
                    [
                        Cmd("go_back"),
                        Cmd("go_forward"),
                        Cmd("go_up"),
                        Cmd("go_home"),
                        Cmd("refresh"),
                    ],
                );
                group(
                    &mut rows,
                    [
                        Address,
                        Filter,
                        Cmd("focus_search"),
                        Cmd("focus_computer_search"),
                    ],
                );
            }
            Self::Tabs => {
                group(
                    &mut rows,
                    [
                        Cmd("new_tab"),
                        Cmd("duplicate_tab"),
                        Cmd("close_tab"),
                        Cmd("reopen_closed_tab"),
                    ],
                );
                group(
                    &mut rows,
                    [Cmd("prev_tab"), Cmd("next_tab"), Cmd("open_workspaces")],
                );
                group(
                    &mut rows,
                    [
                        Split,
                        Cmd("focus_other_pane"),
                        Cmd("toggle_sync_browsing"),
                        Cmd("compare_folders"),
                    ],
                );
            }
            Self::Tools => {
                group(
                    &mut rows,
                    [
                        Cmd("command_palette"),
                        Cmd("open_terminal"),
                        #[cfg(windows)]
                        Cmd("open_task_manager"),
                        #[cfg(windows)]
                        Cmd("open_control_panel"),
                    ],
                );
                group(
                    &mut rows,
                    [
                        Cmd("edit_layout"),
                        Cmd("open_settings"),
                        Cmd("open_setup_guide"),
                    ],
                );
            }
            Self::Plugins => {
                group(&mut rows, [Cmd("open_plugins")]);
                group(
                    &mut rows,
                    [
                        Cmd("plugin_compare"),
                        Cmd("plugin_compare_folders"),
                        ChooseCompare,
                    ],
                );
                group(&mut rows, [Everything]);
                group(&mut rows, [RefreshPlugins, InstallPlugin]);
            }
            Self::QuickAccess => {
                let mut actions =
                    |items: &[Quick]| group(&mut rows, items.iter().copied().map(Action::Shortcut));
                actions(&[Quick::Catalog, Quick::Searches, Quick::SaveSearch]);
                actions(&[Quick::Mini, Quick::Branch, Quick::Paper]);
                actions(&Quick::BUILTINS);
            }
            Self::Sort => {
                group(&mut rows, view.sort_columns().into_iter().map(By));
                group(&mut rows, [Direction(true), Direction(false)]);
            }
        }
        rows
    }
}

const VIEWS: [Action; 5] = [
    Cmd("view_details"),
    Cmd("view_list"),
    Cmd("view_icons"),
    Cmd("view_columns"),
    Cmd("view_photos"),
];

/// One toolbar for browsing and editing. During editing, hidden items keep their slot and
/// the preview determines which contextual commands are shown instead of the live selection.
pub(super) fn toolbar(
    s: &Settings,
    split: bool,
    pair_tools: bool,
    edit: Option<&Editor>,
) -> Vec<Button> {
    let mut buttons = Vec::new();
    let arranged = |buttons: &mut Vec<Button>, order: Vec<Item>| {
        let mut line = !buttons.is_empty();
        for item in order {
            if !edit.map_or_else(|| !layout::is_hidden(item, s), |e| e.shows(item)) {
                continue;
            }
            let actions: &[Action] = match item {
                Item::Back => &[Cmd("go_back")],
                Item::Forward => &[Cmd("go_forward")],
                Item::Refresh => &[Cmd("refresh")],
                Item::EditLayout => &[Cmd("edit_layout")],
                Item::Peer if split || edit.is_some() => {
                    &[Cmd("copy_to_peer"), Cmd("move_to_peer")]
                }
                Item::Open => &[Open],
                Item::NewFolder => &[Cmd("new_folder")],
                Item::Cut => &[Cmd("cut")],
                Item::Copy => &[Cmd("copy")],
                Item::Paste => &[Cmd("paste")],
                Item::Rename => &[Cmd("rename")],
                Item::Delete => &[Cmd("delete")],
                Item::Sort => &[Drop(Menu::Sort)],
                Item::View => &VIEWS,
                Item::Sync if pair_tools || edit.is_some() => &[Cmd("toggle_sync_browsing")],
                Item::Compare if pair_tools || edit.is_some() => {
                    &[Cmd("compare_folders"), Cmd("plugin_compare")]
                }
                Item::Compare if split => &[Cmd("plugin_compare")],
                Item::Preview => &[Preview],
                Item::Split => &[Split],
                #[cfg(windows)]
                Item::TaskManager => &[Cmd("open_task_manager")],
                #[cfg(windows)]
                Item::ControlPanel => &[Cmd("open_control_panel")],
                _ => &[],
            };
            for &action in actions {
                buttons.push(Button {
                    action,
                    line,
                    item: Some(item),
                });
                line = false;
            }
        }
    };
    arranged(&mut buttons, edit_layout::classic_nav(s));
    buttons.extend([Cmd("go_up"), Cmd("go_home")].map(|action| Button {
        action,
        line: false,
        item: None,
    }));
    group(&mut buttons, [Cmd("new_tab"), Cmd("open_terminal")]);
    arranged(&mut buttons, layout::order(Region::PaneActions, s));
    group(&mut buttons, [Cmd("undo"), Cmd("redo")]);
    arranged(&mut buttons, layout::order(Region::PaneTools, s));
    group(
        &mut buttons,
        [
            Cmd("focus_search"),
            Cmd("toggle_hidden"),
            Cmd("open_settings"),
        ],
    );
    if !s.classic_menu {
        group(&mut buttons, [Drop(Menu::QuickAccess)]);
    }
    buttons
}

impl Action {
    /// Inside Plugins the heading supplies the context kept in toolbar tips and the palette.
    pub(super) fn menu_label(self, split: bool) -> String {
        match self {
            Cmd("open_plugins") => t!("plugins.manager"),
            Cmd("plugin_compare") => t!("plugins.compare_selected"),
            Cmd("plugin_compare_folders") => t!("plugins.compare_folders"),
            _ => return self.label(split),
        }
        .into_owned()
    }

    pub(super) fn label(self, split: bool) -> String {
        match self {
            Cmd(id) => {
                return crate::commands::find(id)
                    .map_or_else(|| id.to_owned(), crate::commands::Command::label);
            }
            Drop(Menu::File) => t!("classic_bar.file"),
            Drop(Menu::Edit) => t!("classic_bar.edit"),
            Drop(Menu::View) => t!("menu.view"),
            Drop(Menu::Go) => t!("classic_bar.go"),
            Drop(Menu::Tabs) => t!("sidebar.tabs"),
            Drop(Menu::Tools) => t!("classic_bar.tools"),
            Drop(Menu::Plugins) => t!("plugins.title"),
            Drop(Menu::QuickAccess) => {
                return crate::workspace::catalog::tr("快捷", "Quick").to_owned();
            }
            Action::Shortcut(action) => return action.label().to_owned(),
            Drop(Menu::Sort) => t!("view.sort"),
            ChooseCompare => t!("plugins.choose_compare"),
            Everything => t!("plugins.everything_search"),
            RefreshPlugins => t!("plugins.refresh"),
            InstallPlugin => t!("plugins.add"),
            Address => t!("cmd.focus_path_bar"),
            Filter => t!("classic_bar.filter"),
            Open => t!("sel.open"),
            Properties => t!("menu.properties"),
            Preview => t!("settings.preview"),
            Split if split => t!("ctx.split_off"),
            Split => t!("ctx.split_on"),
            By(SortColumn::Name) => t!("col.name"),
            By(SortColumn::Modified) => t!("col.modified"),
            By(SortColumn::Type) => t!("col.type"),
            By(SortColumn::Size) => t!("col.size"),
            By(SortColumn::Created) => t!("col.created"),
            By(SortColumn::Extension) => t!("col.extension"),
            By(SortColumn::Attributes) => crate::prefs::attributes_title(),
            By(SortColumn::Dimensions) => t!("col.dimensions"),
            By(SortColumn::Length) => t!("preview.duration"),
            Direction(true) => t!("settings.ascending"),
            Direction(false) => t!("settings.descending"),
        }
        .into_owned()
    }

    pub(super) fn key(self, cx: &App) -> Option<String> {
        match self {
            Cmd("focus_search") => crate::commands::key_now("focus_filter", cx)
                .or_else(|| crate::commands::key_now("focus_search", cx)),
            Cmd(id) => crate::commands::key_now(id, cx),
            Drop(Menu::QuickAccess) => Some("Alt+Q".to_owned()),
            Action::Shortcut(Quick::Branch) => Some("Alt+B".to_owned()),
            Address => crate::commands::key_now("focus_path_bar", cx),
            Filter => Some("Ctrl+J".to_owned()),
            Open => Some("Enter".to_owned()),
            Properties => Some("Alt+Enter".to_owned()),
            Split => Some("F10".to_owned()),
            _ => None,
        }
    }

    pub(super) fn icon(self) -> Icon {
        match self {
            Cmd("go_back") => Icon::ArrowLeft,
            Cmd("go_forward") => Icon::ArrowRight,
            Cmd("go_up") => Icon::ArrowUp,
            Cmd("go_home") => Icon::KfHome,
            Cmd("refresh") => Icon::Refresh,
            Cmd("new_tab") => Icon::TabNew,
            Cmd("open_terminal") => Icon::Terminal,
            #[cfg(windows)]
            Cmd("open_task_manager") => edit_layout::item_icon(Item::TaskManager),
            #[cfg(windows)]
            Cmd("open_control_panel") => edit_layout::item_icon(Item::ControlPanel),
            Cmd("new_folder") => Icon::FolderPlus,
            Cmd("copy" | "copy_to_peer") => Icon::Copy,
            Cmd("cut" | "move_to_peer") => Icon::Cut,
            Cmd("paste") => Icon::Paste,
            Cmd("rename") => Icon::Rename,
            Cmd("delete") => Icon::Trash,
            Cmd("undo") => Icon::Undo,
            Cmd("redo") => Icon::Redo,
            Cmd("view_details") => Icon::ViewList,
            Cmd("view_list") => Icon::ViewFlow,
            Cmd("view_icons") => Icon::ViewGrid,
            Cmd("view_columns") => Icon::ViewColumns,
            Cmd("view_photos") => Icon::ViewPhotos,
            Cmd("toggle_hidden") => Icon::EyeOff,
            Cmd("toggle_sync_browsing") => Icon::Link,
            Cmd("compare_folders") => Icon::Compare,
            Cmd("plugin_compare" | "plugin_compare_folders" | "open_plugins") => Icon::Bolt,
            Cmd("edit_layout") => Icon::Grip,
            Cmd("open_settings") => Icon::Settings,
            Open => Icon::Open,
            Drop(Menu::Sort) => Icon::Sort,
            Drop(Menu::QuickAccess) => Icon::Workspaces,
            Preview => Icon::Preview,
            Split => Icon::Split,
            Filter | Cmd("focus_search") => Icon::Search,
            _ => Icon::Menu,
        }
    }

    pub(super) fn enabled(self, workspace: &Workspace, cx: &App) -> bool {
        // A page covers the folder: never run commands on files hidden underneath it.
        if workspace.page_shown() {
            return matches!(
                self,
                Drop(Menu::File | Menu::View | Menu::Go | Menu::Tabs | Menu::Tools | Menu::Plugins)
                    | ChooseCompare
                    | RefreshPlugins
                    | InstallPlugin
                    | Cmd("new_tab"
                        | "new_window"
                        | "close_tab"
                        | "prev_tab"
                        | "next_tab"
                        | "toggle_sidebar"
                        | "go_back"
                        | "command_palette"
                        | "open_task_manager"
                        | "open_control_panel"
                        | "edit_layout"
                        | "open_settings"
                        | "open_plugins"
                        | "open_setup_guide")
            );
        }
        let e = workspace.active_view().read(cx);
        let selected = if e.search.mode {
            e.search_selected_count()
        } else {
            e.selection.len()
        };
        let split = e.pane.split;
        match self {
            Cmd("go_back") => e.global_nav.map_or_else(|| e.can_go(true), |nav| nav.0),
            Cmd("go_forward") => e.global_nav.map_or_else(|| e.can_go(false), |nav| nav.1),
            Cmd("refresh") => e.model.is_some(),
            Cmd("undo") => UndoHistory::last(cx).is_some(),
            Cmd("redo") => RedoStack::last(cx).is_some(),
            Cmd("paste") => {
                !e.search.mode && e.model.is_some() && e.services.shell.clipboard_can_paste()
            }
            Cmd("new_folder") => !e.search.mode && e.model.is_some(),
            Cmd(
                "cut" | "copy" | "delete" | "rename" | "add_to_shelf" | "open_in_new_tab"
                | "open_in_split",
            )
            | Open
            | Properties => selected > 0,
            Cmd("copy_to_peer" | "move_to_peer") => {
                split && selected > 0 && !e.search.mode && e.pane.peer.is_some()
            }
            Cmd("focus_other_pane") => split,
            Cmd("plugin_compare" | "plugin_compare_folders") => {
                split
                    && SettingsStore::try_global(cx).is_some_and(|store| {
                        let settings = &store.read(cx).settings;
                        settings.plugins_enabled && settings.compare_enabled
                    })
            }
            Cmd("compare_folders") => workspace.tabs[workspace.active].is_split(),
            Cmd("toggle_sync_browsing") => split && e.pane.syncable,
            Cmd("reopen_closed_tab") => !workspace.closed.is_empty(),
            Cmd("fit_columns" | "toggle_tree") => e.view_mode == ViewMode::Details,
            Drop(Menu::Sort) | By(_) | Direction(_) => !e.search.mode,
            _ => true,
        }
    }

    pub(super) fn checked(self, e: &Explorer, s: &Settings, split: bool) -> bool {
        match self {
            Cmd("view_details") => e.view_mode == ViewMode::Details,
            Cmd("view_list") => e.view_mode == ViewMode::List,
            Cmd("view_icons") => e.view_mode == ViewMode::Icons,
            Cmd("view_columns") => e.view_mode == ViewMode::Columns,
            Cmd("view_photos") => e.view_mode == ViewMode::Photos,
            Cmd("toggle_hidden") => s.show_hidden,
            Cmd("toggle_extensions") => s.show_extensions,
            Cmd("toggle_tree") => s.details_tree,
            Action::Shortcut(Quick::Branch) => e.branch_view_active(),
            Action::Shortcut(Quick::Mini) => s.xy_style.flag("mini_tree", false),
            Action::Shortcut(Quick::Searches) => {
                s.catalog.visible && !s.sidebar_collapsed && s.catalog.searches_only
            }
            Action::Shortcut(Quick::Catalog) => {
                s.catalog.visible && !s.sidebar_collapsed && !s.catalog.searches_only
            }
            Cmd("toggle_sync_browsing") => e.pane.synced,
            Cmd("compare_folders") => e.pane.comparing,
            Split => split,
            Preview => s.preview_pane,
            By(col) => e.sort.column == col,
            Direction(ascending) => e.sort.ascending == ascending,
            Filter => !e.search.mode && !e.query.is_empty(),
            _ => false,
        }
    }
}

fn dispatch_command(id: &str, window: &mut Window, cx: &mut App) {
    if let Some(command) = crate::commands::find(id) {
        window.dispatch_action(command.action(), cx);
    }
}

impl Workspace {
    fn classic_plugin(&mut self, mode: &'static str, window: &mut Window, cx: &mut Context<Self>) {
        if mode == "search" {
            // Focusing PC search can enable indexing. A preference alone isn't a connection.
            let s = &SettingsStore::global(cx).read(cx).settings;
            if s.global_search
                && s.plugins_enabled
                && s.search_everything
                && crate::global_search::GlobalSearch::global(cx)
                    .and_then(|g| g.read(cx).provider_name())
                    == Some("Everything")
            {
                self.focus_computer_search(window, cx);
                return;
            }
        }
        #[cfg(windows)]
        if self.plugin_manager(mode, window, cx) {
            return;
        }
        dispatch_command("open_plugins", window, cx);
    }

    /// Dispatch on the active list, not the input or popup that happened to have the keyboard.
    /// Window::dispatch_action snapshots the focus before deferring the dispatch.
    pub(super) fn classic_run(
        &mut self,
        action: Action,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.classic_current() || !action.enabled(self, cx) {
            return;
        }
        if matches!(action, Cmd("go_back")) && self.page_shown() {
            if self.welcome_open() {
                self.close_welcome(window, cx);
            } else if self.settings_open() {
                self.close_settings(&crate::workspace::settings_panel::CloseSettings, window, cx);
            }
            return;
        }
        // A delayed click must never send files to an inactive tab. The visible peer and
        // `PaneInfo` (as of the last frame) must still name exactly the same destination.
        if matches!(action, Cmd("copy_to_peer" | "move_to_peer")) {
            let tab = &self.tabs[self.active];
            let peer = if tab.is_split() {
                &tab.panes[1 - tab.active_pane].view
            } else if let Some(ix) = self.classic_peer(self.active) {
                self.tabs[ix].view()
            } else {
                return;
            };
            if self.page_icon(peer.entity_id()).is_some()
                || peer.read(cx).current_path() != self.active_view().read(cx).pane.peer.as_deref()
            {
                return;
            }
        }
        self.focus_active(window, cx);
        match action {
            Cmd(id) => dispatch_command(id, window, cx),
            Action::Shortcut(action) => self.run_quick(action, window, cx),
            ChooseCompare => self.classic_plugin("choose", window, cx),
            Everything => self.classic_plugin("search", window, cx),
            RefreshPlugins => self.classic_plugin("refresh", window, cx),
            InstallPlugin => self.classic_plugin("install", window, cx),
            Address => self.focus_classic_path(window, cx),
            Filter => self.focus_classic_filter(window, cx),
            Open => window.dispatch_action(Box::new(OpenSelected), cx),
            Properties => window.dispatch_action(Box::new(ShowProperties), cx),
            Preview => SettingsStore::global(cx).update(cx, |store, cx| {
                store.update(|s| s.preview_pane = !s.preview_pane, cx);
            }),
            Split => self
                .active_view()
                .update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit)),
            By(column) => self.active_view().update(cx, |e, cx| {
                if e.sort.column != column {
                    e.set_sort(e.sort.toggled(column), cx);
                }
            }),
            Direction(ascending) => self.active_view().update(cx, |e, cx| {
                e.set_sort(
                    SortSpec {
                        ascending,
                        ..e.sort
                    },
                    cx,
                );
            }),
            Drop(_) => {}
        }
        cx.notify();
    }
}
