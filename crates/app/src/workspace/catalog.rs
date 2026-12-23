//! Classic's shortcuts operate on the active pane, never on a saved copy of its results.
mod view;

use std::path::Path;
use std::sync::Arc;

use gpui::{App, Context, Entity, Focusable, ScrollHandle, Subscription, Window, prelude::*};

use super::Workspace;
use crate::settings::catalog::{Catalog, Group, Shortcut, Target};
use crate::settings::{SettingsStore, SidebarSection};
use crate::text_input::{InputEvent, TextInput};
use crate::theme;

pub(super) fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if rust_i18n::locale().starts_with("zh") {
        zh
    } else {
        en
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Quick {
    Catalog,
    Searches,
    SaveSearch,
    Mini,
    Branch,
    Paper,
    Preset(&'static str),
}

impl Quick {
    pub(super) const BUILTINS: [Self; 5] = [
        Self::Preset("today"),
        Self::Preset("last30"),
        Self::Preset("exe"),
        Self::Preset("config"),
        Self::Preset("large"),
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Catalog => tr("分类导航", "Catalog"),
            Self::Searches => tr("搜索收藏", "Favorite searches"),
            Self::SaveSearch => tr("收藏当前搜索…", "Save current search…"),
            Self::Mini => tr("迷你目录树", "Mini tree"),
            Self::Branch => tr("平铺分支视图", "Flat branch view"),
            Self::Paper => tr("纸文件夹", "Paper folders"),
            Self::Preset("today") => tr("今天修改的文件", "Modified today"),
            Self::Preset("last30") => tr("最近 30 分钟修改", "Last 30 minutes"),
            Self::Preset("exe") => tr("可执行文件 (.exe)", "Executables (.exe)"),
            Self::Preset("config") => tr("配置文件", "Configuration files"),
            Self::Preset("large") => tr("大于 1 GB 的文件", "Files over 1 GB"),
            Self::Preset(_) => unreachable!(),
        }
    }
}

#[derive(Default)]
pub(super) struct Panel {
    scroll: ScrollHandle,
    scrollbar: crate::scrollbar::ScrollbarDrag,
    edit: Option<Edit>,
}

#[derive(Clone)]
enum Change {
    NewGroup,
    SaveSearch(usize, String),
    Group(usize),
    Item(usize, usize),
}

struct Edit {
    // An editor in a second window may have reordered or removed the same shortcuts.
    snapshot: Arc<Catalog>,
    change: Change,
    name: Entity<TextInput>,
    _events: Subscription,
    confirm_remove: bool,
}

fn current(cx: &mut App) -> Arc<Catalog> {
    Arc::clone(&SettingsStore::global(cx).read(cx).settings.catalog)
}

fn update(cx: &mut App, change: impl FnOnce(&mut Catalog)) {
    SettingsStore::global(cx).update(cx, |store, cx| {
        store.update(|s| change(Arc::make_mut(&mut s.catalog)), cx);
    });
}

fn group_name(group: &Group) -> &str {
    if group.name.is_empty() {
        tr("我的收藏", "My shortcuts")
    } else {
        &group.name
    }
}

fn valid_path(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some() && !arke_core::site::off_disk(path)
}

impl Workspace {
    pub(super) fn catalog_visible(&self, cx: &App) -> bool {
        self.edit.is_none()
            && theme::classic()
            && !theme::sidebar_collapsed()
            && !self.page_shown()
            && SettingsStore::try_global(cx)
                .is_some_and(|store| store.read(cx).settings.catalog.visible)
    }

    fn catalog_note(&self, text: &'static str, cx: &mut Context<Self>) {
        self.active_view().update(cx, |e, cx| {
            e.notice.text = Some(text.into());
            cx.notify();
        });
    }

    pub(super) fn run_quick(&mut self, quick: Quick, window: &mut Window, cx: &mut Context<Self>) {
        if !theme::classic() || self.page_shown() || self.edit.is_some() {
            return;
        }
        self.focus_active(window, cx);
        match quick {
            Quick::Catalog | Quick::Searches => {
                let searches = quick == Quick::Searches;
                let close = self.catalog_visible(cx) && current(cx).searches_only == searches;
                self.show_catalog(!close, searches, window, cx);
            }
            Quick::SaveSearch => {
                if let Some(data) = self.capture_catalog_search(cx) {
                    self.show_catalog(true, true, window, cx);
                    self.edit_shortcut(Change::SaveSearch(0, data), window, cx);
                }
            }
            Quick::Mini => {
                let on = !SettingsStore::global(cx)
                    .read(cx)
                    .settings
                    .xy_style
                    .flag("mini_tree", false);
                if on && theme::sidebar_collapsed() {
                    self.collapse_sidebar(false, false, window, cx);
                }
                SettingsStore::global(cx).update(cx, |store, cx| {
                    store.update(
                        |s| {
                            let values = &mut Arc::make_mut(&mut s.xy_style).values;
                            if on {
                                values.insert("mini_tree".into(), "1".into());
                                s.set_hidden(SidebarSection::ThisPc, false);
                                s.collapsed_sections
                                    .retain(|section| *section != SidebarSection::ThisPc);
                            } else {
                                values.remove("mini_tree");
                            }
                        },
                        cx,
                    )
                });
            }
            Quick::Branch => self
                .active_view()
                .update(cx, |e, cx| e.toggle_branch_view(window, cx)),
            Quick::Paper => self.open_paper_folders(window, cx),
            Quick::Preset(data) => self.run_saved_query(data, window, cx),
        }
        cx.notify();
    }

    fn show_catalog(
        &mut self,
        show: bool,
        searches: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if show && theme::sidebar_collapsed() {
            self.collapse_sidebar(false, false, window, cx);
        }
        self.catalog = Panel::default();
        update(cx, |c| {
            c.visible = show;
            c.searches_only = searches;
            if c.groups.is_empty() {
                c.groups.push(Group::default());
            }
        });
        self.focus_active(window, cx);
        cx.notify();
    }

    fn run_saved_query(&mut self, data: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_active(window, cx);
        if !self
            .active_view()
            .update(cx, |e, cx| e.run_search_preset(data, window, cx))
        {
            self.catalog_note(
                tr(
                    "请检查当前目录、搜索条件和搜索范围。",
                    "Check the current folder, query and search scope.",
                ),
                cx,
            );
        }
    }

    fn capture_catalog_search(&self, cx: &mut Context<Self>) -> Option<String> {
        let data = self.active_view().read(cx).capture_search_preset(cx);
        if data.is_none() {
            self.catalog_note(
                tr(
                    "请先用 Ctrl+F 查找，或用 Ctrl+J 筛选，再收藏。",
                    "Start a search (Ctrl+F) or filter (Ctrl+J) before saving.",
                ),
                cx,
            );
        }
        data
    }

    fn add_catalog_paths(
        &mut self,
        group: usize,
        selection: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.active_view().read(cx);
        let paths = if selection {
            view.shelf_targets()
        } else {
            view.current_path()
                .map(|p| (p.to_owned(), true))
                .into_iter()
                .collect()
        };
        let c = current(cx);
        let Some(dest) = c.groups.get(group) else {
            return;
        };
        if paths.is_empty() || !paths.iter().all(|(p, _)| valid_path(p)) {
            self.catalog_note(
                tr(
                    "请先选择磁盘上的文件或文件夹。",
                    "Select files or folders on disk first.",
                ),
                cx,
            );
            return;
        }
        if dest.items.len() + paths.len() > 256 {
            self.catalog_note(
                tr(
                    "每个分类最多 256 项。",
                    "A category holds up to 256 shortcuts.",
                ),
                cx,
            );
            return;
        }
        let shortcuts = paths
            .into_iter()
            .map(|(p, dir)| Shortcut {
                name: arke_core::path::shown_name(&p),
                target: if dir {
                    Target::Folder(p)
                } else {
                    Target::File(p)
                },
            })
            .collect();
        let mut added = 0;
        update(cx, |c| added = c.add(group, shortcuts));
        if added == 0 {
            self.catalog_note(tr("该分类已包含所选项。", "Already in this category."), cx);
        }
        self.end_catalog_edit(window, cx);
    }

    fn edit_shortcut(&mut self, change: Change, window: &mut Window, cx: &mut Context<Self>) {
        let snapshot = current(cx);
        let suggested = match &change {
            Change::NewGroup => String::new(),
            Change::SaveSearch(_, _) => {
                self.active_view().read(cx).query.chars().take(80).collect()
            }
            Change::Group(g) => {
                let Some(group) = snapshot.groups.get(*g) else {
                    return;
                };
                group_name(group).to_owned()
            }
            Change::Item(g, i) => {
                let Some(item) = snapshot.groups.get(*g).and_then(|g| g.items.get(*i)) else {
                    return;
                };
                item.name.clone()
            }
        };
        let name = cx.new(|cx| TextInput::new(tr("输入名称", "Name").to_owned(), cx));
        name.update(cx, |input, cx| {
            input.set_text(suggested, cx);
            input.select_all_text(cx);
        });
        let events = cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            InputEvent::Cancel => this.end_catalog_edit(window, cx),
            InputEvent::Confirm => this.save_shortcut(window, cx),
            InputEvent::Changed => cx.notify(),
        });
        window.focus(&name.read(cx).focus_handle(cx), cx);
        self.catalog.edit = Some(Edit {
            snapshot,
            change,
            name,
            _events: events,
            confirm_remove: false,
        });
        cx.notify();
    }

    fn end_catalog_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.catalog.edit = None;
        self.focus_active(window, cx);
        cx.notify();
    }

    fn active_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Change> {
        let edit = self.catalog.edit.as_ref()?;
        if Arc::ptr_eq(&edit.snapshot, &current(cx)) {
            return Some(edit.change.clone());
        }
        self.end_catalog_edit(window, cx);
        self.catalog_note(
            tr(
                "分类已更改，请重新选择。",
                "Catalog changed. Select the item again.",
            ),
            cx,
        );
        None
    }

    fn save_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.active_edit(window, cx) else {
            return;
        };
        let Some(edit) = &self.catalog.edit else {
            return;
        };
        let name = edit.name.read(cx).committed_text().trim().to_owned();
        if name.is_empty() || name.chars().count() > 100 || name.chars().any(char::is_control) {
            self.catalog_note(
                tr(
                    "请输入 1 至 100 个字符的名称。",
                    "Use a name of 1 to 100 characters.",
                ),
                cx,
            );
            return;
        }
        let mut saved = true;
        update(cx, |c| match change {
            Change::NewGroup => c.groups.push(Group {
                name,
                ..Default::default()
            }),
            Change::Group(g) => c.groups[g].name = name,
            Change::Item(g, i) => c.groups[g].items[i].name = name,
            Change::SaveSearch(g, data) => {
                saved = c.add(
                    g,
                    vec![Shortcut {
                        name,
                        target: Target::Search(data),
                    }],
                ) != 0
            }
        });
        if !saved {
            self.catalog_note(
                tr(
                    "搜索已收藏，或该分类已满。",
                    "Search already saved or category full.",
                ),
                cx,
            );
        }
        self.end_catalog_edit(window, cx);
    }

    fn remove_shortcut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.active_edit(window, cx) else {
            return;
        };
        if let Some(edit) = &mut self.catalog.edit
            && !edit.confirm_remove
        {
            edit.confirm_remove = true;
            cx.notify();
            return;
        }
        update(cx, |c| match change {
            Change::Item(g, i) => {
                c.groups[g].items.remove(i);
            }
            Change::Group(g) if c.groups.len() > 1 => {
                c.groups.remove(g);
            }
            _ => {}
        });
        self.end_catalog_edit(window, cx);
    }

    fn move_shortcut(&mut self, down: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(change) = self.active_edit(window, cx) else {
            return;
        };
        let offset = if down { 1 } else { -1 };
        update(cx, |c| match change {
            Change::Group(g) => {
                let to = g.saturating_add_signed(offset).min(c.groups.len() - 1);
                c.groups.swap(g, to);
            }
            Change::Item(g, i) => {
                let items = &mut c.groups[g].items;
                let to = i.saturating_add_signed(offset).min(items.len() - 1);
                items.swap(i, to);
            }
            _ => {}
        });
        self.end_catalog_edit(window, cx);
    }
}
