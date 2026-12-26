//! User-defined branches beside This PC. Only the leaves refer to real folders.
use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, Focusable, MouseButton, MouseDownEvent,
    SharedString, Subscription, Window, div, prelude::*, svg,
};
use rust_i18n::t;

use super::{Sidebar, SidebarAction, SidebarEvent, SidebarRow, row};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::settings::SettingsStore;
use crate::settings::groups::{Entry, Groups};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use crate::workspace::Workspace;
use crate::workspace::sidebar_keys::{Expand, NavRow};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::workspace) enum GroupAction {
    New(Option<usize>),
    Rename(usize),
    Pick(usize),
    AddCurrent(usize),
    AddSelection(usize),
    Remove(usize),
}

impl GroupAction {
    pub(super) fn row(self) -> SidebarRow {
        let label = match self {
            Self::New(None) => t!("sidebar.new_group"),
            Self::New(Some(_)) => t!("sidebar.new_subgroup"),
            Self::Rename(_) => t!("menu.rename"),
            Self::Pick(_) => t!("sidebar.group_pick"),
            Self::AddCurrent(_) => t!("sidebar.group_current"),
            Self::AddSelection(_) => t!("sidebar.group_selection"),
            Self::Remove(_) => t!("sidebar.group_remove"),
        };
        row(label, SidebarAction::Group(self))
    }

    pub(super) const fn icon(self) -> Icon {
        match self {
            Self::New(_) => Icon::Plus,
            Self::Rename(_) => Icon::Rename,
            Self::Pick(_) | Self::AddCurrent(_) | Self::AddSelection(_) => Icon::Folder,
            Self::Remove(_) => Icon::Close,
        }
    }
}

fn current(cx: &mut App) -> Arc<Groups> {
    Arc::clone(&SettingsStore::global(cx).read(cx).settings.sidebar_groups)
}

fn update(cx: &mut App, change: impl FnOnce(&mut Groups)) {
    SettingsStore::global(cx).update(cx, |s, cx| {
        s.update(|st| change(Arc::make_mut(&mut st.sidebar_groups)), cx);
    });
}

fn group_menu(id: usize, ws: &Workspace, cx: &mut App) -> Vec<SidebarRow> {
    let groups = current(cx);
    let Some(entry) = groups.get(id) else {
        return Vec::new();
    };
    let mut items = Vec::new();
    if let Some(path) = &entry.folder {
        items.push(row(
            t!("sidebar.open_in_new_tab"),
            SidebarAction::OpenInNewTab(path.clone()),
        ));
    } else {
        items.push(GroupAction::New(Some(id)).row());
        items.push(GroupAction::Pick(id).row());
        if !ws.page_shown() {
            let view = ws.active_view().read(cx);
            if view.current_path().is_some_and(Path::is_absolute) {
                items.push(GroupAction::AddCurrent(id).row());
            }
            if view.shelf_targets().iter().any(|(_, dir)| *dir) {
                items.push(GroupAction::AddSelection(id).row());
            }
        }
    }
    items.push(GroupAction::Rename(id).row());
    items.push(GroupAction::Remove(id).row());
    items
}

pub(super) struct Edit {
    id: usize,
    action: GroupAction,
    input: Entity<TextInput>,
    preview: Arc<Groups>,
    back_to_sidebar: bool,
    _subscriptions: [Subscription; 2],
}

impl Workspace {
    pub(super) fn run_group_action(
        &mut self,
        action: GroupAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            GroupAction::New(_) | GroupAction::Rename(_) => self.edit_group(action, window, cx),
            GroupAction::Pick(id) => {
                let answer = cx.prompt_for_paths(gpui::PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: true,
                    prompt: None,
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = answer.await {
                        let _ = this.update(cx, |ws, cx| ws.add_group_folders(id, paths, cx));
                    }
                })
                .detach();
            }
            GroupAction::AddCurrent(id) | GroupAction::AddSelection(id) => {
                if self.page_shown() {
                    return;
                }
                let view = self.active_view().read(cx);
                let paths = if matches!(action, GroupAction::AddCurrent(_)) {
                    view.current_path()
                        .map(|p| (p.to_owned(), true))
                        .into_iter()
                        .collect()
                } else {
                    view.shelf_targets()
                };
                self.add_group_folders(
                    id,
                    paths.into_iter().filter_map(|(p, dir)| dir.then_some(p)),
                    cx,
                );
            }
            GroupAction::Remove(id) => {
                let snapshot = current(cx);
                let Some(entry) = snapshot.get(id) else {
                    return;
                };
                if entry.folder.is_some() {
                    update(cx, |g| g.remove(id));
                    return;
                }
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    &t!("sidebar.group_confirm", name = entry.name.as_str()),
                    None,
                    &[
                        gpui::PromptButton::cancel(t!("confirm.cancel").into_owned()),
                        gpui::PromptButton::new(t!("sidebar.group_remove").into_owned()),
                    ],
                    cx,
                );
                cx.spawn(async move |_, cx| {
                    if answer.await == Ok(1) {
                        cx.update(|cx| {
                            // Another window may have added entries since the confirmation opened.
                            if *current(cx) == *snapshot {
                                update(cx, |g| g.remove(id));
                            }
                        });
                    }
                })
                .detach();
            }
        }
    }

    fn add_group_folders(
        &self,
        parent: usize,
        paths: impl IntoIterator<Item = std::path::PathBuf>,
        cx: &mut Context<Self>,
    ) {
        let mut added = None;
        update(cx, |groups| added = groups.add_folders(parent, paths));
        if let Some(id) = added {
            self.sidebar.read(cx).reveal_group.set(Some(id));
        } else {
            self.active_view().update(cx, |e, cx| {
                e.notice.text = Some(t!("sidebar.group_not_added").into_owned());
                cx.notify();
            });
        }
    }

    fn edit_group(&mut self, action: GroupAction, window: &mut Window, cx: &mut Context<Self>) {
        let mut preview = current(cx);
        let (id, text) = match action {
            GroupAction::New(parent) => {
                let Some(id) =
                    Arc::make_mut(&mut preview).new_group(parent, &t!("sidebar.new_group"))
                else {
                    return;
                };
                (id, String::new())
            }
            GroupAction::Rename(id) => {
                let Some(entry) = preview.get(id) else { return };
                (id, entry.name.clone())
            }
            _ => return,
        };
        if theme::sidebar_collapsed() {
            self.collapse_sidebar(false, false, window, cx);
        }
        let input = cx.new(|cx| {
            let mut input = TextInput::new(t!("sidebar.new_group").into_owned(), cx);
            input.set_text(text, cx);
            input.select_all_text(cx);
            input
        });
        let focus = input.read(cx).focus_handle(cx);
        let subscriptions = [
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Confirm => this.finish_group(true, window, cx),
                InputEvent::Cancel => this.finish_group(false, window, cx),
                InputEvent::Changed => {}
            }),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.finish_group(true, window, cx);
            }),
        ];
        let back = self.keys_before_menu(window, cx);
        self.sidebar.update(cx, |s, cx| {
            s.group_edit = Some(Edit {
                back_to_sidebar: back.as_ref() == Some(&s.focus),
                id,
                action,
                input,
                preview,
                _subscriptions: subscriptions,
            });
            s.reveal_group.set(Some(id));
            cx.notify();
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    fn finish_group(&mut self, save: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(edit) = self.sidebar.update(cx, |s, cx| {
            cx.notify();
            s.group_edit.take()
        }) else {
            return;
        };
        let name = edit.input.read(cx).committed_text();
        if save && !name.trim().is_empty() {
            update(cx, |g| match edit.action {
                GroupAction::New(parent) => {
                    g.new_group(parent, &name);
                }
                GroupAction::Rename(id) => g.rename(id, &name),
                _ => {}
            });
        }
        if edit.input.read(cx).focus_handle(cx).is_focused(window) {
            if edit.back_to_sidebar {
                window.focus(&self.sidebar.read(cx).focus.clone(), cx);
            } else {
                self.focus_active(window, cx);
            }
        }
        cx.notify();
    }

    pub(in crate::workspace) fn show_group(
        &mut self,
        id: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if theme::sidebar_collapsed() {
            self.collapse_sidebar(false, false, window, cx);
        }
        update(cx, |g| g.reveal(id));
        let sidebar = self.sidebar.read(cx);
        *sidebar.keys.cursor.borrow_mut() = Some(key(id));
        sidebar.reveal_group.set(Some(id));
        window.focus(&sidebar.focus.clone(), cx);
        cx.notify();
    }
}

fn key(id: usize) -> SharedString {
    format!("sidebar-group-{id}").into()
}

impl Sidebar {
    pub(super) fn render_groups(
        &self,
        items: &mut Vec<AnyElement>,
        here: Option<&Path>,
        above: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let groups = self
            .group_edit
            .as_ref()
            .map_or_else(|| current(cx), |edit| Arc::clone(&edit.preview));
        let mut parents = Vec::new();
        for entry in groups.sidebar() {
            if entry.depth == 0 && (above || !items.is_empty()) {
                items.push(super::sections::section_rule("custom-group"));
            }
            parents.truncate(entry.depth);
            if self.reveal_group.get() == Some(entry.id) {
                self.reveal_group.set(None);
                self.this_pc_scroll().scroll_to_item(items.len());
                self.frame_wanted.set(true);
            }
            items.push(self.group_row(entry, parents.last(), here, cx));
            parents.push(key(entry.id));
        }
        !groups.is_empty()
    }

    fn group_body(
        entry: &Entry,
        key: &SharedString,
        parent: Option<&SharedString>,
        selected: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let Entry { depth, folded, .. } = *entry;
        let group = entry.folder.is_none();
        let root = depth == 0;
        let icon = if group {
            Icon::Workspaces
        } else {
            Icon::Folder
        };
        let label = entry.name.clone();
        // Keep the name and editor usable even in a very deep tree.
        let indent = super::tree::tree_indent() * depth.min(6) as f32;
        div()
            .id(key.clone())
            .debug_selector(move || format!("group {label}"))
            .a11y_lazy(gpui::Role::TreeItem, || entry.name.clone())
            .aria_level(depth)
            .a11y_tree_row((group && !folded).then_some(key), parent)
            .when(group, |d| d.aria_expanded(!folded))
            .when(selected, |d| d.aria_selected(true).bg(theme::signal_wash()))
            .flex()
            .items_center()
            .flex_none()
            .h(theme::h_row_side())
            .pl(theme::s_8() + indent)
            .pr(theme::s_8())
            .gap(theme::s_8())
            .rounded(theme::r_8())
            .text_size(if theme::classic() {
                theme::fs_list()
            } else {
                theme::fs_14()
            })
            .when(root, |d| d.font_weight(theme::FW_STRONG))
            .when(!root || theme::classic(), |d| {
                d.child(
                    div()
                        .flex_none()
                        .size(theme::icon_sm())
                        .when(group, |d| d.child(Self::chevron_glyph(!folded, None))),
                )
            })
            .child(
                svg()
                    .path(icon.path())
                    .size(theme::icon())
                    .flex_none()
                    .text_color(theme::text_muted()),
            )
    }

    fn group_row(
        &self,
        entry: &Entry,
        parent: Option<&SharedString>,
        here: Option<&Path>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Entry {
            id, depth, folded, ..
        } = *entry;
        let group = entry.folder.is_none();
        let selected = !group && here == entry.folder.as_deref();
        let key = key(id);
        let row = Self::group_body(entry, &key, parent, selected);
        if let Some(edit) = self.group_edit.as_ref().filter(|edit| edit.id == id) {
            return row
                .child(crate::place_names::rename_box(edit.input.clone()))
                .into_any_element();
        }
        let folder = entry.folder.clone();
        let row = row
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash()))
            .child(div().min_w_0().truncate().child(entry.name.clone()))
            .when(depth == 0 && !theme::classic(), |d| {
                d.child(Self::chevron_glyph(!folded, None))
            })
            .tooltip(crate::workspace::tooltip(
                folder
                    .as_ref()
                    .map_or_else(|| entry.name.clone(), |p| p.display().to_string()),
            ))
            .on_click(cx.listener(move |_, e: &ClickEvent, _, cx| {
                if e.click_count() > 1 {
                    return;
                }
                if let Some(path) = &folder {
                    cx.emit(SidebarEvent::Open {
                        path: path.clone(),
                        modifiers: e.modifiers(),
                    });
                } else {
                    update(cx, |g| g.expand(id, folded));
                }
            }))
            .when_some(entry.folder.clone(), |d, path| {
                d.on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                        cx.emit(SidebarEvent::OpenMiddle {
                            path: path.clone(),
                            modifiers: e.modifiers,
                        });
                    }),
                )
            })
            .on_mouse_down(
                MouseButton::Right,
                self.on_window(move |ws, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    let items = group_menu(id, ws, cx);
                    ws.open_sidebar_menu(e.position, items, cx);
                }),
            );
        self.nav_row(
            row,
            key,
            selected,
            || {
                let path = entry.folder.clone();
                NavRow {
                    depth,
                    expanded: group.then_some(!folded),
                    open: Rc::new(move |ws, window, cx| {
                        if let Some(path) = &path {
                            ws.open_clicked(path.clone(), gpui::Modifiers::default(), window, cx);
                        } else {
                            update(cx, |g| g.expand(id, folded));
                        }
                    }),
                    expand: group.then(|| -> Expand {
                        Rc::new(move |_, want, cx| update(cx, |g| g.expand(id, want)))
                    }),
                    menu: Some(Rc::new(move |ws, cx| group_menu(id, ws, cx))),
                    pin: None,
                    section: None,
                }
            },
            self.workspace.clone(),
        )
        .into_any_element()
    }
}
