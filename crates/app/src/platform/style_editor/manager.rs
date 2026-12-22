//! Native plugin manager. Selection in the list is independent of the default tool.
use super::*;
use crate::plugins::{AUTO, BEYOND, Catalog, Problem, TEXT, WINMERGE};
use crate::settings::Settings;
use crate::shell::{Shell, WindowRef};
use std::sync::Arc;
use windows::Win32::UI::Controls::{self as ctl, LVCOLUMNW, LVITEMW};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, IsWindowEnabled};
use windows::core::PWSTR;

const CLASS_NAME: PCWSTR = w!("DirWeavePluginManager");
const EVERYTHING: &str = "dirweave.everything";
const MASTER: usize = 60;
const COMPARE: usize = 61;
const GLOBAL: usize = 62;
const REFRESH: usize = 63;
const ADD: usize = 64;
pub(super) const LIST: usize = 65;
const SUMMARY: usize = 66;
const NAME: usize = 67;
const ACTIVE: usize = 68;
const DEFAULT: usize = 69;
const PATH: usize = 70;
const BROWSE: usize = 71;
const CLEAR: usize = 72;
const WEBSITE: usize = 73;
const REMOVE: usize = 74;
const AUTO_SELECT: usize = 75;
const HINT: usize = 76;
const COLUMNS: [(&str, i32); 5] = [
    ("pm_name", 190),
    ("pm_kind", 75),
    ("pm_source", 104),
    ("pm_state", 142),
    ("pm_enabled", 66),
];

#[derive(Clone, PartialEq, Eq)]
pub(crate) struct State {
    enabled: bool,
    compare: bool,
    prefer: bool,
    global: bool,
    catalog: Arc<Catalog>,
}
impl State {
    pub(crate) fn from_settings(s: &Settings) -> Self {
        Self {
            enabled: s.plugins_enabled,
            compare: s.compare_enabled,
            prefer: s.search_everything,
            global: s.global_search,
            catalog: s.plugins.clone(),
        }
    }
    pub(crate) fn merge(&self, old: &Self, s: &mut Settings) -> bool {
        if self.catalog != old.catalog && old.catalog != s.plugins {
            return false;
        }
        if self.catalog != old.catalog {
            s.plugins = self.catalog.clone();
        }
        if self.compare != old.compare {
            s.compare_enabled = self.compare;
        }
        if self.global != old.global {
            s.global_search = self.global;
        }
        if self.enabled != old.enabled {
            s.plugins_enabled = self.enabled;
        }
        if self.prefer != old.prefer {
            s.search_everything = self.prefer;
        }
        true
    }
    fn active(&self, id: &str) -> bool {
        if id == EVERYTHING {
            self.prefer
        } else {
            !self.catalog.disabled.contains(id)
        }
    }
    fn rows(&self) -> Vec<(String, String)> {
        let mut rows = self.catalog.choices();
        rows.swap(0, 1);
        rows.insert(0, (EVERYTHING.into(), "Everything".into()));
        rows
    }
}

pub(crate) enum Event {
    Save(State, State, Box<dyn FnOnce(bool, State) + Send>),
    Status(bool, flume::Sender<bool>),
    Website(&'static str),
}

#[derive(Default, PartialEq)]
struct Detection {
    paths: BTreeMap<String, String>,
    auto: Option<String>,
    connected: bool,
    running: bool,
}

struct Manager {
    window: HWND,
    dpi: u32,
    fonts: [Font; 3],
    labels: BTreeMap<&'static str, &'static str>,
    controls: BTreeMap<usize, HWND>,
    shell: Arc<dyn Shell>,
    tx: flume::Sender<Event>,
    saved: State,
    draft: State,
    row: usize,
    follow_initial_default: bool,
    detected: Option<Detection>,
    scan: Option<flume::Receiver<Detection>>,
    pick: Option<flume::Receiver<Result<Option<Catalog>, Problem>>>,
    saving: Option<(bool, flume::Receiver<(bool, State)>)>,
}

pub(crate) fn run(
    owner: isize,
    mode: &str,
    state: State,
    shell: Arc<dyn Shell>,
    tx: flume::Sender<Event>,
) {
    const ROUTE: u32 = WM_APP + 6;
    let Some(_guard) = single_instance(CLASS_NAME, "PluginManager", |h| {
        let action = match mode {
            "search" => GLOBAL,
            "choose" => DEFAULT,
            "install" => ADD,
            "refresh" => REFRESH,
            _ => return,
        };
        // SAFETY: only a numeric action is passed to our existing manager thread.
        unsafe {
            let _ = PostMessageW(
                Some(h),
                ROUTE,
                windows::Win32::Foundation::WPARAM(action),
                Default::default(),
            );
        }
    }) else {
        return;
    };
    let labels = labels(rust_i18n::locale().starts_with("zh"));
    let title = format!("{} - DirWeave", labels["pm_title"]);
    // SAFETY: common controls are initialized before creating the list on this thread.
    unsafe {
        let _ = ctl::InitCommonControlsEx(&ctl::INITCOMMONCONTROLSEX {
            dwSize: size_of::<ctl::INITCOMMONCONTROLSEX>() as u32,
            dwICC: ctl::ICC_LISTVIEW_CLASSES,
        });
    }
    let Some(window) = root(HWND(owner as *mut _), &title, CLASS_NAME, [674, 407]) else {
        return;
    };
    let dpi = dpi_of(window);
    let row = if mode == "search" {
        0
    } else {
        state
            .rows()
            .iter()
            .position(|(id, _)| id == &state.catalog.selected)
            .unwrap_or(1)
    };
    let mut m = Manager {
        window,
        dpi,
        fonts: fonts(dpi),
        labels,
        controls: BTreeMap::new(),
        shell,
        tx,
        follow_initial_default: matches!(mode, "manage" | "choose" | "refresh")
            && state.catalog.selected == AUTO,
        saved: state.clone(),
        draft: state,
        row,
        detected: None,
        scan: None,
        pick: None,
        saving: None,
    };
    m.build();
    m.detect(mode == "refresh");
    // SAFETY: the manager owns these HWNDs and pumps only its own thread's messages.
    unsafe {
        let _ = ShowWindow(window, SW_SHOW);
        let _ = SetForegroundWindow(window);
        focus(m.controls[&LIST]);
        let _ = SetTimer(Some(window), 1, 1600, None);
        if mode == "install" {
            m.command(ADD);
        }
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            if msg.hwnd == window {
                match msg.message {
                    ROUTE if m.pick.is_none() && m.saving.is_none() => {
                        match msg.wParam.0 {
                            GLOBAL | DEFAULT => {
                                m.follow_initial_default = false;
                                m.row = if msg.wParam.0 == GLOBAL {
                                    0
                                } else {
                                    m.default_row()
                                };
                                m.draw(true);
                                focus(m.controls[&LIST]);
                            }
                            ADD | REFRESH => m.command(msg.wParam.0),
                            _ => {}
                        }
                        continue;
                    }
                    WM_NULL => {
                        m.receive();
                        continue;
                    }
                    WM_TIMER => {
                        m.receive();
                        if IsWindow(Some(window)).as_bool() {
                            m.detect(false);
                        }
                        continue;
                    }
                    DPI => {
                        m.dpi = dpi_of(window);
                        let old = std::mem::replace(&mut m.fonts, fonts(m.dpi));
                        for h in m.controls.values() {
                            destroy(*h);
                        }
                        m.controls.clear();
                        drop(old);
                        m.build();
                        focus(m.controls[&LIST]);
                        continue;
                    }
                    RESIZE => {
                        m.resize();
                        continue;
                    }
                    EVENT => {
                        let id = msg.wParam.0 & 65535;
                        if msg.wParam.0 >> 16 == 0 && m.pick.is_none() && m.saving.is_none() {
                            m.command(id);
                        }
                        continue;
                    }
                    _ => {}
                }
            }
            if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize && m.pick.is_none()
            {
                destroy(window);
                continue;
            }
            if msg.message == WM_KEYDOWN
                && msg.wParam.0 == VK_RETURN.0 as usize
                && msg.hwnd == m.controls[&LIST]
            {
                m.command(DEFAULT);
                continue;
            }
            if !IsDialogMessageW(window, &raw const msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Manager {
    fn tr(&self, key: &'static str) -> &'static str {
        self.labels[key]
    }
    fn add(&mut self, id: usize, class: PCWSTR, key: &'static str, style: WINDOW_STYLE) {
        let label = if key.is_empty() { "" } else { self.tr(key) };
        let h = child(
            self.window,
            id,
            class,
            label,
            style,
            Default::default(),
            self.fonts[usize::from(id == NAME)].0,
        );
        self.controls.insert(id, h);
    }
    fn build(&mut self) {
        for (id, key) in [
            (MASTER, "cfg_plugins_enabled"),
            (COMPARE, "pm_compare"),
            (GLOBAL, "cfg_global_search"),
            (ACTIVE, "pm_enable_this"),
        ] {
            self.add(
                id,
                w!("BUTTON"),
                key,
                WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            );
        }
        for (id, key) in [
            (REFRESH, "pm_refresh"),
            (ADD, "pm_install"),
            (DEFAULT, "pm_default"),
            (AUTO_SELECT, "pm_auto"),
            (BROWSE, "adapter_browse"),
            (CLEAR, "adapter_clear"),
            (WEBSITE, "pm_web"),
            (REMOVE, "pm_remove"),
            (APPLY, "apply"),
            (OK, "ok"),
            (CANCEL, "cancel"),
        ] {
            self.add(
                id,
                w!("BUTTON"),
                key,
                WS_TABSTOP | WINDOW_STYLE(if id == OK { BS_DEFPUSHBUTTON as u32 } else { 0 }),
            );
        }
        for id in [SUMMARY, NAME, HINT] {
            self.add(id, w!("STATIC"), "", WINDOW_STYLE(0x80));
        }
        self.add(
            PATH,
            w!("EDIT"),
            "",
            WS_TABSTOP | WS_BORDER | WINDOW_STYLE((ES_AUTOHSCROLL | ES_READONLY) as u32),
        );
        self.add(
            LIST,
            ctl::WC_LISTVIEWW,
            "",
            WS_TABSTOP
                | WS_BORDER
                | WINDOW_STYLE(
                    ctl::LVS_REPORT
                        | ctl::LVS_SINGLESEL
                        | ctl::LVS_SHOWSELALWAYS
                        | ctl::LVS_NOSORTHEADER,
                ),
        );
        let list = self.controls[&LIST];
        send(
            list,
            ctl::LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (ctl::LVS_EX_FULLROWSELECT | ctl::LVS_EX_DOUBLEBUFFER | ctl::LVS_EX_LABELTIP) as isize,
        );
        for (index, (key, width)) in COLUMNS.iter().enumerate() {
            let mut label = wide(self.tr(key));
            let col = LVCOLUMNW {
                mask: ctl::LVCF_TEXT | ctl::LVCF_WIDTH,
                cx: scale(self.dpi, *width),
                pszText: PWSTR(label.as_mut_ptr()),
                ..Default::default()
            };
            send(list, ctl::LVM_INSERTCOLUMNW, index, &raw const col as isize);
        }
        self.resize();
        self.draw(true);
    }
    fn resize(&self) {
        let (w, h) = client(self.window);
        let px = |n| scale(self.dpi, n);
        let bottom = h - px(34);
        let details = bottom - px(153);
        let at = |id, x, y, width, height| place(self.controls[&id], [x, y, width, height]);
        let step = (w - px(248)) / 3;
        for (i, id) in [MASTER, COMPARE, GLOBAL].into_iter().enumerate() {
            at(id, px(14) + i as i32 * step, px(12), step, px(22));
        }
        at(REFRESH, w - px(231), px(10), px(106), px(25));
        at(ADD, w - px(119), px(10), px(105), px(25));
        at(LIST, px(14), px(45), w - px(28), details - px(49));
        send(
            self.controls[&LIST],
            ctl::LVM_SETCOLUMNWIDTH,
            0,
            (w - px(424)).max(px(158)) as isize,
        );
        at(NAME, px(15), details + px(6), w - px(155), px(21));
        at(ACTIVE, w - px(137), details + px(4), px(122), px(22));
        at(PATH, px(15), details + px(32), w - px(30), px(22));
        at(SUMMARY, px(15), bottom + px(4), w - px(295), px(21));
        self.layout_actions();
        for (i, id) in [CANCEL, OK, APPLY].into_iter().enumerate() {
            at(id, w - px(96 + 88 * i as i32), bottom, px(82), px(25));
        }
    }
    fn layout_actions(&self) {
        let (w, h) = client(self.window);
        let px = |n| scale(self.dpi, n);
        let top = h - px(187);
        let selected = self.selected();
        let has_path = !self.draft.catalog.bundled(&selected)
            && selected != TEXT
            && selected != EVERYTHING
            && (self.draft.catalog.bindings.contains_key(&selected)
                || self
                    .detected
                    .as_ref()
                    .is_some_and(|d| d.paths.contains_key(&selected)));
        // SAFETY: all controls are owned by this thread and remain live until the window closes.
        unsafe {
            let _ = ShowWindow(
                self.controls[&PATH],
                if has_path { SW_SHOWNA } else { SW_HIDE },
            );
            let mut x = px(14);
            let buttons = [DEFAULT, AUTO_SELECT, BROWSE, CLEAR, WEBSITE, REMOVE];
            let count = buttons
                .iter()
                .filter(|id| IsWindowEnabled(self.controls[id]).as_bool())
                .count() as i32;
            let step = ((w - px(22)) / count.max(1)).min(px(119));
            for id in buttons {
                let button = self.controls[&id];
                if IsWindowEnabled(button).as_bool() {
                    place(button, [x, top + px(111), step - px(6), px(25)]);
                    let _ = ShowWindow(button, SW_SHOWNA);
                    x += step;
                } else {
                    let _ = ShowWindow(button, SW_HIDE);
                }
            }
            let y = if has_path { 61 } else { 33 };
            place(
                self.controls[&HINT],
                [px(15), top + px(y), w - px(30), px(106 - y)],
            );
        }
    }
    fn set(&self, id: usize, s: &str) {
        if text(self.controls[&id]) != s {
            set_text(self.controls[&id], s);
        }
    }
    fn enable(&self, id: usize, on: bool) {
        // SAFETY: these child handles belong to this manager's thread.
        unsafe {
            let _ = EnableWindow(self.controls[&id], on);
        }
    }
    fn checked(&self, id: usize) -> bool {
        send(self.controls[&id], BM_GETCHECK, 0, 0) == 1
    }
    fn selected(&self) -> String {
        self.draft.rows()[self.row].0.clone()
    }
    fn status(&self, id: &str) -> &'static str {
        let s = &self.draft;
        if !s.enabled || !s.active(id) || (id != EVERYTHING && !s.compare) {
            return "pm_off";
        }
        if id == EVERYTHING && !s.global {
            return "pm_search_off";
        }
        if id == TEXT || s.catalog.bundled(id) {
            return "pm_ready";
        }
        let Some(d) = &self.detected else {
            return "pm_scanning";
        };
        if id == EVERYTHING {
            return if d.connected && d.running {
                "pm_connected"
            } else if !self.saved.enabled || !self.saved.global || !self.saved.prefer {
                "pm_pending"
            } else {
                "pm_fallback"
            };
        }
        if d.paths.contains_key(id) {
            "pm_ready"
        } else if s.catalog.bindings.contains_key(id) {
            "pm_missing"
        } else if matches!(id, BEYOND | WINMERGE) {
            "pm_notfound"
        } else {
            "pm_unbound"
        }
    }
    fn default_id(&self) -> Option<&str> {
        let selected = self.draft.catalog.selected.as_str();
        if selected == AUTO {
            self.detected.as_ref().and_then(|d| d.auto.as_deref())
        } else {
            Some(selected)
        }
    }
    fn default_row(&self) -> usize {
        self.draft
            .rows()
            .iter()
            .position(|(id, _)| Some(id.as_str()) == self.default_id())
            .unwrap_or(1)
    }
    fn draw(&self, rebuild: bool) {
        let rows = self.draft.rows();
        let list = self.controls[&LIST];
        let s = &self.draft;
        let c = &s.catalog;
        let default = self.default_id();
        let name = rows
            .iter()
            .find(|(id, _)| Some(id.as_str()) == default)
            .map(|r| r.1.as_str())
            .unwrap_or_else(|| {
                self.tr(if self.detected.is_none() {
                    "pm_scanning"
                } else {
                    "pm_none"
                })
            });
        self.set(
            SUMMARY,
            &format!(
                "{}  {}{}",
                self.tr("pm_current"),
                if c.selected == AUTO {
                    self.tr("pm_automatic")
                } else {
                    ""
                },
                name
            ),
        );
        if rebuild {
            send(list, ctl::LVM_DELETEALLITEMS, 0, 0);
        }
        for (i, (id, name)) in rows.iter().enumerate() {
            let state = self.tr(self.status(id));
            let builtin = matches!(id.as_str(), EVERYTHING | BEYOND | WINMERGE);
            let marked;
            let display = if Some(id.as_str()) == default {
                marked = format!("{name}  {}", self.tr("pm_default_mark"));
                &marked
            } else {
                name
            };
            let values = [
                display,
                self.tr(if id == EVERYTHING {
                    "pm_search"
                } else {
                    "pm_diff"
                }),
                self.tr(if id == TEXT || c.bundled(id) {
                    "pm_builtin"
                } else if !builtin {
                    "pm_other"
                } else if c.bindings.contains_key(id) {
                    "pm_manual"
                } else {
                    "pm_external"
                }),
                state,
                self.tr(if s.active(id) { "pm_yes" } else { "pm_no" }),
            ];
            for (j, value) in values.iter().enumerate() {
                let mut label = wide(*value);
                let item = LVITEMW {
                    mask: ctl::LVIF_TEXT,
                    iItem: i as i32,
                    iSubItem: j as i32,
                    pszText: PWSTR(label.as_mut_ptr()),
                    ..Default::default()
                };
                send(
                    list,
                    if rebuild && j == 0 {
                        ctl::LVM_INSERTITEMW
                    } else {
                        ctl::LVM_SETITEMTEXTW
                    },
                    i,
                    &raw const item as isize,
                );
            }
        }
        if rebuild {
            let flags = ctl::LIST_VIEW_ITEM_STATE_FLAGS(ctl::LVIS_FOCUSED.0 | ctl::LVIS_SELECTED.0);
            let item = LVITEMW {
                state: flags,
                stateMask: flags,
                ..Default::default()
            };
            send(
                list,
                ctl::LVM_SETITEMSTATE,
                self.row,
                &raw const item as isize,
            );
            send(list, ctl::LVM_ENSUREVISIBLE, self.row, 0);
        }
        let (id, label) = &rows[self.row];
        let search = id == EVERYTHING;
        let custom = c.installed.iter().find(|m| &m.id == id);
        let status_key = self.status(id);
        let status = self.tr(status_key);
        let scope = custom
            .map(|m| rust_i18n::t!(m.target_key()).into_owned())
            .unwrap_or_else(|| {
                self.tr(if id == TEXT {
                    "pm_native_target"
                } else if search {
                    "pm_index"
                } else {
                    "pm_targets"
                })
                .to_string()
            });
        self.set(NAME, &format!("{label}  ·  {scope}  ·  {status}"));
        let path = self
            .detected
            .as_ref()
            .and_then(|d| d.paths.get(id))
            .cloned()
            .or_else(|| c.bindings.get(id).map(|p| p.display().to_string()));
        self.set(PATH, path.as_deref().unwrap_or_default());
        self.set(
            HINT,
            self.tr(if !s.enabled {
                "pm_master_off"
            } else if !s.active(id) {
                "pm_disabled_hint"
            } else if search && !s.global {
                "pm_global_hint"
            } else if search {
                "pm_search_hint"
            } else if !s.compare {
                "pm_diff_off"
            } else if id == TEXT {
                "pm_native_hint"
            } else if c.bundled(id) {
                "pm_winmerge_hint"
            } else if custom.is_some() {
                "pm_custom_hint"
            } else if status_key == "pm_ready" {
                "pm_ready_hint"
            } else if status_key == "pm_notfound" || status_key == "pm_missing" {
                "pm_missing_hint"
            } else {
                "pm_compare_hint"
            }),
        );
        for (button, on) in [
            (MASTER, s.enabled),
            (COMPARE, s.compare),
            (GLOBAL, s.global),
            (ACTIVE, s.active(id)),
        ] {
            send(self.controls[&button], BM_SETCHECK, usize::from(on), 0);
        }
        self.enable(
            DEFAULT,
            !search && status_key == "pm_ready" && &c.selected != id,
        );
        self.enable(AUTO_SELECT, !search && c.selected != AUTO);
        self.enable(BROWSE, !search && id != TEXT);
        self.enable(CLEAR, c.bindings.contains_key(id));
        self.enable(REMOVE, custom.is_some());
        self.enable(WEBSITE, custom.is_none() && id != TEXT);
        self.enable(APPLY, self.saved != self.draft);
        self.layout_actions();
    }
    fn detect(&mut self, retry: bool) {
        if self.scan.is_some() && !retry {
            return;
        }
        let (provider, answer) = flume::bounded(1);
        if self.tx.send(Event::Status(retry, provider)).is_err() {
            return;
        }
        let (tx, rx) = flume::bounded(1);
        self.scan = Some(rx);
        let owner = self.window.0 as isize;
        let snapshot = self.draft.clone();
        let shell = self.shell.clone();
        crate::explorer::spawn_thread("plugin-status", move || {
            let mut d = Detection::default();
            let mut c = (*snapshot.catalog).clone();
            c.selected = AUTO.into();
            d.auto = c.locate(&*shell).map(|(id, _)| id.to_owned());
            for (id, _) in c.choices() {
                c.selected = id.clone();
                c.disabled.remove(&id);
                if let Some((_, path)) = c.locate(&*shell) {
                    d.paths.insert(id, path);
                }
            }
            d.running = snapshot.enabled
                && snapshot.prefer
                && snapshot.global
                && crate::platform::everything::ready();
            d.connected = answer
                .recv_timeout(std::time::Duration::from_secs(1))
                .unwrap_or(false);
            if tx.send(d).is_ok() {
                wake(owner);
            }
        });
    }
    fn receive(&mut self) {
        if let Some(rx) = &self.scan
            && let Ok(d) = rx.try_recv()
        {
            self.scan = None;
            if self.detected.as_ref() != Some(&d) {
                self.detected = Some(d);
                let select = std::mem::take(&mut self.follow_initial_default);
                if select {
                    self.row = self.default_row();
                }
                self.draw(select);
            }
        }
        if let Some(rx) = &self.pick
            && let Ok(result) = rx.try_recv()
        {
            self.pick = None;
            match result {
                Ok(Some(mut c)) => {
                    let id = if c.installed.len() > self.draft.catalog.installed.len() {
                        std::mem::replace(&mut c.selected, self.draft.catalog.selected.clone())
                    } else {
                        self.selected()
                    };
                    self.draft.catalog = Arc::new(c);
                    self.row = self
                        .draft
                        .rows()
                        .iter()
                        .position(|r| r.0 == id)
                        .unwrap_or(1);
                    self.updated();
                }
                Ok(None) => {}
                Err(e) => {
                    alert(self.window, &e.message(), MB_ICONWARNING);
                }
            }
            focus(self.controls[&LIST]);
        }
        if let Some((close, rx)) = &self.saving
            && let Ok((ok, current)) = rx.try_recv()
        {
            let close = *close;
            self.saving = None;
            if ok && close {
                destroy(self.window);
                return;
            }
            self.saved = current.clone();
            self.draft = current;
            self.row = self.row.min(self.draft.rows().len() - 1);
            self.updated();
            if !ok {
                alert(self.window, self.tr("pm_conflict"), MB_ICONWARNING);
            }
        }
    }
    fn updated(&mut self) {
        self.scan = None;
        self.detected = None;
        self.draw(true);
        self.detect(false);
    }
    fn command(&mut self, id: usize) {
        if self.pick.is_some() || self.saving.is_some() {
            return;
        }
        if let Some(&button) = self.controls.get(&id) {
            // SAFETY: the control is owned by this window.
            if !unsafe { IsWindowEnabled(button) }.as_bool() {
                return;
            }
        }
        if id != LIST {
            self.follow_initial_default = false;
        }
        let selected = self.selected();
        match id {
            LIST => {
                let i = send(
                    self.controls[&LIST],
                    ctl::LVM_GETNEXTITEM,
                    usize::MAX,
                    ctl::LVNI_SELECTED as isize,
                ) as usize;
                if i != self.row && i < self.draft.rows().len() {
                    self.follow_initial_default = false;
                    self.row = i;
                    self.draw(false);
                }
                return;
            }
            MASTER => self.draft.enabled = self.checked(id),
            COMPARE => self.draft.compare = self.checked(id),
            GLOBAL => self.draft.global = self.checked(id),
            ACTIVE if selected == EVERYTHING => self.draft.prefer = self.checked(id),
            ACTIVE => {
                let on = self.checked(id);
                Arc::make_mut(&mut self.draft.catalog).set_enabled(&selected, on);
            }
            DEFAULT => Arc::make_mut(&mut self.draft.catalog).selected = selected,
            AUTO_SELECT => Arc::make_mut(&mut self.draft.catalog).selected = AUTO.into(),
            REFRESH => {
                self.detected = None;
                self.draw(false);
                self.detect(true);
                return;
            }
            BROWSE | ADD => {
                let mut c = (*self.draft.catalog).clone();
                let previous = c.selected.clone();
                if id == BROWSE {
                    c.selected = selected;
                }
                let (tx, rx) = flume::bounded(1);
                self.pick = Some(rx);
                let shell = self.shell.clone();
                let owner = self.window.0 as isize;
                crate::explorer::spawn_thread("manager-picker", move || {
                    let result = c
                        .pick(&*shell, Some(WindowRef::from_raw(owner)), id == ADD)
                        .map(|v| {
                            v.map(|mut next| {
                                if id == BROWSE {
                                    next.selected = previous;
                                }
                                next
                            })
                        });
                    if tx.send(result).is_ok() {
                        wake(owner);
                    }
                });
                return;
            }
            CLEAR => {
                Arc::make_mut(&mut self.draft.catalog)
                    .bindings
                    .remove(&selected);
            }
            REMOVE => {
                if !alert(
                    self.window,
                    self.tr("adapter_confirm"),
                    MB_YESNO | MB_ICONQUESTION,
                ) {
                    return;
                }
                let c = Arc::make_mut(&mut self.draft.catalog);
                let old = std::mem::replace(&mut c.selected, selected.clone());
                c.remove();
                if old != selected {
                    c.selected = old;
                }
                self.row = self.row.min(self.draft.rows().len() - 1);
            }
            WEBSITE => {
                let url = match selected.as_str() {
                    EVERYTHING => "https://www.voidtools.com/",
                    BEYOND => "https://www.scootersoftware.com/",
                    WINMERGE => "https://winmerge.org/",
                    _ => return,
                };
                let _ = self.tx.send(Event::Website(url));
                return;
            }
            OK | APPLY => {
                if self.draft == self.saved {
                    if id == OK {
                        destroy(self.window);
                    }
                    return;
                }
                let (tx, rx) = flume::bounded(1);
                let owner = self.window.0 as isize;
                let done = Box::new(move |accepted, state| {
                    if tx.send((accepted, state)).is_ok() {
                        wake(owner);
                    }
                });
                if self
                    .tx
                    .send(Event::Save(self.saved.clone(), self.draft.clone(), done))
                    .is_ok()
                {
                    self.saving = Some((id == OK, rx));
                }
                return;
            }
            CANCEL => {
                destroy(self.window);
                return;
            }
            _ => return,
        }
        self.updated();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn edits_are_staged_and_stale_bindings_cannot_be_overwritten() {
        let mut s = Settings::fresh_profile();
        let old = State::from_settings(&s);
        let mut next = old.clone();
        Arc::make_mut(&mut next.catalog).selected = WINMERGE.into();
        assert_eq!(s.plugins.selected, AUTO);
        let mut other = s.clone();
        Arc::make_mut(&mut other.plugins).selected = BEYOND.into();
        assert!(!next.merge(&old, &mut other));
        assert_eq!(other.plugins.selected, BEYOND);
        s.global_search = !old.global;
        assert!(next.merge(&old, &mut s));
        assert_eq!(s.plugins.selected, WINMERGE);
        assert_ne!(s.global_search, old.global);
    }
}
