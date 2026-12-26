use super::{Change, Context, Focusable, Manager, Page, Reveal, Window, theme, tm, tr};
use crate::a11y::A11yExt as _;
use crate::media::{MediaKey, icon_source_px};
use crate::theme::UiFont as _;
use gpui::{
    AnyElement, ClickEvent, ClipboardItem, KeyDownEvent, MouseButton, MouseDownEvent, div,
    prelude::*, px, relative, uniform_list,
};
use std::ops::Range;
use std::path::Path;

fn process_icon_key(path: &Path, px: u32) -> Option<MediaKey> {
    if !path.is_absolute() || !path.extension()?.eq_ignore_ascii_case("exe") {
        return None;
    }
    let entry = arke_core::Entry::new(
        path.file_name()?.to_str()?,
        arke_core::EntryKind::File,
        0,
        None,
        0,
    );
    MediaKey::at(path.to_owned(), &entry, None).map(|key| key.with_icon_px(px))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    Tab(Page),
    ToggleTree,
    Pause,
    Refresh,
    History,
    Copy,
    Path,
    Command,
    Reveal(bool),
    End(bool),
    Change,
    Restart,
    Confirm,
    Cancel,
}
impl Op {
    fn warning(self) -> bool {
        matches!(self, Self::End(_) | Self::Confirm)
    }
    fn title(self, m: &Manager) -> &'static str {
        match self {
            Self::Tab(p) => p.label(),
            Self::ToggleTree => tr("进程树", "Tree"),
            Self::Pause if m.paused => tr("继续", "Resume"),
            Self::Pause => tr("暂停", "Pause"),
            Self::History if m.history_table => tr("曲线", "Charts"),
            Self::History => tr("数据表", "Table"),
            Self::Refresh => tr("刷新", "Refresh"),
            Self::Copy => tr("复制行", "Copy row"),
            Self::Path => tr("复制路径", "Copy path"),
            Self::Command => tr("复制命令行", "Copy command line"),
            Self::Reveal(false) => tr("定位文件", "Show in folder"),
            Self::Reveal(true) => tr("在另一窗格定位", "Show in other pane"),
            Self::End(true) => tr("结束进程树", "End process tree"),
            Self::End(false) => tr("结束进程", "End process"),
            Self::Change => match m.current().and_then(|r| r.change.as_ref()) {
                Some(Change::Startup(_, true)) => tr("启用", "Enable"),
                Some(Change::Startup(_, false)) => tr("禁用", "Disable"),
                Some(Change::Service(_, tm::ServiceAction::Start)) => {
                    tr("启动服务", "Start service")
                }
                _ => tr("停止服务", "Stop service"),
            },
            Self::Restart => tr("重启服务", "Restart service"),
            Self::Confirm => tr("确认执行", "Confirm"),
            Self::Cancel => tr("取消", "Cancel"),
        }
    }
}

impl Manager {
    fn actions(&self) -> Vec<Op> {
        let Some(row) = self.current() else {
            return Vec::new();
        };
        let mut actions = vec![];
        if row.process.is_some_and(tm::Id::valid) {
            if self.page != Page::Details {
                actions.push(Op::Tab(Page::Details));
            }
            actions.extend([Op::Tab(Page::Files), Op::Tab(Page::Handles)]);
        }
        if row.path.is_some() {
            actions.extend([Op::Reveal(false), Op::Reveal(true), Op::Path]);
        }
        if row.command.is_some() || row.process.is_some_and(tm::Id::valid) {
            actions.push(Op::Command);
        }
        actions.push(Op::Copy);
        if row.change.is_some() {
            actions.push(Op::Change);
        }
        if row.restart {
            actions.push(Op::Restart);
        }
        if let Some(id) = row.process
            && id.valid()
            && id.0 != std::process::id()
            && self.page != Page::Network
            && self.snapshot.processes.iter().any(|p| {
                tm::Id::from(p) == id && !p.windows_core && !p.stale && !p.counters_pending
            })
        {
            actions.extend([Op::End(false), Op::End(true)]);
        }
        actions
    }

    fn run(&mut self, op: Op, window: &mut Window, cx: &mut Context<Self>) {
        if self.changing || (self.confirm.is_some() && !matches!(op, Op::Cancel | Op::Confirm)) {
            return;
        }
        self.menu = None;
        self.notice.clear();
        window.focus(&self.focus, cx);
        cx.notify();
        match op {
            Op::Pause => {
                self.paused = !self.paused;
                if !self.paused {
                    self.refresh(cx);
                }
            }
            Op::Refresh => self.refresh(cx),
            Op::ToggleTree => {
                self.tree = !self.tree;
                self.filter(cx);
            }
            Op::History => self.history_table = !self.history_table,
            Op::Tab(page) => {
                if matches!(page, Page::Details | Page::Files | Page::Handles) {
                    if let Some(row) = self.current()
                        && let Some(id) = row.process
                        && id.valid()
                    {
                        self.process = Some(id);
                    } else if self.process.is_none()
                        || !matches!(self.page, Page::Details | Page::Files | Page::Handles)
                    {
                        return;
                    }
                }
                self.change_page(page, cx);
            }
            Op::Cancel => self.confirm = None,
            Op::Confirm => self.apply(cx),
            Op::Command if self.current().is_some_and(|r| r.command.is_none()) => {
                self.copy_process_command(cx);
            }
            Op::Copy | Op::Path | Op::Command => {
                if let Some(r) = self.current()
                    && let Some(text) = match op {
                        Op::Path => r.path.clone(),
                        Op::Command => r.command.clone(),
                        _ => Some(r.text()),
                    }
                {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    self.notice = tr("已复制", "Copied").into();
                }
            }
            Op::Reveal(other) => {
                if let Some(path) = self.current().and_then(|r| r.path.as_ref()) {
                    cx.emit(Reveal(path.into(), other));
                }
            }
            Op::End(tree) => self.confirm_end(tree),
            Op::Change | Op::Restart => {
                let Some(row) = self.current() else { return };
                let Some(mut action) = row.change.clone() else {
                    return;
                };
                if op == Op::Restart
                    && let Change::Service(_, ref mut state) = action
                {
                    *state = tm::ServiceAction::Restart;
                }
                self.confirm = Some((
                    format!(
                        "{} · {}\n{}",
                        op.title(self),
                        row.cells[0].text,
                        tr(
                            "这会更改 Windows 的运行状态或启动设置。",
                            "This changes Windows service or startup state."
                        )
                    ),
                    action,
                ));
            }
        }
    }

    fn copy_process_command(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self
            .current()
            .and_then(|r| r.process)
            .filter(|id| id.valid())
        else {
            return;
        };
        let command = cx.background_spawn(async move { id.details(None).command_line });
        let generation = self.generation;
        cx.spawn(async move |this, cx| {
            let text = command.await;
            let _ = this.update(cx, |this, cx| {
                if this.generation != generation
                    || this.current().and_then(|r| r.process) != Some(id)
                {
                    return;
                }
                this.notice = if let Some(text) = text {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    tr("已复制命令行", "Command line copied")
                } else {
                    tr(
                        "无法读取命令行，进程已退出或权限不足",
                        "Command line unavailable: exited or access denied",
                    )
                }
                .into();
                cx.notify();
            });
        })
        .detach();
    }

    fn key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let ctrl = e.keystroke.modifiers.control;
        if self.confirm.is_some() {
            if key == "escape" {
                self.run(Op::Cancel, window, cx);
            }
            cx.stop_propagation();
            return;
        }
        if self.search.read(cx).focus_handle(cx).is_focused(window) {
            return;
        }
        match key {
            "escape" if self.menu.is_some() => self.menu = None,
            "escape" if !self.search.read(cx).text().is_empty() => self.clear_filter(cx),
            "escape" if !Page::MAIN.contains(&self.page) => self.change_page(Page::Processes, cx),
            "escape" => window.remove_window(),
            "f" if ctrl && self.page != Page::Performance => {
                window.focus(&self.search.read(cx).focus_handle(cx), cx);
            }
            "f5" => self.run(Op::Refresh, window, cx),
            "c" if ctrl => self.run(Op::Copy, window, cx),
            "down" => self.move_selection(1),
            "up" => self.move_selection(-1),
            "enter" if self.current().and_then(|r| r.process).is_some() => {
                self.run(Op::Tab(Page::Details), window, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    fn button(&self, op: Op, menu: bool, cx: &mut Context<Self>) -> AnyElement {
        let label = op.title(self);
        let marked = matches!(op,Op::Tab(p) if p==self.page)
            || op == Op::ToggleTree && self.tree
            || op == Op::Pause && self.paused;
        let color = if op.warning() {
            theme::danger()
        } else {
            theme::text()
        };
        div()
            .id(gpui::SharedString::from(format!("task-{op:?}-{menu}")))
            .a11y(gpui::Role::Button, label)
            .flex()
            .flex_none()
            .items_center()
            .h(theme::scaled_px(27.))
            .px(theme::s_8())
            .cursor_pointer()
            .text_color(color)
            .when(menu, gpui::Styled::w_full)
            .when(marked, |d| {
                d.bg(theme::selection())
                    .font_weight(theme::FW_STRONG)
                    .border_b_2()
                    .border_color(theme::signal())
            })
            .when(op == Op::Confirm, |d| d.bg(theme::danger_wash(true)))
            .hover(|d| d.bg(theme::wash_strong()))
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| this.run(op, window, cx)))
            .child(label)
            .into_any_element()
    }

    fn process_icons(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        if !self.page.shows_process_names() {
            return Vec::new();
        }
        let side = theme::scaled_px(16.);
        let px = icon_source_px(f32::from(side), window.scale_factor());
        let view = cx.entity_id();
        self.media.update(cx, |store, cx| {
            let mut wanted = Vec::new();
            let icons = range
                .map(|n| {
                    let row = &self.table.rows[self.visible[n].0];
                    let image = row
                        .path
                        .as_deref()
                        .map(Path::new)
                        .filter(|p| store.media_allowed(p))
                        .and_then(|p| process_icon_key(p, px))
                        .and_then(|key| {
                            let image = store.get(&key);
                            wanted.push(key);
                            image
                        });
                    match image {
                        Some(image) => gpui::img(image).flex_none().size(side).into_any_element(),
                        None => gpui::svg()
                            .path(crate::assets::Icon::Window.path())
                            .text_color(theme::text_muted())
                            .flex_none()
                            .size(side)
                            .into_any_element(),
                    }
                })
                .collect();
            store.want(view, wanted, cx);
            icons
        })
    }

    fn rows(
        &self,
        range: Range<usize>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let mut icons = self.process_icons(range.clone(), window, cx).into_iter();
        range
            .map(|n| {
                let (i, depth) = self.visible[n];
                let row = &self.table.rows[i];
                let key = row.key.clone();
                let right = key.clone();
                let chosen = self.selected.as_ref() == Some(&key);
                let mut line = div()
                    .id(("task-row", n))
                    .a11y(gpui::Role::ListItem, row.text())
                    .flex()
                    .w_full()
                    .h(theme::scaled_px(25.))
                    .items_center()
                    .overflow_hidden()
                    .when(chosen, |d| d.bg(theme::selection()))
                    .when(!chosen, |d| d.hover(|d| d.bg(theme::wash())))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                            this.selected = Some(right.clone());
                            this.menu = Some(e.position);
                            window.focus(&this.focus, cx);
                            cx.notify();
                        }),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
                        this.menu = None;
                        this.selected = Some(key.clone());
                        window.focus(&this.focus, cx);
                        if e.click_count() == 2
                            && let Some(row) = this.current()
                        {
                            let op = if row.process.is_some() && this.page != Page::Details {
                                Op::Tab(Page::Details)
                            } else if row.path.is_some() && this.page != Page::Details {
                                Op::Reveal(false)
                            } else {
                                Op::Copy
                            };
                            this.run(op, window, cx);
                        }
                        cx.notify();
                    }));
                for (column, (cell, (_, width))) in
                    row.cells.iter().zip(&self.table.columns).enumerate()
                {
                    let text = cell.text.replace(['\r', '\n', '\t'], " ");
                    let field = div()
                        .id(("task-cell", column))
                        .flex_none()
                        .w(relative(*width / 100.))
                        .px(theme::s_6())
                        .tooltip(super::super::tooltip(text.clone()));
                    line = line.child(
                        if column == 0
                            && let Some(icon) = icons.next()
                        {
                            field
                                .flex()
                                .items_center()
                                .gap(theme::s_4())
                                .overflow_hidden()
                                .when(depth > 0, |d| {
                                    d.pl(theme::scaled_px(6. + 12. * depth.min(8) as f32))
                                        .child("└")
                                })
                                .child(icon)
                                .child(div().min_w_0().truncate().child(text))
                        } else {
                            field.truncate().child(text)
                        },
                    );
                }
                line.into_any_element()
            })
            .collect()
    }
    pub(super) fn scroll_body(&self, body: impl IntoElement) -> gpui::Div {
        div()
            .relative()
            .flex_1()
            .min_h_0()
            .child(body)
            .child(crate::scrollbar::scrollbar(
                self.scroll.0.borrow().base_handle.clone(),
                std::rc::Rc::clone(&self.scrollbar_drag),
            ))
    }

    fn list(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.visible.is_empty() {
            let msg = if self.loading && self.table.columns.is_empty() {
                tr("正在读取…", "Loading…")
            } else if !self.table.warning.is_empty() {
                &self.table.warning
            } else {
                tr("未找到匹配项", "No matches")
            };
            return div()
                .flex_1()
                .flex()
                .items_center()
                .justify_center()
                .text_color(theme::text_muted())
                .child(msg.to_string())
                .into_any_element();
        }
        let mut header = div()
            .flex()
            .flex_none()
            .h(theme::scaled_px(27.))
            .bg(theme::frame_solid())
            .border_b_1()
            .border_color(theme::line());
        for (n, (label, w)) in self.table.columns.iter().enumerate() {
            let arrow = if self.sort != n || self.page == Page::Details {
                ""
            } else if self.descending {
                " ↓"
            } else {
                " ↑"
            };
            header = header.child(
                div()
                    .id(("task-heading", n))
                    .w(relative(*w / 100.))
                    .flex_none()
                    .px(theme::s_6())
                    .flex()
                    .items_center()
                    .border_r_1()
                    .border_color(theme::line())
                    .overflow_hidden()
                    .when(self.page != Page::Details, |d| {
                        d.cursor_pointer()
                            .hover(|d| d.bg(theme::wash_strong()))
                            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                                this.descending = if this.sort == n {
                                    !this.descending
                                } else {
                                    matches!(this.page, Page::Processes | Page::Related)
                                        && (2..=6).contains(&n)
                                };
                                this.sort = n;
                                this.filter(cx);
                                cx.notify();
                            }))
                    })
                    .child(format!("{label}{arrow}")),
            );
        }
        let list = uniform_list(
            "task-table",
            self.visible.len(),
            cx.processor(|this, range: Range<usize>, window, cx| this.rows(range, window, cx)),
        )
        .track_scroll(&self.scroll)
        .size_full();
        div()
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .child(header)
            .child(self.scroll_body(list))
            .into_any_element()
    }
    fn context(&self, window: &Window, cx: &mut Context<Self>) -> Option<AnyElement> {
        let pos = self.menu?;
        let options = self.actions();
        let width = theme::scaled_px(208.);
        let height = theme::scaled_px(27. * options.len() as f32 + 12.);
        let area = window.viewport_size();
        Some(
            div()
                .id("task-menu")
                .absolute()
                .occlude()
                .top(pos.y.min(area.height - height).max(px(0.)))
                .left(pos.x.min(area.width - width).max(px(0.)))
                .w(width)
                .bg(theme::surface())
                .border_1()
                .border_color(theme::line_strong())
                .shadow_md()
                .p(theme::s_4())
                .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    this.menu = None;
                    cx.notify();
                }))
                .children(options.into_iter().map(|op| self.button(op, true, cx)))
                .into_any_element(),
        )
    }
    fn confirm_end(&mut self, tree: bool) {
        let op = Op::End(tree);
        let Some(id) = self.current().and_then(|r| r.process) else {
            return;
        };
        let Some(plan) = tm::EndPlan::prepare(&self.snapshot.processes, id, tree) else {
            self.notice = tr(
                "进程已退出、受保护或无法验证身份",
                "Process exited, protected or unverified",
            )
            .into();
            return;
        };
        let Some(p) = self
            .snapshot
            .processes
            .iter()
            .find(|p| tm::Id::from(*p) == id)
        else {
            return;
        };
        self.confirm = Some((
            format!(
                "{} · {} (PID {})\n{}: {}\n{}",
                op.title(self),
                p.name,
                p.pid,
                tr("涉及进程数", "Processes affected"),
                plan.count(),
                tr("未保存的更改将丢失。", "Unsaved work will be lost.")
            ),
            Change::End(plan),
        ));
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let mut bar = div()
            .flex()
            .flex_none()
            .items_center()
            .h(theme::scaled_px(39.))
            .px(theme::s_6())
            .gap(theme::s_2())
            .border_b_1()
            .border_color(theme::line())
            .bg(theme::frame_solid());
        for page in Page::MAIN {
            bar = bar.child(self.button(Op::Tab(page), false, cx));
        }
        bar = bar.child(div().flex_1());
        if self.page == Page::Processes {
            bar = bar.child(self.button(Op::ToggleTree, false, cx));
        }
        if self.page == Page::Performance {
            bar = bar.child(self.button(Op::History, false, cx));
        }
        if self.page.live() {
            bar = bar.child(self.button(Op::Pause, false, cx));
        }
        bar = bar.child(self.button(Op::Refresh, false, cx));
        bar
    }

    fn tools(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let focused = self.search.read(cx).focus_handle(cx).is_focused(window);
        let search =
            crate::components::search_frame(focused, !self.search.read(cx).text().is_empty())
                .w(theme::scaled_px(242.))
                .flex_none()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .child(self.search.clone()),
                );
        let mut tools = div()
            .flex()
            .flex_none()
            .h(theme::scaled_px(40.))
            .items_center()
            .px(theme::s_8())
            .gap(theme::s_6())
            .child(search);
        if matches!(self.page, Page::Holders | Page::Related) {
            let target = self
                .target
                .as_deref()
                .map_or_else(String::new, |p| p.display().to_string());
            tools = tools.child(
                div()
                    .id("task-target")
                    .flex_1()
                    .truncate()
                    .tooltip(super::super::tooltip(target.clone()))
                    .child(format!("{} · {target}", self.page.label())),
            );
        } else if matches!(self.page, Page::Details | Page::Files | Page::Handles) {
            if let Some(id) = self.process {
                tools = tools.child(format!("PID {}", id.0));
            }
            for p in [Page::Details, Page::Files, Page::Handles] {
                tools = tools.child(self.button(Op::Tab(p), false, cx));
            }
        } else {
            let m = tm::Metrics::from(&self.snapshot);
            tools = tools.child(div().flex_1()).child(format!(
                "CPU  {:.1}%     {}  {:.1}%",
                m.cpu,
                tr("内存", "RAM"),
                m.memory
            ));
            if let Some(gpu) = m.gpu {
                tools = tools.child(format!("    GPU  {gpu:.1}%"));
            }
        }
        tools
    }

    fn footer(&self) -> gpui::Div {
        let label = if !self.notice.is_empty() {
            self.notice.as_str()
        } else if !self.table.warning.is_empty() {
            self.table.warning.as_str()
        } else if self.paused && self.page.live() {
            tr("已暂停", "Paused")
        } else if self.loading && !self.page.live() {
            tr("正在读取…", "Loading…")
        } else if self.page == Page::Performance {
            tr("最近 60 次采样", "Last 60 samples")
        } else {
            tr(
                "右键查看操作 · Ctrl+F 搜索 · F5 刷新",
                "Right-click for actions · Ctrl+F to find · F5 to refresh",
            )
        };
        let count = if self.page == Page::Performance {
            self.snapshot.processes.len()
        } else {
            self.visible.len()
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_12())
            .h(theme::scaled_px(27.))
            .px(theme::s_8())
            .border_t_1()
            .border_color(theme::line())
            .bg(theme::frame_solid())
            .text_color(theme::text_muted())
            .child(format!(
                "{}  {count}",
                if self.page == Page::Performance {
                    Page::Processes.label()
                } else {
                    self.page.label()
                }
            ))
            .child(div().flex_1().truncate().child(label.to_owned()))
            .child("Argus Core 0.9.2")
    }
}
impl Render for Manager {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (window_id, view) = (window.window_handle().window_id(), cx.entity_id());
        self.media
            .update(cx, |store, cx| store.drawing(window_id, view, cx));
        let mut main = div()
            .id("task-manager")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .ui_font()
            .text_size(theme::fs_12())
            .text_color(theme::text())
            .bg(theme::surface())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.toolbar(cx));
        if self.page == Page::Performance {
            main = main.child(self.performance(cx));
        } else {
            main = main.child(self.tools(window, cx)).child(self.list(cx));
            if self.selected.is_some() {
                let mut actions = div()
                    .flex()
                    .items_center()
                    .flex_wrap()
                    .flex_none()
                    .p(theme::s_4())
                    .border_t_1()
                    .border_color(theme::line());
                for op in self.actions() {
                    actions = actions.child(self.button(op, false, cx));
                }
                main = main.child(actions);
            }
        }
        main = main.child(self.footer());
        if let Some(menu) = self.context(window, cx) {
            main = main.child(menu);
        }
        if let Some((message, _)) = &self.confirm {
            main = main.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(gpui::rgba(0x00000055))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .w(theme::scaled_px(412.))
                            .p(theme::s_16())
                            .flex()
                            .flex_col()
                            .gap(theme::s_16())
                            .bg(theme::surface())
                            .border_1()
                            .border_color(theme::line_strong())
                            .shadow_lg()
                            .child(message.clone())
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(theme::s_8())
                                    .child(self.button(Op::Cancel, false, cx))
                                    .child(self.button(Op::Confirm, false, cx)),
                            ),
                    ),
            );
        }
        main
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_icons_are_shared_by_path_and_physical_size_not_name() {
        let path = Path::new(r"C:\One\程序.EXE");
        let key = process_icon_key(path, 16).unwrap();
        assert_eq!(key.kind, crate::media::MediaKind::SystemIcon);
        assert_eq!(key.path, path);
        assert_eq!(Some(key.clone()), process_icon_key(path, 16));
        assert_ne!(Some(key.clone()), process_icon_key(path, 24));
        assert_ne!(
            Some(key),
            process_icon_key(Path::new(r"C:\Two\程序.EXE"), 16)
        );
        for path in ["", "tool.exe", r"C:tool.exe", r"C:\tool.exe.url"] {
            assert!(process_icon_key(Path::new(path), 16).is_none());
        }
    }
}
