//! A modeless task manager owned by one file manager window. Only the owner
//! receives navigation events; a different foreground workspace is not a target.
use std::collections::VecDeque;
use std::path::PathBuf;
use std::time::Duration;

use super::Workspace;
use crate::text_input::{InputEvent, TextInput};
use crate::theme;
use arke_taskmgr as tm;
use gpui::{
    Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Subscription, Task,
    TitlebarOptions, UniformListScrollHandle, Window, WindowBounds, WindowOptions, prelude::*, px,
    size,
};
use tm::{Change, Id, Metrics};

mod performance;
mod table;
mod view;
use table::{Key, Row, Table};

fn tr(zh: &'static str, en: &'static str) -> &'static str {
    if rust_i18n::locale().starts_with("zh") {
        zh
    } else {
        en
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Page {
    Processes,
    Performance,
    Startup,
    Services,
    Network,
    Holders,
    Related,
    Details,
    Files,
    Handles,
}
impl Page {
    const MAIN: [Self; 5] = [
        Self::Processes,
        Self::Performance,
        Self::Startup,
        Self::Services,
        Self::Network,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Processes => tr("进程", "Processes"),
            Self::Performance => tr("性能", "Performance"),
            Self::Startup => tr("启动项", "Startup"),
            Self::Services => tr("服务", "Services"),
            Self::Network => tr("网络连接", "Network"),
            Self::Holders => tr("占用进程", "File usage"),
            Self::Related => tr("关联进程", "Related"),
            Self::Details => tr("详细信息", "Details"),
            Self::Files => tr("打开的文件", "Open files"),
            Self::Handles => tr("句柄", "Handles"),
        }
    }
    fn shows_process_names(self) -> bool {
        matches!(
            self,
            Self::Processes | Self::Related | Self::Holders | Self::Network
        )
    }
    fn live(self) -> bool {
        matches!(
            self,
            Self::Processes | Self::Performance | Self::Network | Self::Related | Self::Services
        )
    }
}

struct Reveal(PathBuf, bool);
impl EventEmitter<Reveal> for Manager {}

impl Workspace {
    pub(crate) fn open_task_manager(
        &mut self,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tasks(
            if target.is_some() {
                Page::Holders
            } else {
                Page::Processes
            },
            target,
            window,
            cx,
        );
    }
    pub(crate) fn open_related_processes(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.show_tasks(Page::Related, Some(path), window, cx);
    }
    fn show_tasks(
        &mut self,
        page: Page,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let owner = cx.entity();
        let owner_id = owner.entity_id();
        for h in cx
            .windows()
            .into_iter()
            .filter_map(|h| h.downcast::<Manager>())
        {
            if h.update(cx, |manager, child, cx| {
                if manager.owner != owner_id {
                    return false;
                }
                child.activate_window();
                if manager.confirm.is_none() && !manager.changing {
                    manager.target.clone_from(&target);
                    manager.change_page(page, cx);
                }
                true
            })
            .unwrap_or(false)
            {
                return;
            }
        }
        let display = window.display(cx);
        let screen = display.as_ref().map(|d| d.bounds().size);
        let display_id = display.map(|d| d.id());
        let mut dimensions = size(theme::scaled_px(1060.), theme::scaled_px(682.));
        if let Some(s) = screen {
            dimensions.width = dimensions.width.min(s.width);
            dimensions.height = dimensions.height.min((s.height - px(76.)).max(px(300.)));
        }
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                display_id, dimensions, cx,
            ))),
            window_min_size: Some(size(
                theme::scaled_px(780.).min(dimensions.width),
                theme::scaled_px(416.).min(dimensions.height),
            )),
            display_id,
            app_id: crate::app_windows::window_app_id(),
            titlebar: Some(TitlebarOptions {
                title: Some(format!("{} - DirWeave", tr("任务管理器", "Task Manager")).into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let media = self.active_view().read(cx).media.clone();
        let opened = cx.open_window(options, move |child, cx| {
            cx.new(|cx| Manager::new(&owner, media, page, target, child, cx))
        });
        let handle = match opened {
            Ok(h) => h,
            Err(err) => {
                log::error!("Task manager: {err:#}");
                self.active_view().update(cx, |v, cx| {
                    v.notice.text =
                        Some(tr("无法打开任务管理器", "Cannot open Task Manager").into());
                    cx.notify();
                });
                return;
            }
        };
        if let Ok(panel) = handle.update(cx, |_, _, cx| cx.entity()) {
            let sub = cx.subscribe_in(&panel, window, |ws, _, event: &Reveal, window, cx| {
                let (Some(folder), Some(name)) = (event.0.parent(), event.0.file_name()) else {
                    return;
                };
                let select = vec![name.to_string_lossy().into_owned().into()];
                if event.1 {
                    let pane = ws.tabs[ws.active].active_pane;
                    ws.open_in_split(ws.active, pane, folder.to_owned(), window, cx);
                    ws.active_view()
                        .update(cx, |e, cx| e.select_in_folder(folder, select, cx));
                } else {
                    ws.api_open(folder.to_owned(), false, select, window, cx);
                }
                window.activate_window();
            });
            panel.update(cx, |p, _| p.subscriptions.push(sub));
        }
    }
}

struct Request {
    generation: u64,
    page: Page,
    target: Option<PathBuf>,
    process: Option<Id>,
}
struct Frame {
    generation: u64,
    snapshot: tm::Snapshot,
    table: Result<Table, tm::ActionError>,
}

struct Manager {
    owner: gpui::EntityId,
    focus: FocusHandle,
    search: Entity<TextInput>,
    subscriptions: Vec<Subscription>,
    _worker: Task<()>,
    _timer: Task<()>,
    requests: flume::Sender<Request>,
    generation: u64,
    loading: bool,
    paused: bool,
    page: Page,
    target: Option<PathBuf>,
    process: Option<Id>,
    snapshot: tm::Snapshot,
    history: VecDeque<(i64, Metrics)>,
    history_table: bool,
    hover_sample: Option<usize>,
    table: Table,
    visible: Vec<(usize, usize)>,
    selected: Option<Key>,
    media: Entity<crate::media::MediaStore>,
    scroll: UniformListScrollHandle,
    scrollbar_drag: crate::scrollbar::ScrollbarDrag,
    sort: usize,
    descending: bool,
    tree: bool,
    menu: Option<gpui::Point<gpui::Pixels>>,
    confirm: Option<(String, Change)>,
    changing: bool,
    notice: String,
}

impl Manager {
    fn new(
        owner: &Entity<Workspace>,
        media: Entity<crate::media::MediaStore>,
        page: Page,
        target: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        let search = cx
            .new(|cx| TextInput::new(tr("搜索名称、PID 或路径…", "Search name, PID or path…"), cx));
        let input = cx.subscribe_in(
            &search,
            window,
            |this: &mut Self, _, event: &InputEvent, window, cx| {
                match event {
                    InputEvent::Changed => {
                        this.filter(cx);
                        this.scroll = UniformListScrollHandle::new();
                    }
                    InputEvent::Cancel => {
                        this.clear_filter(cx);
                        window.focus(&this.focus, cx);
                    }
                    InputEvent::Confirm => {
                        this.move_selection(1);
                        window.focus(&this.focus, cx);
                    }
                }
                cx.notify();
            },
        );
        let released = cx.observe_release_in(owner, window, |_, _, child, _| child.remove_window());
        let (requests, worker) = Self::watch(cx);
        let timer = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this
                    .update(cx, |this, cx| {
                        if this.page.live()
                            && !this.paused
                            && !this.loading
                            && !this.changing
                            && this.confirm.is_none()
                            && this.menu.is_none()
                        {
                            this.refresh(cx);
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let mut this = Self {
            owner: owner.entity_id(),
            focus,
            search,
            subscriptions: vec![
                input,
                released,
                cx.observe(&media, |this, _, cx| {
                    if this.page.shows_process_names() {
                        cx.notify();
                    }
                }),
            ],
            media,
            _worker: worker,
            _timer: timer,
            requests,
            page,
            target,
            process: None,
            generation: 0,
            loading: false,
            paused: false,
            snapshot: tm::Snapshot::default(),
            history: VecDeque::new(),
            history_table: false,
            hover_sample: None,
            table: Table::default(),
            visible: Vec::new(),
            selected: None,
            scroll: UniformListScrollHandle::new(),
            scrollbar_drag: Default::default(),
            sort: 0,
            descending: false,
            tree: false,
            menu: None,
            confirm: None,
            changing: false,
            notice: String::new(),
        };
        this.refresh(cx);
        this
    }

    fn watch(cx: &mut Context<Self>) -> (flume::Sender<Request>, Task<()>) {
        let (requests, rx) = flume::bounded::<Request>(1);
        let (tx, frames) = flume::bounded(1);
        crate::explorer::spawn_thread("task-manager", move || {
            let mut monitor = tm::Monitor::default();
            while let Ok(request) = rx.recv() {
                let snapshot = monitor.sample();
                let table = request.collect(&monitor, &snapshot);
                if tx
                    .send(Frame {
                        generation: request.generation,
                        snapshot,
                        table,
                    })
                    .is_err()
                {
                    break;
                }
            }
        });
        let worker = cx.spawn(async move |this, cx| {
            while let Ok(frame) = frames.recv_async().await {
                if this.update(cx, |this, cx| this.receive(frame, cx)).is_err() {
                    break;
                }
            }
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.notice = tr(
                    "采集器已停止，请重新打开任务管理器",
                    "Collector stopped. Reopen Task Manager.",
                )
                .into();
                cx.notify();
            });
        });
        (requests, worker)
    }

    fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            return;
        }
        self.loading = self
            .requests
            .try_send(Request {
                generation: self.generation,
                page: self.page,
                target: self.target.clone(),
                process: self.process,
            })
            .is_ok();
        if !self.loading {
            self.notice = tr("采集器不可用", "Collector unavailable").into();
        }
        cx.notify();
    }
    fn receive(&mut self, frame: Frame, cx: &mut Context<Self>) {
        self.loading = false;
        if frame.generation != self.generation {
            self.refresh(cx);
            return;
        }
        if self.menu.is_some() || self.confirm.is_some() || self.changing {
            return;
        }
        self.snapshot = frame.snapshot;
        if self.history.len() >= 60 {
            self.history.pop_front();
        }
        self.history
            .push_back((self.snapshot.timestamp, Metrics::from(&self.snapshot)));
        match frame.table {
            Ok(t) => self.table = t,
            Err(e) => {
                self.table = Table {
                    warning: problem(&e),
                    ..Default::default()
                }
            }
        }
        self.filter(cx);
        cx.notify();
    }
    fn change_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.generation = self.generation.wrapping_add(1);
        self.page = page;
        self.table = Table::default();
        self.selected = None;
        self.menu = None;
        self.notice.clear();
        self.sort = 0;
        self.descending = false;
        self.hover_sample = None;
        self.scroll = UniformListScrollHandle::new();
        self.clear_filter(cx);
        self.refresh(cx);
        cx.notify();
    }
    fn clear_filter(&mut self, cx: &mut Context<Self>) {
        self.search.update(cx, |input, cx| input.set_text("", cx));
        self.filter(cx);
    }
    fn move_selection(&mut self, delta: isize) {
        if self.visible.is_empty() {
            return;
        }
        let at = self
            .visible
            .iter()
            .position(|&(i, _)| self.selected.as_ref() == Some(&self.table.rows[i].key));
        let next = at.map_or(0, |at| {
            at.saturating_add_signed(delta).min(self.visible.len() - 1)
        });
        self.selected = Some(self.table.rows[self.visible[next].0].key.clone());
        self.scroll
            .scroll_to_item(next, gpui::ScrollStrategy::Center);
    }
    fn current(&self) -> Option<&Row> {
        let key = self.selected.as_ref()?;
        self.table.rows.iter().find(|r| &r.key == key)
    }
    fn apply(&mut self, cx: &mut Context<Self>) {
        let Some((_, change)) = self.confirm.take() else {
            return;
        };
        self.changing = true;
        self.notice = tr("正在执行…", "Working…").into();
        let (tx, rx) = flume::bounded(1);
        crate::explorer::spawn_thread("task-change", move || {
            let _ = tx.send(change.execute());
        });
        cx.spawn(async move |this, cx| {
            let outcome = rx.recv_async().await;
            let _ = this.update(cx, |this, cx| {
                this.changing = false;
                this.notice = match outcome {
                    Ok(result) if result.failed == 0 => {
                        format!("{}: {}", tr("操作成功", "Completed"), result.changed)
                    }
                    Ok(result) => format!(
                        "{}: {} / {}: {} · {}",
                        tr("成功", "Completed"),
                        result.changed,
                        tr("失败", "Failed"),
                        result.failed,
                        result.error.as_ref().map_or_else(String::new, problem)
                    ),
                    Err(_) => tr("操作未完成", "Operation did not complete").into(),
                };
                this.generation = this.generation.wrapping_add(1);
                this.refresh(cx);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }
}

fn problem(e: &tm::ActionError) -> String {
    use tm::ActionError as E;
    match e {
        E::AccessDenied => tr(
            "当前权限不足，或目标受保护",
            "Access denied or target protected",
        ),
        E::NotFound => tr("目标已退出或已更改", "Target exited or changed"),
        E::Refused | E::Critical | E::CriticalityUnknown | E::DesktopShell => {
            tr("为保护系统，已阻止此操作", "Blocked to protect the system")
        }
        E::StartupManaged | E::StartupUnavailable | E::StartupChanged => tr(
            "启动项由应用管理或已更改",
            "Startup item managed by an app or changed",
        ),
        E::ServiceStopTimeout => tr("服务停止超时", "Service stop timed out"),
        E::HandleScan(_) => tr("仅支持本地文件与文件夹", "Local files and folders only"),
        _ => return format!("{}: {}", tr("操作失败", "Failed"), e.diagnostic()),
    }
    .into()
}
