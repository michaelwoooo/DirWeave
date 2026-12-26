//! Classic's single status row follows the active list, including in a two-pane window.

use gpui::{AnyElement, Context, div, prelude::*, px, relative};

use super::Workspace;
use crate::a11y::A11yExt as _;
use crate::theme;

impl Workspace {
    /// Called below the sidebar and panes, not inside either pane's scrollable area.
    pub(super) fn render_classic_status(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.classic_page(cx) && self.active_view().read(cx).display.status_chip {
            return Some(
                div()
                    .id("classic-page-status")
                    .debug_selector(|| "classic-page-status".into())
                    .flex()
                    .flex_none()
                    .items_center()
                    .h(theme::s_24())
                    .gap(theme::s_8())
                    .px(theme::s_8())
                    .border_t_1()
                    .border_color(theme::line_strong())
                    .bg(theme::frame_solid())
                    .text_size(theme::fs_12())
                    .child(crate::build_info::NAME)
                    .child(crate::build_info::DISPLAY_VERSION)
                    .child(div().flex_1())
                    .child(
                        rust_i18n::t!("brand.author", name = crate::build_info::AUTHOR)
                            .into_owned(),
                    )
                    .map(|row| Self::with_system_status(row, cx))
                    .into_any_element(),
            );
        }
        if self.page_shown() {
            return None;
        }
        let view = self.active_view();
        let pane = view.read(cx);
        if !pane.display.status_chip {
            return None;
        }
        let (info, selection, drive) = pane.classic_status_texts(cx)?;
        let row = div()
            .id("classic-status")
            .debug_selector(|| "classic-status".to_owned())
            .a11y_lazy(gpui::Role::Status, || {
                [
                    Some(info.as_str()),
                    Some(selection.as_str()),
                    drive.as_deref(),
                ]
                .into_iter()
                .flatten()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join(", ")
            });
        let (count, calculate) = view.update(cx, |pane, cx| {
            (pane.status_count(info, cx), pane.status_calculate(cx))
        });
        let divider = || {
            div()
                .flex_none()
                .w(px(1.))
                .h(theme::s_16())
                .bg(theme::line_strong())
        };
        let row = row
            .flex()
            .flex_none()
            .w_full()
            .h(theme::s_24())
            .items_center()
            .overflow_hidden()
            .gap(theme::s_8())
            .px(theme::s_8())
            .border_t_1()
            .border_color(theme::line_strong())
            .bg(theme::frame_solid())
            .text_size(theme::fs_12())
            .text_color(theme::text());
        if selection.is_empty() {
            return Some(
                row.child(div().flex_1().min_w_0().child(count))
                    .children(calculate)
                    .map(|row| Self::with_system_status(row, cx))
                    .into_any_element(),
            );
        }
        Some(
            row.child(
                div()
                    .flex()
                    .min_w(theme::scaled_px(100.))
                    .max_w(relative(0.30))
                    .child(count),
            )
            .child(divider())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(theme::s_8())
                    .overflow_hidden()
                    .child(
                        div()
                            .id("classic-status-selection")
                            .debug_selector(|| "classic-status-selection".to_owned())
                            .min_w_0()
                            .truncate()
                            .tooltip(super::tooltip(selection.clone()))
                            .child(selection),
                    )
                    .children(calculate),
            )
            .when_some(drive, |d, drive| {
                d.child(divider()).child(
                    div()
                        .id("classic-status-drive")
                        .debug_selector(|| "classic-status-drive".to_owned())
                        .min_w_0()
                        .max_w(relative(0.42))
                        .truncate()
                        .tooltip(super::tooltip(drive.clone()))
                        .child(drive),
                )
            })
            .map(|row| Self::with_system_status(row, cx))
            .into_any_element(),
        )
    }

    pub(crate) fn system_status_enabled(cx: &gpui::App) -> bool {
        cfg!(windows)
            && crate::settings::SettingsStore::try_global(cx).is_some_and(|store| {
                let settings = &store.read(cx).settings;
                settings.status_chip && settings.status_system
            })
    }

    /// Both the Classic window row and the per-pane rows have the same context menu.
    pub(crate) fn with_system_status(
        row: gpui::Stateful<gpui::Div>,
        cx: &gpui::App,
    ) -> gpui::Stateful<gpui::Div> {
        #[cfg(windows)]
        let row = row
            .on_mouse_down(gpui::MouseButton::Right, system::open_menu)
            .when(Self::system_status_enabled(cx), |row| {
                row.child(system::Summary)
            });
        #[cfg(not(windows))]
        let _ = cx;
        row
    }
}

#[cfg(windows)]
mod system {
    use std::time::Duration;

    use arke_core::format::format_size;
    use arke_taskmgr::{Metrics, SystemSampler};
    use gpui::{App, MouseDownEvent, Task, WeakEntity, Window, div, prelude::*, relative};
    use rust_i18n::t;

    use super::Workspace;
    use crate::a11y::A11yExt as _;
    use crate::settings::SettingsStore;
    use crate::theme;
    use crate::workspace::{arrange::LayoutAction, sidebar::SidebarAction, tooltip};

    pub(super) fn open_menu(event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        if let Some(Some(workspace)) = window.root::<Workspace>() {
            workspace.update(cx, |this, cx| {
                let on = Workspace::system_status_enabled(cx);
                let item = (
                    t!("status.system_toggle").into_owned().into(),
                    SidebarAction::Layout(LayoutAction::StatusSystem(on)),
                );
                this.open_sidebar_menu(event.position, vec![item], cx);
            });
        }
    }

    // Only drawn rows own the shared view. When the last one disappears, dropping its
    // task disconnects the worker even if the app stays in the tray.
    #[derive(IntoElement)]
    pub(super) struct Summary;

    struct Shared(WeakEntity<Counters>);
    impl gpui::Global for Shared {}

    impl RenderOnce for Summary {
        fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
            let slot = window.use_state(cx, |_, cx| {
                if let Some(view) = cx.try_global::<Shared>().and_then(|s| s.0.upgrade()) {
                    return view;
                }
                let view = cx.new(Counters::new);
                cx.set_global(Shared(view.downgrade()));
                view
            });
            slot.read(cx).clone()
        }
    }

    #[derive(Default)]
    struct Counters {
        text: String,
        task: Option<Task<()>>,
    }

    impl Counters {
        fn new(cx: &mut Context<Self>) -> Self {
            // A minimized window may not draw the frame removing the row immediately.
            let store = SettingsStore::global(cx);
            cx.observe(&store, |this, _, cx| this.sync(cx)).detach();
            let mut counters = Self::default();
            counters.sync(cx);
            counters
        }

        fn sync(&mut self, cx: &mut Context<Self>) {
            if !Workspace::system_status_enabled(cx) {
                self.task = None;
                self.text.clear();
                return;
            }
            if self.task.is_some() {
                return;
            }

            // Keep the sampler on its own thread. Only one request can be in flight;
            // a slow counter or a busy UI cannot accumulate samples or timer ticks.
            let (tick, ticks) = flume::bounded(1);
            let (send, samples) = flume::bounded(1);
            crate::explorer::spawn_thread("status-system", move || {
                let mut sampler = SystemSampler::new();
                while ticks.recv().is_ok() {
                    if send.send(sampler.sample()).is_err() {
                        break;
                    }
                }
            });
            self.task = Some(cx.spawn(async move |this, cx| {
                let mut baseline = true;
                while tick.send_async(()).await.is_ok() {
                    let Ok(metrics) = samples.recv_async().await else {
                        break;
                    };
                    // CPU and byte rates need a previous sample, not an initial zero.
                    if !baseline {
                        let text = summary(&metrics);
                        if this
                            .update(cx, |this, cx| {
                                if this.text != text {
                                    this.text = text;
                                    cx.notify();
                                }
                            })
                            .is_err()
                        {
                            break;
                        }
                    }
                    baseline = false;
                    cx.background_executor().timer(Duration::from_secs(2)).await;
                }
            }));
        }
    }

    fn summary(metrics: &Metrics) -> String {
        let rate = |bytes: f64| {
            t!("ops.rate_bytes", size = format_size(bytes.round() as u64)).into_owned()
        };
        let percent = |value: f64| value.clamp(0., 100.).round() as u8;
        t!(
            "status.system_values",
            cpu = percent(metrics.cpu),
            ram = percent(metrics.memory),
            read = rate(metrics.read),
            write = rate(metrics.write),
            down = rate(metrics.download),
            up = rate(metrics.upload)
        )
        .into_owned()
    }

    impl Render for Counters {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let text = if self.text.is_empty() {
                "CPU …"
            } else {
                self.text.as_str()
            };
            let hint = format!("{text}\n{}", t!("status.open_task_manager"));
            div()
                .id("status-system")
                .debug_selector(|| "status-system".to_owned())
                .a11y(gpui::Role::Button, hint.clone())
                .ml_auto()
                .flex_none()
                .max_w(relative(0.48))
                .truncate()
                .cursor_pointer()
                .hover(|s| s.bg(theme::wash_strong()))
                .tooltip(tooltip(hint))
                .on_click(|_, window, cx| {
                    if let Some(Some(workspace)) = window.root::<Workspace>() {
                        workspace.update(cx, |this, cx| this.open_task_manager(None, window, cx));
                    }
                })
                .child(text.to_owned())
        }
    }
}
