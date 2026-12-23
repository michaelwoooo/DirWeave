//! The picker and editor live in the sidebar's window. Only the collections are shared.
use super::*;
use crate::components::{Button, ButtonVariant, IconButton, IconButtonSize};
use crate::keynav::KeyStop as _;
use crate::settings::SettingsStore;
use crate::shelf::{PaperError, paper_label as label};
use crate::text_input::{InputEvent, TextInput};
use gpui::{Entity, Focusable as _, Subscription};
use std::cell::Cell;

#[derive(Default)]
pub(in crate::workspace) struct PaperPanel {
    mode: Mode,
    reveal: Cell<bool>,
    pub(super) menu_origin: Cell<Option<u64>>,
}

#[derive(Default)]
enum Mode {
    #[default]
    Idle,
    Choose,
    Edit {
        rename: Option<u64>,
        input: Entity<TextInput>,
        error: Option<PaperError>,
        _events: Subscription,
    },
    Confirm {
        id: u64,
        remove: bool,
        name: String,
    },
}

impl Workspace {
    pub(in crate::workspace) fn open_paper_folders(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if theme::sidebar_collapsed() {
            self.collapse_sidebar(false, false, window, cx);
        }
        SettingsStore::global(cx).update(cx, |store, cx| {
            if store.settings.is_hidden(SidebarSection::Shelf) {
                store.update(|s| s.set_hidden(SidebarSection::Shelf, false), cx);
            }
        });
        self.sidebar.update(cx, |sidebar, cx| {
            sidebar.shelf_open = true;
            sidebar.paper.mode = Mode::Choose;
            sidebar.paper.reveal.set(true);
            cx.notify();
        });
        let fs = Arc::clone(&self.services.fs);
        ShelfStore::global(cx).update(cx, |s, cx| s.recheck(fs, cx));
        cx.notify();
    }

    fn choose_paper(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let fs = Arc::clone(&self.services.fs);
        ShelfStore::global(cx).update(cx, |store, cx| {
            if store.select_folder(id, cx) {
                store.recheck(fs, cx);
            }
        });
        self.end_paper_edit(window, cx);
    }

    fn end_paper_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sidebar.update(cx, |s, cx| {
            s.paper.mode = Mode::Idle;
            cx.notify();
        });
        self.focus_active(window, cx);
    }

    fn edit_paper(&mut self, rename: Option<u64>, window: &mut Window, cx: &mut Context<Self>) {
        let store = ShelfStore::global(cx);
        let store = store.read(cx);
        let current = match rename {
            Some(id) if id == store.active_id() => {
                store.active_name().unwrap_or_default().to_owned()
            }
            Some(_) => return,
            None => String::new(),
        };
        let input = cx.new(|cx| {
            let mut input = TextInput::new(label("name"), cx).key_stop();
            input.set_text(current, cx);
            input.select_all_text(cx);
            input
        });
        let focus = input.read(cx).focus_handle(cx);
        let events = cx.subscribe_in(&input, window, |ws, _, event, window, cx| match event {
            InputEvent::Confirm => ws.save_paper_name(window, cx),
            InputEvent::Cancel => ws.end_paper_edit(window, cx),
            InputEvent::Changed => ws.sidebar.update(cx, |s, cx| {
                if let Mode::Edit { error, .. } = &mut s.paper.mode
                    && error.take().is_some()
                {
                    cx.notify();
                }
            }),
        });
        self.sidebar.update(cx, |s, cx| {
            s.paper.mode = Mode::Edit {
                rename,
                input,
                error: None,
                _events: events,
            };
            s.paper.reveal.set(true);
            cx.notify();
        });
        window.focus(&focus, cx);
    }

    fn save_paper_name(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Mode::Edit { rename, input, .. } = &self.sidebar.read(cx).paper.mode else {
            return;
        };
        let rename = *rename;
        let name = input.read(cx).committed_text();
        let result =
            ShelfStore::global(cx).update(cx, |store, cx| store.name_folder(rename, &name, cx));
        match result {
            Ok(()) => self.end_paper_edit(window, cx),
            Err(problem) => self.sidebar.update(cx, |s, cx| {
                if let Mode::Edit { error, .. } = &mut s.paper.mode {
                    *error = Some(problem);
                    cx.notify();
                }
            }),
        }
    }

    pub(super) fn ask_remove_paper(&mut self, remove: bool, cx: &mut Context<Self>) {
        let store = ShelfStore::global(cx);
        let Some(name) = store.read(cx).active_name().map(str::to_owned) else {
            return;
        };
        let id = store.read(cx).active_id();
        self.sidebar.update(cx, |s, cx| {
            s.shelf_open = true;
            s.paper.mode = Mode::Confirm { id, remove, name };
            s.paper.reveal.set(true);
            cx.notify();
        });
    }

    fn confirm_paper(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Mode::Confirm { id, remove, .. } = self.sidebar.read(cx).paper.mode else {
            return;
        };
        let fs = Arc::clone(&self.services.fs);
        ShelfStore::global(cx).update(cx, |store, cx| {
            if id == 0 || id != store.active_id() {
                return;
            }
            if remove {
                store.discard_folder(id, cx);
                store.recheck(fs, cx);
            } else {
                store.clear(cx);
            }
        });
        self.end_paper_edit(window, cx);
    }
}

fn tool(id: &'static str, icon: Icon, text: &'static str) -> IconButton {
    IconButton::new(id, icon, label(text))
        .size(IconButtonSize::Compact)
        .key_stop()
        .tooltip(crate::workspace::tooltip(label(text).to_owned()))
}

fn line() -> gpui::Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .min_w_0()
        .px(theme::s_4())
        .gap(theme::s_2())
        .py(theme::s_2())
}

impl Sidebar {
    fn paper_tools(&self, id: u64, cx: &Context<Self>) -> AnyElement {
        let show = matches!(self.paper.mode, Mode::Choose);
        let mut row = line().relative().flex_wrap();
        if self.paper.reveal.take() {
            let below = super::super::sidebar::SectionRuns::of(Workspace::horizontal_tabs(cx), cx)
                .below
                .contains(&crate::layout::Item::Shelf);
            let sidebar = cx.weak_entity();
            row = row.child(
                gpui::canvas(
                    move |mut bounds, window, cx| {
                        window.defer(cx, move |_, cx| {
                            let _ = sidebar.update(cx, |s, cx| {
                                bounds.origin.y -= theme::h_row_side();
                                bounds.size.height += theme::h_row_side() * 4.;
                                s.reveal_row(bounds, below);
                                cx.notify();
                            });
                        });
                    },
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            );
        }
        row.child(
            Button::new(
                "paper-picker",
                format!("{} {}", label("title"), if show { "▴" } else { "▾" }),
            )
            .key_stop()
            .variant(ButtonVariant::Subtle)
            .on_click(cx.listener(move |s, _: &ClickEvent, _, cx| {
                s.paper.mode = if show { Mode::Idle } else { Mode::Choose };
                cx.notify();
            })),
        )
        .child(
            tool("paper-new", Icon::Plus, "new")
                .on_click(self.on_window(|ws, _, window, cx| ws.edit_paper(None, window, cx))),
        )
        .when(id != 0, |d| {
            d.child(tool("paper-rename", Icon::Rename, "rename").on_click(
                self.on_window(move |ws, _, window, cx| ws.edit_paper(Some(id), window, cx)),
            ))
            .child(
                tool("paper-remove", Icon::Trash, "remove")
                    .danger(true)
                    .on_click(self.on_window(|ws, _, _, cx| ws.ask_remove_paper(true, cx))),
            )
        })
        .into_any_element()
    }

    fn paper_choice(&self, id: u64, name: &str, count: usize, active: u64) -> AnyElement {
        let selected = id == active;
        let display = format!("{}  ({count})", name);
        div()
            .id(gpui::ElementId::from(("paper-choose", id)))
            .debug_selector(move || format!("paper-choose-{id}"))
            .a11y(gpui::Role::Button, display.clone())
            .aria_selected(selected)
            .key_stop()
            .h(theme::h_row_side())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            .px(theme::s_8())
            .cursor_pointer()
            .hover(|s| s.bg(theme::wash()))
            .child(
                svg()
                    .path(Icon::Check.path())
                    .size(theme::icon_sm())
                    .flex_none()
                    .text_color(theme::text_muted())
                    .when(!selected, |i| i.invisible()),
            )
            .child(div().truncate().min_w_0().child(display.clone()))
            .tooltip(crate::workspace::tooltip(display))
            .on_click(self.on_window(move |ws, _, window, cx| ws.choose_paper(id, window, cx)))
            .into_any_element()
    }

    pub(super) fn paper_rows(&self, store: &ShelfStore, cx: &Context<Self>) -> Vec<AnyElement> {
        let id = store.active_id();
        let mut rows = vec![self.paper_tools(id, cx)];
        let cancel = || {
            tool("paper-cancel", Icon::Close, "cancel")
                .on_click(self.on_window(|ws, _, window, cx| ws.end_paper_edit(window, cx)))
        };
        match &self.paper.mode {
            Mode::Idle => {}
            Mode::Choose => {
                rows.push(self.paper_choice(0, &t!("shelf.title"), store.original_count(), id));
                rows.extend(
                    store
                        .paper_folders()
                        .map(|(key, name, count)| self.paper_choice(key, name, count, id)),
                );
            }
            Mode::Edit { input, error, .. } => {
                rows.push(
                    line()
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .h(theme::s_24())
                                .px(theme::s_4())
                                .flex()
                                .items_center()
                                .bg(theme::surface())
                                .border_1()
                                .border_color(theme::signal_line())
                                .child(crate::a11y::label_scope(label("name").into()))
                                .child(input.clone())
                                .child(crate::a11y::end_label_scope()),
                        )
                        .child(tool("paper-save", Icon::Check, "save").on_click(
                            self.on_window(|ws, _, window, cx| ws.save_paper_name(window, cx)),
                        ))
                        .child(cancel())
                        .into_any_element(),
                );
                if let Some(error) = error {
                    let message = label(match error {
                        PaperError::InvalidName => "invalid",
                        PaperError::Duplicate => "duplicate",
                        PaperError::Limit => "limit",
                        PaperError::Unavailable => "unavailable",
                    });
                    rows.push(
                        div()
                            .id("paper-error")
                            .a11y_live(gpui::Role::Alert, message)
                            .child(crate::components::error_line(message))
                            .into_any_element(),
                    );
                }
                return rows;
            }
            Mode::Confirm {
                id: target,
                name,
                remove,
            } => {
                rows.push(
                    div()
                        .flex_none()
                        .px(theme::s_8())
                        .text_size(theme::fs_12())
                        .child(format!(
                            "{name} — {}",
                            label(if *remove { "confirm" } else { "clear" })
                        ))
                        .into_any_element(),
                );
                rows.push(
                    line()
                        .child(
                            Button::new("paper-confirm", label("save"))
                                .key_stop()
                                .disabled(id != *target)
                                .on_click(
                                    self.on_window(|ws, _, window, cx| {
                                        ws.confirm_paper(window, cx)
                                    }),
                                ),
                        )
                        .child(cancel())
                        .into_any_element(),
                );
                return rows;
            }
        }
        let can_add = !self.props.page_shown()
            && self.props.view.as_ref().is_some_and(|v| {
                let view = v.read(cx);
                if view.search.mode {
                    view.search_selected_count() != 0
                } else {
                    !view.selection.is_empty()
                }
            });
        let local_destination = self
            .shelf_destination(cx)
            .is_some_and(|path| path.is_absolute() && !arke_core::site::off_disk(&path))
            && self
                .props
                .view
                .as_ref()
                .is_some_and(|v| !v.read(cx).search.mode);
        let can_zip = local_destination
            && !store.shelf().is_empty()
            && !store.shelf().items().iter().any(|item| item.missing);
        rows.push(
            line()
                .flex_wrap()
                .child(
                    Button::new("paper-add", label("add"))
                        .key_stop()
                        .disabled(!can_add)
                        .variant(ButtonVariant::Subtle)
                        .tooltip(crate::workspace::tooltip(label("add_tip").to_owned()))
                        .on_click(self.on_window(move |ws, _, _, cx| {
                            if ws.page_shown() || ShelfStore::global(cx).read(cx).active_id() != id
                            {
                                return;
                            }
                            let items = ws.active_view().read(cx).shelf_targets();
                            ws.add_to_shelf_from_drop(items, cx);
                        })),
                )
                .when(id != 0, |d| {
                    d.child(
                        Button::new("paper-zip", label("zip"))
                            .key_stop()
                            .disabled(!can_zip)
                            .variant(ButtonVariant::Subtle)
                            .tooltip(crate::workspace::tooltip(
                                label(if local_destination {
                                    "zip_tip"
                                } else {
                                    "zip_folder"
                                })
                                .to_owned(),
                            ))
                            .on_click(self.on_window(move |ws, _, _, cx| {
                                let store = ShelfStore::global(cx);
                                let store = store.read(cx);
                                if ws.page_shown()
                                    || store.active_id() != id
                                    || store.shelf().items().iter().any(|item| item.missing)
                                {
                                    return;
                                }
                                let targets: Vec<_> = store
                                    .shelf()
                                    .items()
                                    .iter()
                                    .map(|i| (i.path.clone(), i.is_dir))
                                    .collect();
                                ws.active_view()
                                    .update(cx, |e, cx| e.compress_paper(&targets, cx));
                            })),
                    )
                })
                .into_any_element(),
        );
        rows
    }
}
