//! Installed adapters, local program bindings and search provider status.
use super::rows::{card, set, switch, text_button};
use super::{Page, SettingsPanel};
use crate::assets::Icon;
use crate::plugins::{AUTO, Manifest, Problem};
use crate::settings::SettingsStore;
use crate::theme;
use gpui::{AnyElement, ClickEvent, Context, Window, div, prelude::*};
use rust_i18n::t;
use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;

pub(super) fn master(p: &Page<'_>, _: &mut Context<SettingsPanel>) -> AnyElement {
    card(
        Icon::Bolt,
        t!("plugins.master"),
        Some(t!("plugins.master_desc")),
        switch("plugins-master", p.s.plugins_enabled, |s| {
            s.plugins_enabled = !s.plugins_enabled
        }),
    )
}

pub(super) fn index(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let state = if !p.s.plugins_enabled || !p.s.search_everything {
        t!("plugins.disabled")
    } else if !p.s.global_search {
        t!("plugins.search_off")
    } else if let Some(name) =
        crate::global_search::GlobalSearch::global(cx).and_then(|g| g.read(cx).provider_name())
    {
        t!("plugins.connected", name = name)
    } else {
        t!("plugins.native")
    };
    card(
        Icon::Search,
        t!("brand.everything"),
        Some(state),
        switch("plugins-index", p.s.search_everything, |s| {
            s.search_everything = !s.search_everything
        }),
    )
}

pub(super) fn compare(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let tip = crate::commands::with_key(t!("plugins.compare_desc"), "plugin_compare", cx);
    card(
        Icon::Compare,
        t!("plugins.compare"),
        Some(Cow::Owned(tip)),
        switch("plugins-compare", p.s.compare_enabled, |s| {
            s.compare_enabled = !s.compare_enabled
        }),
    )
}

pub(super) fn provider(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let c = &p.s.plugins;
    let mut entries = c.choices();
    entries.insert(0, (AUTO.into(), t!("plugins.automatic").into_owned()));
    let options: Vec<_> = entries
        .iter()
        .enumerate()
        .map(|(i, (_, label))| (i, Cow::Owned(label.clone())))
        .collect();
    let selected = entries
        .iter()
        .position(|(id, _)| id == &c.selected)
        .unwrap_or(0);
    let desc = c.custom().map_or_else(
        || t!("plugins.priority"),
        |m| Cow::Owned(format!("{} · {}", m.id, t!(m.target_key()))),
    );
    let panel = cx.entity().downgrade();
    card(
        Icon::ViewList,
        t!("plugins.provider"),
        Some(desc),
        super::choice_with(
            "plugins-provider",
            &options,
            selected,
            move |i, cx| {
                let id = &entries[i].0;
                set(cx, |s| {
                    if id == AUTO || s.plugins.choices().iter().any(|(key, _)| key == id) {
                        Arc::make_mut(&mut s.plugins).selected.clone_from(id);
                    }
                });
                // Enter applies the option while the settings panel is already borrowed.
                let panel = panel.clone();
                cx.defer(move |cx| {
                    let _ = panel.update(cx, |p, cx| {
                        p.plugin_note = None;
                        cx.notify();
                    });
                });
            },
            None,
            p.ui,
        ),
    )
}

pub(super) fn program(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let c = &p.s.plugins;
    let path = c.bindings.get(&c.selected);
    let desc = path.map_or_else(
        || {
            if c.custom().is_some() {
                t!("plugins.unbound")
            } else {
                t!("plugins.find_desc")
            }
        },
        |path| Cow::Owned(path.display().to_string()),
    );
    let buttons = div()
        .flex()
        .items_center()
        .gap(theme::s_6())
        .when(c.selected != AUTO, |d| {
            d.child(text_button(
                "plugin-browse",
                t!("settings.browse"),
                cx.listener(|p, _: &ClickEvent, w, cx| p.plugin_pick(false, w, cx)),
            ))
        })
        .when(path.is_some(), |d| {
            d.child(text_button(
                "plugin-clear",
                t!("plugins.clear"),
                cx.listener(|p, _: &ClickEvent, w, cx| {
                    w.focus(&p.focus, cx);
                    set(cx, |s| {
                        let c = Arc::make_mut(&mut s.plugins);
                        c.bindings.remove(&c.selected);
                    });
                    p.plugin_note = None;
                    cx.notify();
                }),
            ))
        })
        .child(text_button(
            "plugin-check",
            t!("plugins.check"),
            cx.listener(|p, _: &ClickEvent, _, cx| p.check_program(cx)),
        ));
    card(
        Icon::Folder,
        t!("plugins.program"),
        Some(desc),
        buttons.into_any_element(),
    )
}

pub(super) fn install(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let buttons = div()
        .flex()
        .gap(theme::s_6())
        .items_center()
        .when(p.s.plugins.custom().is_some(), |d| {
            d.child(text_button(
                "plugin-remove",
                t!("plugins.remove"),
                cx.listener(|p, _: &ClickEvent, w, cx| {
                    w.focus(&p.focus, cx);
                    set(cx, |s| Arc::make_mut(&mut s.plugins).remove());
                    p.plugin_note = Some(t!("plugins.removed").into_owned());
                    cx.notify();
                }),
            ))
        })
        .child(text_button(
            "plugin-install",
            t!("plugins.add"),
            cx.listener(|p, _: &ClickEvent, w, cx| p.plugin_pick(true, w, cx)),
        ));
    div()
        .flex()
        .flex_col()
        .child(card(
            Icon::FolderPlus,
            t!("plugins.install"),
            Some(t!("plugins.trust")),
            buttons.into_any_element(),
        ))
        .when_some(p.panel.plugin_note.clone(), |d, note| {
            d.child(
                div()
                    .debug_selector(|| "plugin-feedback".into())
                    .px(theme::s_16())
                    .pb(theme::s_8())
                    .text_size(theme::fs_13())
                    .text_color(theme::text())
                    .child(note),
            )
        })
        .into_any_element()
}

enum Pick {
    Manifest(Manifest),
    Exe(PathBuf),
}

impl SettingsPanel {
    fn check_program(&mut self, cx: &mut Context<Self>) {
        let catalog = Arc::clone(&SettingsStore::global(cx).read(cx).settings.plugins);
        let snapshot = Arc::clone(&catalog);
        let job = cx
            .background_executor()
            .spawn(async move { catalog.locate() });
        cx.spawn(async move |this, cx| {
            let path = job.await;
            let _ = this.update(cx, |p, cx| {
                if Arc::ptr_eq(
                    &snapshot,
                    &SettingsStore::global(cx).read(cx).settings.plugins,
                ) {
                    p.plugin_note = Some(path.map_or_else(
                        || t!("plugins.no_program").into_owned(),
                        |p| t!("plugins.found", path = p.display()).into_owned(),
                    ));
                    cx.notify();
                }
            });
        })
        .detach();
    }
    fn plugin_pick(&mut self, install: bool, window: &mut Window, cx: &mut Context<Self>) {
        let shell = Arc::clone(&self.shell);
        let owner = crate::explorer::Explorer::owner_from(window);
        let catalog = Arc::clone(&SettingsStore::global(cx).read(cx).settings.plugins);
        let (title, filter, patterns) = if install {
            (t!("plugins.add"), t!("plugins.manifest"), "*.json")
        } else {
            (t!("plugins.program"), t!("openwith.filter"), "*.exe")
        };
        let request = crate::shell::PickRequest {
            title: title.into_owned(),
            filter_name: filter.into_owned(),
            patterns: patterns.into(),
            folder: None,
        };
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("plugin-picker", move || {
            let pick = match shell.pick_file(&request, owner) {
                Ok(None) => return,
                Ok(Some(path)) if install => Manifest::read(&path).map(Pick::Manifest),
                Ok(Some(path))
                    if crate::plugins::local_exe(&path)
                        && shell.is_local_disk(&path)
                        && path.is_file() =>
                {
                    Ok(Pick::Exe(path))
                }
                _ => Err(if install {
                    Problem::Manifest
                } else {
                    Problem::Program
                }),
            };
            let _ = tx.send(pick);
        });
        cx.spawn(async move |this, cx| {
            let Ok(pick) = rx.recv_async().await else {
                return;
            };
            let _ = this.update(cx, |p, cx| {
                let mut result = Err(Problem::Program);
                set(cx, |s| {
                    if !Arc::ptr_eq(&catalog, &s.plugins) {
                        return;
                    }
                    result = pick.and_then(|pick| match pick {
                        Pick::Manifest(m) => Arc::make_mut(&mut s.plugins).install(m),
                        Pick::Exe(path) => {
                            Arc::make_mut(&mut s.plugins).bind(&catalog.selected, path)
                        }
                    });
                });
                p.plugin_note = Some(
                    match result {
                        Ok(()) if install => t!("plugins.installed"),
                        Ok(()) => t!("plugins.bound"),
                        Err(e) => e.message(),
                    }
                    .into_owned(),
                );
                cx.notify();
            });
        })
        .detach();
    }
}
