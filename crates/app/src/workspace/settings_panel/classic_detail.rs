//! One task at a time, in an owned window rather than a second settings navigator.
use super::registry::{GroupId, PageId, Row};
use super::*;
use crate::platform::style_editor::DetailRequest;
use crate::theme::UiFont as _;
use gpui::{TitlebarOptions, WindowBounds, WindowOptions, size};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Detail {
    Sidebar,
    FolderViews,
    Thumbnails,
    Menu,
    Shortcuts,
    Network,
    Index,
    Backup,
    General,
    FileOps,
    Programs,
    Preview,
    Tabs,
    Integration,
    About,
    Update,
}

impl Detail {
    fn parse(action: &str) -> Option<Self> {
        Some(match action {
            "SidebarHome" => Self::Sidebar,
            "FolderViews" => Self::FolderViews,
            "Thumbnails" => Self::Thumbnails,
            "ContextMenu" => Self::Menu,
            "Shortcuts" => Self::Shortcuts,
            "Network" => Self::Network,
            "Index" => Self::Index,
            "Backup" => Self::Backup,
            "General" => Self::General,
            "FileOps" => Self::FileOps,
            "Programs" => Self::Programs,
            "Preview" => Self::Preview,
            "TabsWindows" => Self::Tabs,
            "Integration" => Self::Integration,
            "About" => Self::About,
            "Update" => Self::Update,
            _ => return None,
        })
    }

    fn page(self) -> PageId {
        match self {
            Self::Sidebar => PageId::SidebarHome,
            Self::FolderViews | Self::Thumbnails => PageId::Browsing,
            Self::Menu => PageId::ContextMenu,
            Self::Shortcuts => PageId::Shortcuts,
            Self::Network | Self::Index => PageId::Search,
            Self::General | Self::Backup => PageId::General,
            Self::FileOps => PageId::FileOps,
            Self::Programs | Self::Preview | Self::Integration => PageId::Integration,
            Self::Tabs => PageId::TabsWindows,
            Self::About | Self::Update => PageId::About,
        }
    }

    pub(super) fn includes(self, row: &Row) -> bool {
        match self {
            Self::FolderViews => row.key == "folder-views",
            Self::Thumbnails => matches!(row.key, "show-thumbnails" | "network-thumbnails"),
            Self::Network => {
                matches!(row.group, GroupId::Scope | GroupId::Network) || row.key == "global-search"
            }
            Self::Index => !matches!(row.group, GroupId::Scope | GroupId::Network),
            Self::Backup => row.group == GroupId::Data,
            Self::Programs => row.group == GroupId::Programs,
            Self::Preview => matches!(row.key, "external-preview" | "external-preview-switch"),
            Self::Update => matches!(
                row.key,
                "update" | "whats-new" | "whats-new-auto" | "update-route"
            ),
            Self::About => !Self::Update.includes(row),
            _ => true,
        }
    }

    fn height(self) -> f32 {
        match self {
            Self::Thumbnails | Self::FolderViews => 240.,
            Self::Preview | Self::Programs => 340.,
            Self::Backup | Self::Update => 430.,
            Self::About | Self::General | Self::FileOps | Self::Tabs | Self::Sidebar => 520.,
            _ => 660.,
        }
    }
}

impl Workspace {
    pub(in crate::workspace) fn native_configuration(&self, window: &Window, cx: &mut App) -> bool {
        SettingsStore::global(cx).read(cx).settings.classic()
            && crate::shell::window_ref(window).is_some()
    }

    pub(super) fn configuration_detail(
        &self,
        request: DetailRequest,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(detail) = Detail::parse(request.action) {
            self.open_detail(detail, request.title.clone(), Some(request), window, cx);
        }
    }

    pub(super) fn open_detail(
        &self,
        detail: Detail,
        title: String,
        request: Option<DetailRequest>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<SettingsPanel>> {
        let owner = request
            .as_ref()
            .map(|r| r.owner)
            .or_else(|| crate::shell::window_ref(window).map(|w| w.raw()));
        let display = window.display(cx);
        let screen = display.as_ref().map(|d| d.bounds().size);
        let dimensions = size(theme::scaled_px(752.), theme::scaled_px(detail.height()));
        let dimensions = screen.map_or(dimensions, |s| {
            size(
                dimensions.width.min(s.width),
                dimensions.height.min((s.height - px(72.)).max(px(200.))),
            )
        });
        let id = display.map(|d| d.id());
        let bounds = Bounds::centered(id, dimensions, cx);
        let options = WindowOptions {
            display_id: id,
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(
                px(500.).min(dimensions.width),
                px(220.).min(dimensions.height),
            )),
            titlebar: Some(TitlebarOptions {
                title: Some(
                    if detail == Detail::About {
                        title
                    } else {
                        format!("{title} - DirWeave")
                    }
                    .into(),
                ),
                appears_transparent: false,
                ..Default::default()
            }),
            app_id: crate::app_windows::window_app_id(),
            ..Default::default()
        };
        let workspace = cx.weak_entity();
        let services = (self.services.fs.clone(), self.services.shell.clone());
        let navigate = Rc::new(Cell::new(false));
        let leaving = Rc::clone(&navigate);
        let opened = cx.open_window(options, move |child, cx| {
            if let (Some(owner), Some(hwnd)) = (owner, crate::shell::window_ref(child)) {
                crate::platform::style_editor::own_detail(hwnd.raw(), owner);
            }
            cx.new(|cx| {
                let mut panel =
                    SettingsPanel::new(workspace.clone(), services, Rc::default(), child, cx);
                panel.detail = Some(detail);
                panel.show_category(detail.page().ix(), cx);
                child.focus(&panel.focus, cx);
                match detail {
                    Detail::Backup => {
                        panel.expanded.insert("backup");
                    }
                    Detail::Menu => panel.open_menu_editor(child, cx),
                    Detail::Update => {
                        panel.expanded.insert("update");
                    }
                    _ => {}
                }
                if let Some(request) = request {
                    panel._subscriptions.push(cx.on_release(move |_, cx| {
                        request.finish(&SettingsStore::global(cx).read(cx).settings, leaving.get());
                    }));
                }
                if let Some(parent) = workspace.upgrade() {
                    panel._subscriptions.push(cx.observe_release_in(
                        &parent,
                        child,
                        |_, _, child, _| child.remove_window(),
                    ));
                }
                panel
            })
        });
        let handle = opened
            .map_err(|err| log::error!("Configuration dialog: {err:#}"))
            .ok()?;
        let panel = handle.update(cx, |_, _, cx| cx.entity()).ok()?;
        if detail == Detail::Update {
            check_for_updates(cx);
        }
        let events = cx.subscribe_in(
            &panel,
            window,
            move |ws, panel, event: &SettingsEvent, window, cx| {
                if let SettingsEvent::Browse(what) = event {
                    let owner = handle
                        .update(cx, |_, child, _| crate::shell::window_ref(child))
                        .ok()
                        .flatten();
                    ws.browse(*what, panel.downgrade(), owner, cx);
                    return;
                }
                if !matches!(event, SettingsEvent::Export | SettingsEvent::Report(_)) {
                    // A link to a file, the guide or release notes needs the workspace in front.
                    navigate.set(!matches!(event, SettingsEvent::Close));
                    let _ = handle.update(cx, |_, child, _| child.remove_window());
                }
                if !matches!(event, SettingsEvent::Close) {
                    ws.on_settings_event(panel, event, window, cx);
                }
            },
        );
        panel.update(cx, |p, _| p._subscriptions.push(events));
        Some(panel)
    }
}

impl SettingsPanel {
    pub(super) fn render_detail(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(popup) = self.dropdown_window.take() {
            App::defer(cx, move |cx| {
                let _ = popup.update(cx, |_, window, _| window.refresh());
            });
        }
        self.sync_dropdown_popup(window, cx);
        if window.focused(cx).is_none() {
            window.focus(&self.focus, cx);
        }
        crate::keynav::set_view(Some(self.scroll.clone()));
        let settings = SettingsStore::global(cx).read(cx).settings.clone();
        let rows = self.render_content(&settings, window, cx);
        let zh = rust_i18n::locale().starts_with("zh");
        let body = div()
            .id("detail-scroll")
            .size_full()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .child(
                div()
                    .w_full()
                    .p(theme::s_12())
                    .flex()
                    .flex_col()
                    .gap(theme::s_8())
                    .children(rows),
            );
        div()
            .id("classic-detail")
            .debug_selector(|| "classic-detail".into())
            .key_context("SettingsPage")
            .track_focus(&self.focus)
            .on_action(cx.listener(Self::close))
            .on_action(cx.listener(Self::dropdown_up))
            .on_action(cx.listener(Self::dropdown_down))
            .on_action(cx.listener(Self::dropdown_accept))
            .on_action(cx.listener(Self::next_control))
            .on_action(cx.listener(Self::prev_control))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(theme::frame())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::list_ink())
            .child(div().flex_1().min_h_0().relative().child(body).child(
                crate::scrollbar::scrollbar(self.scroll.clone(), Rc::clone(&self.scrollbar_drag)),
            ))
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_t_1()
                    .border_color(theme::line_strong())
                    .px(theme::s_12())
                    .py(theme::s_8())
                    .child(
                        div()
                            .text_size(theme::fs_12())
                            .text_color(theme::text_muted())
                            .child(if zh {
                                "此窗口中的更改即时生效。"
                            } else {
                                "Changes in this window apply immediately."
                            }),
                    )
                    .child(text_button(
                        "detail-close",
                        if zh { "关闭" } else { "Close" },
                        |_, window, _| window.remove_window(),
                    )),
            )
            .children(self.render_uninstall_dialog(cx))
            .children(self.reset_dialog(cx))
            .into_any_element()
    }
}

fn check_for_updates(cx: &mut App) {
    use crate::update::{self, UpdateState};
    if update::package_manager().is_none()
        && crate::update_quiet::host(cx).has_source()
        && matches!(
            UpdateState::get(cx),
            UpdateState::Idle | UpdateState::UpToDate | UpdateState::Failed(_)
        )
    {
        let channel = SettingsStore::global(cx).read(cx).settings.update_channel();
        update::start_check(channel, cx);
    }
}

#[cfg(test)]
impl Workspace {
    pub(crate) fn open_detail_for_test(
        &self,
        name: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<SettingsPanel> {
        self.open_detail(
            Detail::parse(name).unwrap(),
            name.to_owned(),
            None,
            window,
            cx,
        )
        .unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_classic_detail_button_resolves_to_its_own_controls() {
        let mut actions = HashMap::new();
        for line in include_str!("../../platform/style_editor/forms.tsv").lines() {
            let fields: Vec<_> = line.split('\t').collect();
            let name = fields[3];
            if !name.starts_with(char::is_uppercase)
                || matches!(name, "Report" | "Layout" | "Plugins")
            {
                continue;
            }
            let detail = Detail::parse(name).unwrap_or_else(|| panic!("{}: {name}", fields[0]));
            assert!(
                registry::ROWS
                    .iter()
                    .any(|r| r.page == detail.page() && detail.includes(r)),
                "{name}"
            );
            assert!(actions.insert(fields[0], detail).is_none());
        }
        assert_eq!(actions["thumb_more"], Detail::Thumbnails);
        assert_eq!(actions["more_backup"], Detail::Backup);
        assert_eq!(actions["more_update"], Detail::Update);
        assert_eq!(actions["about_version"], Detail::About);
        assert_eq!(actions.len(), 19);
        for r in registry::ROWS.iter().filter(|r| r.page == PageId::About) {
            assert_ne!(Detail::About.includes(r), Detail::Update.includes(r));
        }
    }
}
