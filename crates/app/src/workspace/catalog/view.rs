use super::*;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::workspace::TooltipBelowExt as _;
use gpui::{AnyElement, ClickEvent, Div, Stateful, div, relative};

fn button(id: impl Into<String>, text: impl Into<String>) -> Stateful<Div> {
    let id = id.into();
    let text = text.into();
    div()
        .id(gpui::SharedString::from(id.clone()))
        .debug_selector(move || id)
        .a11y_button(text.clone())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .min_w(theme::h_ctl_xs())
        .h(theme::h_ctl_xs())
        .px(theme::s_4())
        .cursor_pointer()
        .hover(|s| s.bg(theme::signal_wash()))
        .child(text)
}

fn row() -> Div {
    div()
        .flex()
        .flex_none()
        .w_full()
        .min_w_0()
        .items_center()
        .gap(theme::s_2())
}

fn link(id: String, title: &str, icon: Icon) -> Stateful<Div> {
    div()
        .id(gpui::SharedString::from(id.clone()))
        .debug_selector(move || id)
        .a11y_button(title.to_owned())
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(theme::h_row_side())
        .gap(theme::s_4())
        .pl(theme::s_8())
        .cursor_pointer()
        .hover(|s| s.bg(theme::signal_wash()))
        .child(crate::assets::tinted(
            icon,
            theme::icon_sm(),
            theme::text_muted(),
        ))
        .child(div().flex_1().min_w_0().truncate().child(title.to_owned()))
}

impl Workspace {
    pub(in crate::workspace) fn render_catalog(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if !self.catalog_visible(cx) {
            return None;
        }
        let snapshot = current(cx);
        let searches = snapshot.searches_only;
        let tab = |only: bool| {
            let title = if only {
                tr("搜索收藏", "Searches")
            } else {
                tr("分类导航", "Catalog")
            };
            button(
                if only {
                    "catalog-searches"
                } else {
                    "catalog-all"
                },
                title,
            )
            .when(searches == only, |d| {
                d.text_color(theme::signal())
                    .border_b_2()
                    .border_color(theme::signal())
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.show_catalog(true, only, window, cx)
            }))
        };
        let heading = row()
            .bg(theme::frame())
            .border_b_1()
            .border_color(theme::line())
            .child(tab(false))
            .child(tab(true))
            .child(div().flex_1())
            .child(
                button("catalog-create", "+")
                    .tooltip_below(tr("新建分类", "New category"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.edit_shortcut(Change::NewGroup, window, cx)
                    })),
            )
            .child(
                button("catalog-close", "×")
                    .tooltip_below(tr("关闭面板", "Close panel"))
                    .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.show_catalog(false, false, window, cx)
                    })),
            );
        let mut list = div()
            .id("catalog-rows")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.catalog.scroll)
            .flex()
            .flex_col()
            .pr(theme::s_6());
        if let Some(edit) = &self.catalog.edit {
            list = list.child(self.edit_controls(edit, window, cx));
        } else {
            for (g, group) in snapshot.groups.iter().enumerate() {
                let name = group_name(group);
                let title = format!("{}  {name}", if group.folded { "+" } else { "−" });
                let head = row()
                    .bg(theme::wash())
                    .child(
                        div()
                            .id(("category", g))
                            .flex_1()
                            .min_w_0()
                            .px(theme::s_6())
                            .h(theme::h_row_side())
                            .flex()
                            .items_center()
                            .a11y_button(name.to_owned())
                            .aria_expanded(!group.folded)
                            .cursor_pointer()
                            .child(div().truncate().child(title))
                            .on_click(cx.listener(move |_, _: &ClickEvent, _, cx| {
                                update(cx, |c| {
                                    if let Some(group) = c.groups.get_mut(g) {
                                        group.folded = !group.folded;
                                    }
                                });
                            })),
                    )
                    .child(
                        button(format!("catalog-manage-{g}"), "…")
                            .tooltip_below(tr("管理分类", "Manage category"))
                            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                this.edit_shortcut(Change::Group(g), window, cx)
                            })),
                    );
                list = list.child(head);
                if group.folded {
                    continue;
                }
                let add = row()
                    .pl(theme::s_4())
                    .text_color(theme::signal())
                    .text_size(theme::fs_12())
                    .when(!searches, |r| {
                        r.child(
                            button(format!("catalog-folder-{g}"), tr("+ 目录", "+ Folder"))
                                .tooltip_below(tr("收藏当前目录", "Add current folder"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.add_catalog_paths(g, false, window, cx)
                                })),
                        )
                        .child(
                            button(format!("catalog-files-{g}"), tr("+ 选中", "+ Items"))
                                .tooltip_below(tr(
                                    "收藏选中的文件、程序或文件夹",
                                    "Add selected files, apps or folders",
                                ))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.add_catalog_paths(g, true, window, cx)
                                })),
                        )
                    })
                    .child(
                        button(
                            format!("catalog-save-{g}"),
                            if searches {
                                Quick::SaveSearch.label()
                            } else {
                                tr("+ 搜索", "+ Search")
                            },
                        )
                        .tooltip_below(Quick::SaveSearch.label())
                        .on_click(cx.listener(
                            move |this, _: &ClickEvent, window, cx| {
                                if let Some(data) = this.capture_catalog_search(cx) {
                                    this.edit_shortcut(Change::SaveSearch(g, data), window, cx);
                                }
                            },
                        )),
                    );
                list = list.child(add);
                for (i, item) in group.items.iter().enumerate() {
                    if searches && !matches!(item.target, Target::Search(_)) {
                        continue;
                    }
                    let (icon, tip) = match &item.target {
                        Target::Folder(p) => (Icon::Folder, arke_core::path::shown_text(p)),
                        Target::File(p) => (Icon::FileExt, arke_core::path::shown_text(p)),
                        Target::Search(_) => (
                            Icon::Search,
                            tr("按已保存的范围查找", "Run with saved scope").to_owned(),
                        ),
                    };
                    let reference = Arc::clone(&snapshot);
                    let open = link(format!("catalog-open-{g}-{i}"), &item.name, icon)
                        .tooltip_below(tip)
                        .on_click(cx.listener(move |this, ev: &ClickEvent, window, cx| {
                            if !Arc::ptr_eq(&reference, &current(cx)) {
                                return;
                            }
                            match &reference.groups[g].items[i].target {
                                Target::Folder(p) if valid_path(p) => {
                                    this.open_clicked(p.clone(), ev.modifiers(), window, cx)
                                }
                                Target::File(p) if valid_path(p) => {
                                    this.open_with_shell(p.clone(), cx)
                                }
                                Target::Search(data) => this.run_saved_query(data, window, cx),
                                _ => this.catalog_note(tr("路径无效。", "Invalid path."), cx),
                            }
                        }));
                    list = list.child(
                        row().child(open).child(
                            button(format!("catalog-edit-{g}-{i}"), "…")
                                .tooltip_below(tr("编辑或移除快捷方式", "Edit or remove shortcut"))
                                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                                    this.edit_shortcut(Change::Item(g, i), window, cx)
                                })),
                        ),
                    );
                }
            }
            let label = tr("一键搜索 · 含子目录", "Search · include subfolders");
            list = list.child(
                row().bg(theme::wash()).child(
                    button(
                        "catalog-builtins",
                        format!(
                            "{}  {label}",
                            if snapshot.presets_folded { "+" } else { "−" }
                        ),
                    )
                    .on_click(cx.listener(|_, _: &ClickEvent, _, cx| {
                        update(cx, |c| c.presets_folded = !c.presets_folded)
                    })),
                ),
            );
            if !snapshot.presets_folded {
                for action in Quick::BUILTINS {
                    if let Quick::Preset(id) = action {
                        list = list.child(
                            row().child(
                                link(format!("catalog-preset-{id}"), action.label(), Icon::Search)
                                    .on_click(cx.listener(
                                        move |this, _: &ClickEvent, window, cx| {
                                            this.run_quick(action, window, cx)
                                        },
                                    )),
                            ),
                        );
                    }
                }
            }
        }
        Some(
            div()
                .id("classic-catalog")
                .debug_selector(|| "classic-catalog".to_owned())
                .flex()
                .flex_col()
                .w_full()
                .h(relative(0.46))
                .max_h(theme::scaled_px(402.))
                .flex_none()
                .border_t_1()
                .border_color(theme::line_strong())
                .bg(theme::list_paper(true))
                .text_color(theme::list_ink())
                .text_size(theme::fs_controls(theme::fs_14()))
                .font_family(theme::controls_font())
                .overflow_hidden()
                .child(heading)
                .child(div().relative().min_h_0().flex_1().child(list).child(
                    crate::scrollbar::scrollbar(
                        self.catalog.scroll.clone(),
                        self.catalog.scrollbar.clone(),
                    ),
                ))
                .into_any_element(),
        )
    }

    fn edit_controls(&self, edit: &Edit, window: &Window, cx: &mut Context<Self>) -> Div {
        let modifying = matches!(edit.change, Change::Group(_) | Change::Item(..));
        let title = match edit.change {
            Change::NewGroup => tr("新建分类", "New category"),
            Change::Group(_) => tr("编辑分类", "Edit category"),
            Change::Item(..) => tr("编辑快捷方式", "Edit shortcut"),
            Change::SaveSearch(..) => tr("收藏当前搜索", "Save current search"),
        };
        let mut body = div()
            .flex()
            .flex_col()
            .p(theme::s_6())
            .gap(theme::s_6())
            .child(title)
            .child(
                row().child(
                    crate::components::field(&edit.name, window, cx)
                        .flex_1()
                        .min_w_0(),
                ),
            )
            .child(
                row()
                    .child(
                        button("catalog-confirm", tr("保存", "Save"))
                            .text_color(theme::signal())
                            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                                this.save_shortcut(window, cx)
                            })),
                    )
                    .child(
                        button("catalog-cancel", tr("取消", "Cancel")).on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.end_catalog_edit(window, cx),
                        )),
                    ),
            );
        if modifying {
            let reorder = |down| {
                button(
                    if down { "catalog-down" } else { "catalog-up" },
                    if down { "↓" } else { "↑" },
                )
                .tooltip_below(if down {
                    tr("下移", "Move down")
                } else {
                    tr("上移", "Move up")
                })
                .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                    this.move_shortcut(down, window, cx)
                }))
            };
            let removable =
                !matches!(edit.change, Change::Group(_)) || edit.snapshot.groups.len() > 1;
            body = body.child(row().child(reorder(false)).child(reorder(true)).when(
                removable,
                |r| {
                    r.child(
                        button(
                            "catalog-remove",
                            if edit.confirm_remove {
                                tr("确认移除", "Confirm")
                            } else {
                                tr("移除", "Remove")
                            },
                        )
                        .text_color(theme::danger())
                        .on_click(cx.listener(
                            |this, _: &ClickEvent, window, cx| this.remove_shortcut(window, cx),
                        )),
                    )
                },
            ));
            if edit.confirm_remove {
                body = body.child(div().text_size(theme::fs_12()).child(tr(
                    "仅移除所选收藏或整个分类中的快捷方式，不删除原文件。",
                    "Only shortcuts are removed, never the original files.",
                )));
            }
            if let Change::Item(g, i) = edit.change
                && matches!(edit.snapshot.groups[g].items[i].target, Target::Search(_))
            {
                body = body.child(
                    button(
                        "catalog-replace",
                        tr("用当前搜索替换条件", "Replace with current search"),
                    )
                    .text_color(theme::signal())
                    .on_click(cx.listener(
                        move |this, _: &ClickEvent, window, cx| {
                            if this.active_edit(window, cx).is_some()
                                && let Some(data) = this.capture_catalog_search(cx)
                            {
                                update(cx, |c| c.groups[g].items[i].target = Target::Search(data));
                                this.end_catalog_edit(window, cx);
                            }
                        },
                    )),
                );
            }
        }
        body
    }
}
