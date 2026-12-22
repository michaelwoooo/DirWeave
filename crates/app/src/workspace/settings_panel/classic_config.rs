use super::{SettingsStore, Workspace, registry::PageId, set};
use crate::platform::style_editor::{self, Change, Draft};
use crate::xy_style::Style;
use gpui::{ClipboardItem, Context, Window};
use std::path::Path;

impl Workspace {
    pub(in crate::workspace) fn plugin_manager(
        &mut self,
        mode: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::global_search::GlobalSearch;
        use style_editor::manager::{self, Event, State};
        let Some(owner) = crate::explorer::Explorer::owner_from(window) else {
            return false;
        };
        let initial = State::from_settings(&SettingsStore::global(cx).read(cx).settings);
        let shell = self.services.shell.clone();
        let (tx, rx) = flume::unbounded();
        crate::explorer::spawn_thread("plugin-manager", move || {
            manager::run(owner.raw(), mode, initial, shell, tx)
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(event) = rx.recv_async().await {
                let _ = this.update_in(cx, |_, _, cx| match event {
                    Event::Save(old, next, done) => {
                        let mut accepted = false;
                        set(cx, |s| accepted = next.merge(&old, s));
                        done(
                            accepted,
                            State::from_settings(&SettingsStore::global(cx).read(cx).settings),
                        );
                    }
                    Event::Status(retry, tx) => {
                        let index = GlobalSearch::global(cx);
                        if retry && let Some(index) = &index {
                            index.read(cx).retry_index_plugin();
                        }
                        let connected =
                            index.is_some_and(|g| g.read(cx).provider_name() == Some("Everything"));
                        let _ = tx.send(connected);
                    }
                    Event::Website(url) => crate::workspace::update_page::open_url(url, cx),
                });
            }
        })
        .detach();
        true
    }

    pub(in crate::workspace) fn configuration(
        &self,
        page: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(owner) = crate::explorer::Explorer::owner_from(window) else {
            return false;
        };
        let targets = if self.page_shown() || self.active_view().read(cx).off_disk() {
            Vec::new()
        } else {
            self.active_view()
                .read(cx)
                .selected_targets()
                .into_iter()
                .filter_map(|(p, _)| crate::xy_style::tag_key(&p))
                .collect()
        };
        let initial = Draft::new(&SettingsStore::global(cx).read(cx).settings, targets);
        let shell = self.services.shell.clone();
        let mut previous = initial.clone();
        let (tx, rx) = flume::unbounded();
        crate::explorer::spawn_thread("configuration", move || {
            style_editor::run(owner.raw(), initial, page, shell, move |change| {
                let _ = tx.send(change);
            });
        });
        cx.spawn_in(window, async move |this, cx| {
            while let Ok(change) = rx.recv_async().await {
                let _ = this.update_in(cx, |ws, window, cx| match change {
                    Change::Apply(next) => {
                        set(cx, |s| next.apply(&previous, s));
                        previous = next;
                    }
                    Change::Open(key) => {
                        let target = match key {
                            "Plugins" => {
                                ws.plugin_manager("manage", window, cx);
                                return;
                            }
                            "General" => PageId::General,
                            "Browsing" => PageId::Browsing,
                            "SidebarHome" => PageId::SidebarHome,
                            "Layout" => {
                                if let Some(page) = ws.pages.settings.take() {
                                    ws.dismiss_page(&page.owner, window, cx);
                                }
                                ws.open_layout_editor(window, cx);
                                return;
                            }
                            "ContextMenu" => PageId::ContextMenu,
                            "Shortcuts" => PageId::Shortcuts,
                            "Search" => PageId::Search,
                            "Integration" => PageId::Integration,
                            "TabsWindows" => PageId::TabsWindows,
                            "FileOps" => PageId::FileOps,
                            "About" => PageId::About,
                            _ => return,
                        };
                        ws.settings_tab(window, cx);
                        if let Some(page) = &ws.pages.settings {
                            page.panel
                                .update(cx, |panel, cx| panel.show_category(target.ix(), cx));
                        }
                    }
                    Change::Report(style, notify) => {
                        let view = ws.active_view().read(cx);
                        if ws.page_shown() || view.search.mode || view.off_disk() {
                            notify(false);
                            return;
                        }
                        let (Some(folder), Some(entries)) = (view.current_path(), view.view())
                        else {
                            notify(false);
                            return;
                        };
                        let folder = folder.to_path_buf();
                        let result = cx
                            .background_executor()
                            .spawn(async move { table(&style, &folder, &entries) });
                        cx.spawn(async move |_, cx| {
                            let data = result.await;
                            cx.update(|cx| cx.write_to_clipboard(ClipboardItem::new_string(data)));
                            notify(true);
                        })
                        .detach();
                    }
                });
            }
        })
        .detach();
        true
    }
}

fn table(style: &Style, folder: &Path, entries: &[arke_core::Entry]) -> String {
    let separator = match style.number("report_separator", 0) {
        1 => '\t',
        2 => ';',
        _ => ',',
    };
    let mut data = String::new();
    let mut row = |values: [&str; 3]| {
        for (index, v) in values.iter().enumerate() {
            if index > 0 {
                data.push(separator);
            }
            data.push('"');
            // Spreadsheet applications may interpret a filename as a formula even when quoted.
            if v.trim_start().starts_with(['=', '+', '-', '@']) {
                data.push('\'');
            }
            data.push_str(&v.replace('"', "\"\""));
            data.push('"');
        }
        data.push_str("\r\n");
    };
    if style.flag("report_header", true) {
        row(style_editor::report_titles());
    }
    for entry in entries {
        let path = if style.flag("report_paths", false) {
            folder.join(&*entry.name).display().to_string()
        } else {
            entry.name.to_string()
        };
        let size = if entry.is_dir_like() {
            String::new()
        } else {
            entry.size.to_string()
        };
        row([&path, &size, entry.extension()]);
    }
    data
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn report_quotes_names_and_protects_spreadsheets() {
        let mut style = Style::default();
        style.values.insert("report_header".into(), "0".into());
        let entry = arke_core::Entry::new("=a,b.txt", arke_core::EntryKind::File, 2, None, 0);
        assert_eq!(
            table(&style, Path::new(r"C:\folder"), &[entry]),
            "\"'=a,b.txt\",\"2\",\"txt\"\r\n"
        );
    }
}
