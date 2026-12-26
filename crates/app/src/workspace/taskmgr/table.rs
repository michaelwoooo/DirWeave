use super::{Change, Context, Id, Manager, Page, Request, tm, tr};
use arke_core::format::format_size;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Key {
    Process(Id),
    Named(String),
    Number(u64),
}

pub(super) struct Cell {
    pub text: String,
    number: Option<f64>,
}
impl From<String> for Cell {
    fn from(text: String) -> Self {
        Self { text, number: None }
    }
}
impl From<&str> for Cell {
    fn from(s: &str) -> Self {
        s.to_string().into()
    }
}
impl Cell {
    fn value(n: f64, text: String) -> Self {
        Self {
            text,
            number: Some(n),
        }
    }
    fn count(n: u32) -> Self {
        Self::value(f64::from(n), n.to_string())
    }
    fn percent(n: f32) -> Self {
        Self::value(f64::from(n), format!("{n:.1}%"))
    }
}

pub(super) struct Row {
    pub key: Key,
    pub cells: Vec<Cell>,
    pub path: Option<String>,
    pub process: Option<Id>,
    pub command: Option<String>,
    pub change: Option<Change>,
    pub restart: bool,
}
impl Row {
    fn new(key: Key, cells: Vec<Cell>) -> Self {
        Self {
            key,
            cells,
            path: None,
            process: None,
            command: None,
            change: None,
            restart: false,
        }
    }
    fn matches(&self, query: &str) -> bool {
        query.is_empty()
            || self
                .cells
                .iter()
                .any(|c| c.text.to_lowercase().contains(query))
            || self
                .path
                .as_ref()
                .is_some_and(|p| p.to_lowercase().contains(query))
    }
    pub(super) fn text(&self) -> String {
        self.cells
            .iter()
            .map(|c| c.text.as_str())
            .collect::<Vec<_>>()
            .join("\t")
    }
}

#[derive(Default)]
pub(super) struct Table {
    pub columns: Vec<(&'static str, f32)>,
    pub rows: Vec<Row>,
    pub warning: String,
}

impl Manager {
    pub(super) fn filter(&mut self, cx: &Context<Self>) {
        let needle = self.search.read(cx).committed_text().trim().to_lowercase();
        let rows = &self.table.rows;
        let mut order: Vec<_> = (0..rows.len())
            .filter(|&i| rows[i].matches(&needle))
            .collect();
        if self.sort < self.table.columns.len() && self.page != Page::Details {
            order.sort_by(|&i, &j| {
                let a = &rows[i].cells[self.sort];
                let b = &rows[j].cells[self.sort];
                let cmp = match (a.number, b.number) {
                    (Some(a), Some(b)) => a.total_cmp(&b),
                    (None, Some(_)) => std::cmp::Ordering::Less,
                    (Some(_), None) => std::cmp::Ordering::Greater,
                    _ => a
                        .text
                        .as_bytes()
                        .iter()
                        .map(u8::to_ascii_lowercase)
                        .cmp(b.text.as_bytes().iter().map(u8::to_ascii_lowercase)),
                };
                if self.descending { cmp.reverse() } else { cmp }
            });
        }
        self.visible = if self.tree && self.page == Page::Processes {
            tm::hierarchy(&self.snapshot.processes, &order)
        } else {
            order.into_iter().map(|i| (i, 0)).collect()
        };
        if let Some(key) = &self.selected
            && !self.visible.iter().any(|&(i, _)| &rows[i].key == key)
        {
            self.selected = None;
            self.menu = None;
        }
    }
}

fn name() -> &'static str {
    tr("名称", "Name")
}
fn path() -> &'static str {
    tr("路径", "Path")
}
fn status() -> &'static str {
    tr("状态", "Status")
}
fn image(p: &tm::ProcessRow) -> Option<String> {
    p.path.as_deref().map(str::to_owned)
}
fn process(snapshot: &tm::Snapshot, id: Id) -> Option<&tm::ProcessRow> {
    snapshot.processes.iter().find(|p| Id::from(*p) == id)
}

impl Table {
    fn new(columns: Vec<(&'static str, f32)>) -> Self {
        Self {
            columns,
            ..Self::default()
        }
    }
    fn processes(processes: &[tm::ProcessRow], page: Page, target: Option<&Path>) -> Self {
        // Windows 10 does not expose per-process disk counters without a broker.
        // General I/O includes network and device traffic, so never label it disk.
        let disk_available = processes
            .iter()
            .any(|p| p.disk_read.zip(p.disk_write).is_some());
        let mut table = Self::new(vec![
            (name(), 22.),
            ("PID", 7.),
            ("CPU", 8.),
            (tr("内存", "Memory"), 11.),
            (
                if disk_available {
                    tr("磁盘", "Disk")
                } else {
                    "I/O"
                },
                12.,
            ),
            ("GPU", 7.),
            (tr("句柄", "Handles"), 7.),
            (path(), 26.),
        ]);
        for p in processes {
            if page == Page::Related
                && !target
                    .zip(p.path.as_deref())
                    .is_some_and(|(target, p)| arke_core::path::same(target, Path::new(p)))
            {
                continue;
            }
            let id = Id::from(p);
            let disk = if disk_available {
                p.disk_read
                    .zip(p.disk_write)
                    .map(|(r, w)| r.saturating_add(w))
            } else {
                Some(p.io_read.saturating_add(p.io_write))
            };
            let mut row = Row::new(
                Key::Process(id),
                vec![
                    p.name.as_ref().into(),
                    Cell::count(p.pid),
                    Cell::percent(p.cpu),
                    Cell::value(p.private_ws as f64, format_size(p.private_ws)),
                    disk.map_or_else(
                        || "—".into(),
                        |v| Cell::value(v as f64, format!("{}/s", format_size(v))),
                    ),
                    Cell::percent(p.gpu),
                    Cell::count(p.handles),
                    p.path.as_deref().unwrap_or("—").into(),
                ],
            );
            if p.counters_pending || p.stale {
                for cell in &mut row.cells[2..7] {
                    *cell = "—".into();
                }
            }
            row.path = image(p);
            row.process = Some(id);
            table.rows.push(row);
        }
        table
    }
    fn details(p: &tm::ProcessRow) -> Self {
        let id = Id::from(p);
        let details = id.details(p.path.as_deref());
        let mut t = Self::new(vec![
            (tr("属性", "Property"), 22.),
            (tr("值", "Value"), 78.),
        ]);
        let mut item = |label: &str, value: &str| {
            let mut row = Row::new(Key::Named(label.into()), vec![label.into(), value.into()]);
            row.path = image(p);
            row.process = Some(id);
            row.command.clone_from(&details.command_line);
            t.rows.push(row);
        };
        item(name(), &p.name);
        item("PID", &p.pid.to_string());
        item(tr("父进程 PID", "Parent PID"), &p.ppid.to_string());
        item(path(), p.path.as_deref().unwrap_or("—"));
        item(
            tr("命令行", "Command line"),
            details.command_line.as_deref().unwrap_or("—"),
        );
        item(tr("用户", "User"), details.user.as_deref().unwrap_or("—"));
        item(
            tr("架构", "Architecture"),
            details.architecture.map_or("—", |a| a.as_str()),
        );
        item(
            tr("优先级", "Priority"),
            details.priority_class.map_or("—", |a| a.as_str()),
        );
        item(tr("线程", "Threads"), &p.threads.to_string());
        item(tr("句柄", "Handles"), &p.handles.to_string());
        item(tr("公司", "Company"), p.company.as_deref().unwrap_or("—"));
        item(tr("版本", "Version"), p.version.as_deref().unwrap_or("—"));
        if let Some(path) = &p.path {
            let sig = tm::signature(path);
            item(tr("文件数字签名", "File signature"), sig.state.as_str());
            item(tr("签名者", "Signer"), sig.signer.as_deref().unwrap_or("—"));
        }
        if !details.accessible {
            t.warning = tr(
                "部分进程信息不可访问",
                "Some process details are inaccessible",
            )
            .into();
        }
        t
    }
    fn inspect(id: Id, kind: tm::Kind) -> Result<Self, tm::ActionError> {
        let report = tm::inspect(id, kind)?;
        let mut t = Self::new(vec![
            (tr("句柄", "Handle"), 15.),
            (tr("类型", "Type"), 14.),
            (tr("访问掩码", "Access"), 15.),
            (tr("名称 / 路径", "Name / path"), 56.),
        ]);
        for e in report.entries {
            let (v, ty, access, label, file) = match e {
                tm::Entry::Handle {
                    value,
                    object_type,
                    name,
                    access,
                } => (value, object_type, Some(access), name, None),
                tm::Entry::File {
                    value,
                    path,
                    access,
                } => (value, Some("File".into()), access, path.clone(), path),
                _ => continue,
            };
            let mut r = Row::new(
                Key::Number(v),
                vec![
                    Cell::value(v as f64, format!("0x{v:X}")),
                    ty.as_deref().unwrap_or("—").into(),
                    access
                        .map_or_else(|| "—".into(), |a| format!("0x{a:08X}"))
                        .into(),
                    label.as_deref().unwrap_or("—").into(),
                ],
            );
            r.path = file.filter(|p| Path::new(p).is_absolute());
            t.rows.push(r);
        }
        if report.incomplete {
            t.warning = tr(
                "部分句柄不可读或查询超时",
                "Some handles unavailable or scan timed out",
            )
            .into();
        }
        Ok(t)
    }
}

fn service_image(command: &str) -> Option<String> {
    let command = command.trim();
    let image = if let Some(quoted) = command.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        let end = command.to_ascii_lowercase().find(".exe")? + 4;
        let tail = command.get(end..)?;
        if !tail.is_empty() && !tail.starts_with(char::is_whitespace) {
            return None;
        }
        &command[..end]
    };
    Path::new(image).is_absolute().then(|| image.to_owned())
}

impl Table {
    fn services(items: Vec<tm::ServiceInfo>) -> Self {
        let mut t = Table::new(vec![
            (name(), 20.),
            (tr("显示名称", "Display name"), 25.),
            (status(), 12.),
            ("PID", 8.),
            (tr("启动方式", "Start mode"), 12.),
            (tr("命令行", "Command line"), 23.),
        ]);
        for v in items {
            let mut row = Row::new(
                Key::Named(v.name.clone()),
                vec![
                    v.name.clone().into(),
                    v.display_name.into(),
                    match v.state {
                        "running" => tr("运行中", "Running"),
                        "stopped" => tr("已停止", "Stopped"),
                        _ => v.state,
                    }
                    .into(),
                    Cell::count(v.pid),
                    match v.start_type {
                        Some("auto") => tr("自动", "Automatic"),
                        Some("manual") => tr("手动", "Manual"),
                        Some("disabled") => tr("禁用", "Disabled"),
                        Some("delayed") => tr("延迟启动", "Delayed"),
                        other => other.unwrap_or("—"),
                    }
                    .into(),
                    v.path.as_deref().unwrap_or("—").into(),
                ],
            );
            row.command = v.path.as_deref().map(str::to_owned);
            row.path = row.command.as_deref().and_then(service_image);
            row.restart = v.can_stop && v.state == "running";
            if row.restart || v.state == "stopped" {
                row.change = Some(Change::Service(
                    v.name,
                    if row.restart {
                        tm::ServiceAction::Stop
                    } else {
                        tm::ServiceAction::Start
                    },
                ));
            }
            t.rows.push(row);
        }
        t
    }

    fn startup(items: Vec<tm::StartupItem>) -> Self {
        let mut t = Table::new(vec![
            (name(), 22.),
            (status(), 11.),
            (tr("位置", "Location"), 15.),
            (tr("发布者", "Publisher"), 17.),
            (tr("命令行", "Command line"), 35.),
        ]);
        for v in items {
            let mut row = Row::new(
                Key::Named(v.id.clone()),
                vec![
                    v.name.into(),
                    if v.enabled {
                        tr("已启用", "Enabled")
                    } else {
                        tr("已禁用", "Disabled")
                    }
                    .into(),
                    v.location.into(),
                    v.publisher.as_deref().unwrap_or("—").into(),
                    v.command.clone().into(),
                ],
            );
            row.path = v.path;
            row.command = Some(v.command);
            if v.blocked.is_none() {
                row.change = Some(Change::Startup(v.id, !v.enabled));
            }
            t.rows.push(row);
        }
        t
    }

    fn network(s: &tm::Snapshot, items: Vec<tm::Connection>) -> Self {
        let mut t = Table::new(vec![
            (name(), 19.),
            ("PID", 8.),
            (tr("协议", "Protocol"), 9.),
            (tr("本地地址", "Local"), 24.),
            (tr("远程地址", "Remote"), 25.),
            (status(), 15.),
        ]);
        let by_pid: std::collections::HashMap<_, _> =
            s.processes.iter().map(|p| (p.pid, p)).collect();
        for v in items {
            let address = |addr: &str, port: u16| {
                if v.ipv6 {
                    format!("[{addr}]:{port}")
                } else {
                    format!("{addr}:{port}")
                }
            };
            let local = address(&v.local_address, v.local_port);
            let remote = v
                .remote_address
                .as_deref()
                .zip(v.remote_port)
                .map_or_else(|| "—".into(), |(a, p)| address(a, p));
            let p = by_pid.get(&v.pid).copied();
            let key = format!("{}:{}:{local}:{remote}", v.pid, v.protocol);
            let mut row = Row::new(
                Key::Named(key),
                vec![
                    p.map_or("—", |p| p.name.as_ref()).into(),
                    Cell::count(v.pid),
                    v.protocol.into(),
                    local.into(),
                    remote.into(),
                    v.state.unwrap_or("—").into(),
                ],
            );
            row.path = p.and_then(image);
            row.process = p.map(Id::from);
            t.rows.push(row);
        }
        t
    }
}

impl Request {
    pub(super) fn collect(
        &self,
        m: &tm::Monitor,
        s: &tm::Snapshot,
    ) -> Result<Table, tm::ActionError> {
        let result = match self.page {
            Page::Processes | Page::Related => {
                Table::processes(&s.processes, self.page, self.target.as_deref())
            }
            Page::Performance => Table::default(),
            Page::Holders => {
                let target = self
                    .target
                    .as_deref()
                    .and_then(Path::to_str)
                    .ok_or(tm::ActionError::NotFound)?;
                let report = tm::lockers(target.to_owned())?;
                let mut t = Table::new(vec![
                    (name(), 22.),
                    ("PID", 10.),
                    (tr("类型", "Type"), 12.),
                    (tr("句柄", "Handles"), 10.),
                    (tr("占用路径", "Open path"), 46.),
                ]);
                if report.truncated
                    || report.unchecked > 0
                    || report.restart_error.is_some()
                    || report.handles.as_ref().is_none_or(|h| h.incomplete())
                {
                    t.warning = tr(
                        "扫描不完整，部分程序受保护或查询超时",
                        "Partial scan: protected processes or timeout",
                    )
                    .into();
                }
                for l in report.lockers {
                    let id = Id(l.pid, l.create_time);
                    let mut row = Row::new(
                        Key::Process(id),
                        vec![
                            l.app_name.into(),
                            Cell::count(l.pid),
                            l.kind.as_ref().into(),
                            Cell::value(l.handle_count as f64, l.handle_count.to_string()),
                            l.handle_path.as_deref().unwrap_or(target).into(),
                        ],
                    );
                    row.process = Some(id);
                    row.path = process(s, id).and_then(image);
                    t.rows.push(row);
                }
                t
            }
            Page::Details | Page::Handles | Page::Files => {
                let id = self.process.ok_or(tm::ActionError::NotFound)?;
                let p = process(s, id).ok_or(tm::ActionError::NotFound)?;
                if self.page == Page::Details {
                    Table::details(p)
                } else {
                    Table::inspect(
                        id,
                        if self.page == Page::Files {
                            tm::Kind::Files
                        } else {
                            tm::Kind::Handles
                        },
                    )?
                }
            }
            Page::Services => Table::services(m.services()?),
            Page::Startup => Table::startup(m.startup()),
            Page::Network => Table::network(s, m.connections()),
        };
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn service_location_excludes_arguments_and_unresolved_commands() {
        assert_eq!(
            service_image(r#""C:\Program Files\Example\svc.exe" /start"#).as_deref(),
            Some(r"C:\Program Files\Example\svc.exe")
        );
        assert_eq!(
            service_image(r"C:\Windows\host.EXE -k local").as_deref(),
            Some(r"C:\Windows\host.EXE")
        );
        assert!(service_image("relative.exe /x").is_none());
        assert!(service_image(r"C:\folder.exe.txt").is_none());
    }

    #[test]
    fn related_matches_full_path_and_identity_and_labels_io_fallback() {
        let mut rows = [
            tm::ProcessRow {
                name: "tool.exe".into(),
                path: Some(r"C:\one\tool.exe".into()),
                pid: 51,
                create_time: tm::ProcessBirthMs(42),
                io_read: 512,
                io_write: 1024,
                ..Default::default()
            },
            tm::ProcessRow {
                name: "tool.exe".into(),
                path: Some(r"C:\two\tool.exe".into()),
                pid: 52,
                ..Default::default()
            },
        ];
        let t = Table::processes(&rows, Page::Related, Some(Path::new(r"C:\ONE\TOOL.exe")));
        assert_eq!(t.rows.len(), 1);
        assert_eq!(t.rows[0].key, Key::Process(Id::from(&rows[0])));
        assert_eq!(t.columns[4].0, "I/O");
        assert_eq!(t.rows[0].cells[4].number, Some(1536.));
        rows[0].disk_read = Some(3);
        rows[0].disk_write = Some(6);
        let t = Table::processes(&rows, Page::Processes, None);
        assert_eq!(t.rows[0].cells[4].number, Some(9.));
        assert!(t.rows[1].cells[4].number.is_none());
    }
}
