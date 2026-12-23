//! Windows configuration editor. Each invocation owns its message loop, common dialogs,
//! fonts and draft. Only Apply and OK publish data back to the GPUI thread.

mod adapters;
mod config;
mod forms;
mod layout;
pub(crate) mod manager;
pub(crate) mod text_diff;
pub(crate) use config::Draft;

pub(crate) enum Change {
    Apply(Draft, Draft),
    Detail(DetailRequest),
    Plugins,
    Layout,
    Report(Style, Box<dyn FnOnce(bool) + Send>),
}

enum DetailResult {
    Back(Draft),
    Navigate,
    Failed,
}

pub(crate) struct DetailRequest {
    pub(crate) action: &'static str,
    pub(crate) owner: isize,
    pub(crate) title: String,
    targets: Vec<String>,
    result: flume::Sender<DetailResult>,
}

impl DetailRequest {
    pub(crate) fn finish(mut self, settings: &crate::settings::Settings, navigate: bool) {
        let result = if navigate {
            DetailResult::Navigate
        } else {
            DetailResult::Back(Draft::new(settings, std::mem::take(&mut self.targets)))
        };
        let _ = self.result.try_send(result);
    }
}

impl Drop for DetailRequest {
    fn drop(&mut self) {
        // A failed window creation or a dropped workspace must not leave the editor disabled.
        let _ = self.result.try_send(DetailResult::Failed);
        wake(self.owner);
    }
}

mod native;

use arke_core::wide;
use std::collections::BTreeMap;
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::HFONT;
use windows::Win32::UI::Controls::{EM_GETMODIFY, EM_LIMITTEXT, EM_SETCUEBANNER};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetFocus, GetKeyState, VK_CONTROL, VK_ESCAPE, VK_F1, VK_F3, VK_RETURN, VK_SPACE,
};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

use crate::xy_style::{Rule, Style, schema::*};
use native::*;

const OK: usize = 1;
const CANCEL: usize = 2;
const APPLY: usize = 3;
const RESET: usize = 4;
const HELP: usize = 5;
const NAV: usize = 10;
const FIND: usize = 11;
const JUMP: usize = 12;
const LIST_VIEW: usize = 13;
const RULES: usize = 14;
const EXPRESSION: usize = 15;
const NEW: usize = 16;
const EDIT: usize = 17;
const DELETE: usize = 18;
const UP: usize = 19;
const DOWN: usize = 20;
const TEXT_COLOR: usize = 21;
const BG_COLOR: usize = 22;
const CLEAR_TEXT: usize = 23;
const CLEAR_BG: usize = 24;
const FONT_PICK: usize = 25;
const ALL_FONTS: usize = 29;
const CELLS: usize = 30;
const APPLY_TO: usize = 31;
const ACCENT: usize = 50;
const TINT: usize = 51;
const IMAGE: usize = 52;
const CLEAR_IMAGE: usize = 53;
const FIELD: usize = 1000;
const SWATCH: usize = 3000;
const FORM_WIDTH: i32 = 568;

#[derive(Clone, Copy)]
enum Kind {
    Check,
    Choice,
    Paint,
    Text,
    Color(HWND, Swatch),
    Number(i32, i32),
    Size,
}

struct Field {
    key: &'static str,
    caption: &'static str,
    default: String,
    kind: Kind,
    h: HWND,
}

struct Editor {
    root: HWND,
    view: HWND,
    page: HWND,
    nav: HWND,
    navigation: Vec<Option<usize>>,
    chinese: bool,
    actions: Vec<&'static str>,
    search: HWND,
    footer: Vec<(HWND, i32, i32)>,
    dpi: u32,
    fonts: [Font; 3],
    samples: Vec<Font>,
    labels: BTreeMap<&'static str, &'static str>,
    tab: usize,
    list_view: usize,
    fields: Vec<Field>,
    height: i32,
    x: i32,
    y: i32,
    selected: usize,
    cells: bool,
    custom: [COLORREF; 16],
    draft: Style,
    saved: Draft,
    picker: Option<adapters::Picker>,
    report: Option<flume::Receiver<bool>>,
    detail: Option<(usize, flume::Receiver<DetailResult>)>,
    shell: std::sync::Arc<dyn crate::shell::Shell>,
    defaults: Style,
    apply: Box<dyn Fn(Change)>,
    last_match: Option<(String, usize)>,
}

fn labels(chinese: bool) -> BTreeMap<&'static str, &'static str> {
    include_str!("style_editor/labels.tsv")
        .lines()
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let key = cols.next()?;
            let zh = cols.next()?;
            Some((key, if chinese { zh } else { cols.next()? }))
        })
        .chain(forms::titles(chinese))
        .collect()
}

pub(crate) fn own_detail(child: isize, owner: isize) {
    let child = HWND(child as *mut _);
    let owner = HWND(owner as *mut _);
    let mut pid = 0;
    // SAFETY: the child is a top-level GPUI window on this thread. Its owner is an
    // in-process window, not a child control or an HWND from an external caller.
    unsafe {
        GetWindowThreadProcessId(owner, Some(&raw mut pid));
        if pid == std::process::id() {
            SetWindowLongPtrW(child, GWLP_HWNDPARENT, owner.0 as isize);
        }
    }
}

pub(crate) fn report_titles() -> [&'static str; 3] {
    let labels = labels(rust_i18n::locale().starts_with("zh"));
    let mut it = labels["report_titles"].split('|');
    std::array::from_fn(|_| it.next().unwrap_or_default())
}

fn fonts(dpi: u32) -> [Font; 3] {
    [
        Font::new("Microsoft YaHei UI", scale(dpi, 12), false),
        Font::new("Microsoft YaHei UI", scale(dpi, 12), true),
        Font::new("Microsoft YaHei UI", scale(dpi, 25), true),
    ]
}

pub(crate) fn run(
    owner: isize,
    initial: Draft,
    start: &str,
    shell: std::sync::Arc<dyn crate::shell::Shell>,
    apply: impl Fn(Change) + 'static,
) {
    let Some(_instance) = single_instance(CLASS, "StyleEditor", |_| {}) else {
        return;
    };
    let language = rust_i18n::locale();
    let chinese = language.starts_with("zh");
    let labels = labels(chinese);
    let title = format!(
        "{} - {} (64-bit)",
        labels["window"],
        crate::build_info::DISPLAY_VERSION
    );
    let Some(root) = root(HWND(owner as *mut _), &title, CLASS, [866, 821]) else {
        log::error!("Unable to create the appearance editor");
        return;
    };
    let dpi = dpi_of(root);
    let fonts = fonts(dpi);
    let ui = fonts[0].0;
    let view = child(
        root,
        100,
        CLASS,
        "",
        WS_CLIPCHILDREN | WS_VSCROLL | WS_HSCROLL,
        WS_EX_CONTROLPARENT,
        ui,
    );
    let nav = child(
        root,
        NAV,
        w!("LISTBOX"),
        labels["window"],
        WS_TABSTOP
            | WS_VSCROLL
            | WINDOW_STYLE(
                (LBS_NOTIFY | LBS_NOINTEGRALHEIGHT | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS) as u32,
            ),
        Default::default(),
        ui,
    );
    let tab = PAGES.iter().position(|p| *p == start).unwrap_or(6);
    let mut navigation = Vec::new();
    for (heading, range) in config::GROUPS {
        send(
            nav,
            LB_ADDSTRING,
            0,
            wide(labels[heading]).as_ptr() as isize,
        );
        navigation.push(None);
        for page in range.clone() {
            send(
                nav,
                LB_ADDSTRING,
                0,
                wide(labels[PAGES[page]]).as_ptr() as isize,
            );
            navigation.push(Some(page));
        }
    }
    let index = navigation.iter().position(|i| *i == Some(tab)).unwrap();
    send(nav, LB_SETCURSEL, index, 0);
    let search = child(
        root,
        FIND,
        w!("EDIT"),
        "",
        WS_TABSTOP | WS_BORDER | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
        Default::default(),
        ui,
    );
    send(
        search,
        EM_SETCUEBANNER,
        0,
        wide(labels["find"]).as_ptr() as isize,
    );
    let mut footer = Vec::new();
    for (id, key, x, width) in [
        (HELP, "help", 13, 62),
        (JUMP, "jump", 201, 64),
        (RESET, "reset", -356, 103),
        (APPLY, "apply", -244, 74),
        (OK, "ok", -166, 74),
        (CANCEL, "cancel", -88, 74),
    ] {
        let style = if id == OK {
            BS_DEFPUSHBUTTON
        } else {
            BS_PUSHBUTTON
        };
        let h = child(
            root,
            id,
            w!("BUTTON"),
            labels[key],
            WS_TABSTOP | WINDOW_STYLE(style as u32),
            Default::default(),
            ui,
        );
        footer.push((h, x, width));
    }
    let mut editor = Editor {
        root,
        view,
        page: HWND::default(),
        nav,
        navigation,
        chinese,
        actions: Vec::new(),
        search,
        footer,
        dpi,
        fonts,
        samples: Vec::new(),
        labels,
        tab,
        list_view: 0,
        fields: Vec::new(),
        height: 0,
        x: 0,
        y: 0,
        selected: 0,
        cells: false,
        custom: [COLORREF(0xffffff); 16],
        draft: initial.style.clone(),
        shell,
        saved: initial,
        picker: None,
        report: None,
        detail: None,
        defaults: config::snapshot(&crate::settings::Settings::fresh_profile()),
        apply: Box::new(apply),
        last_match: None,
    };
    editor.build();
    editor.dirty(false);
    // SAFETY: all controls and the message loop belong to this thread. The application
    // receives plain style data, never HWNDs or pointers into this stack frame.
    unsafe {
        let _ = ShowWindow(root, SW_SHOW);
        let _ = SetForegroundWindow(root);
        focus(nav);
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            if editor.message(&msg) {
                continue;
            }
            let old = GetFocus();
            if !IsDialogMessageW(root, &raw const msg).as_bool() {
                let _ = TranslateMessage(&raw const msg);
                DispatchMessageW(&raw const msg);
            }
            let active = GetFocus();
            if old != active && IsChild(editor.page, active).as_bool() {
                editor.reveal(active);
            }
        }
        if IsWindow(Some(root)).as_bool() {
            destroy(root);
        }
    }
}

impl Editor {
    fn tr(&self, key: &'static str) -> &'static str {
        self.labels.get(key).copied().unwrap_or(key)
    }
    fn px(&self, n: i32) -> i32 {
        scale(self.dpi, n)
    }
    fn control(&self, id: usize) -> HWND {
        // SAFETY: only the current page's integer child identifiers are looked up.
        unsafe { GetDlgItem(Some(self.page), id as i32) }.unwrap_or_default()
    }
    fn dirty(&self, changed: bool) {
        // SAFETY: Apply is a child of our private root window.
        unsafe {
            if let Ok(h) = GetDlgItem(Some(self.root), APPLY as i32) {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(h, changed);
            }
        }
    }
    fn select_tab(&self) {
        if let Some(at) = self.navigation.iter().position(|i| *i == Some(self.tab)) {
            send(self.nav, LB_SETCURSEL, at, 0);
        }
    }
    fn modified(&self) -> bool {
        self.saved.style != self.draft
    }
    fn save(&mut self) -> bool {
        let switching = ["cfg_layout", "cfg_language"]
            .into_iter()
            .any(|key| self.saved.style.values.get(key) != self.draft.values.get(key));
        let previous = self.saved.clone();
        self.saved.style = self.draft.clone();
        (self.apply)(Change::Apply(previous, self.saved.clone()));
        self.dirty(false);
        switching
    }
    fn build(&mut self) {
        self.actions.clear();
        destroy(self.page);
        self.samples.clear();
        self.fields.clear();
        self.page = child(
            self.view,
            101,
            CLASS,
            "",
            WS_CLIPCHILDREN,
            WS_EX_CONTROLPARENT,
            self.fonts[0].0,
        );
        self.height = self.layout();
        self.resize();
        self.update_swatches();
        if self.tab == 3 {
            self.display_rules();
        }
    }
    fn resize(&mut self) {
        let (w, h) = client(self.root);
        if w == 0 || h == 0 {
            return;
        }
        let footer = h - self.px(35);
        let left = (w - self.px(FORM_WIDTH + 40)).clamp(self.px(157), self.px(249));
        place(
            self.nav,
            [
                self.px(14),
                self.px(12),
                left - self.px(9),
                footer - self.px(22),
            ],
        );
        send(
            self.nav,
            LB_SETITEMHEIGHT,
            0,
            ((self.px(705) / 38).max(self.px(18))) as isize,
        );
        for (i, page) in self.navigation.iter().enumerate() {
            if page.is_none() {
                send(self.nav, LB_SETITEMDATA, i, self.fonts[1].0.0 as isize);
            }
        }
        let x = left + self.px(17);
        place(
            self.view,
            [x, self.px(4), w - x - self.px(8), footer - self.px(10)],
        );
        let room = w - self.px(365);
        let jump_x = room.min(self.px(265)) - self.px(64);
        place(
            self.search,
            [self.px(80), footer, jump_x - self.px(84), self.px(24)],
        );
        for &(button, x, width) in &self.footer {
            let at = if x < 0 {
                w - self.px(-x)
            } else if x == 201 {
                jump_x
            } else {
                self.px(x)
            };
            place(button, [at, footer, self.px(width), self.px(24)]);
        }
        self.scroll(self.x, self.y);
    }
    fn scroll(&mut self, x: i32, y: i32) {
        let width = self.px(FORM_WIDTH);
        let height = self.px(self.height);
        // Hiding one scrollbar can change the available size on the other axis.
        for _ in 0..2 {
            let (w, h) = client(self.view);
            self.x = scroll(self.view, SB_HORZ, width, w, x);
            self.y = scroll(self.view, SB_VERT, height, h, y);
        }
        place(self.page, [-self.x, -self.y, width, height]);
    }
    fn reveal(&mut self, h: HWND) {
        let mut r = RECT::default();
        let mut v = RECT::default();
        // SAFETY: the two outputs are local, and both handles are in this editor.
        unsafe {
            if GetWindowRect(h, &raw mut r).is_err()
                || GetWindowRect(self.view, &raw mut v).is_err()
            {
                return;
            }
        }
        let (width, height) = client(self.view);
        let dx = (r.left - v.left).min(0) + (r.right - v.left - width).max(0);
        let dy = (r.top - v.top).min(0) + (r.bottom - v.top - height).max(0);
        if dx != 0 || dy != 0 {
            self.scroll(self.x + dx, self.y + dy);
        }
    }
    fn message(&mut self, msg: &MSG) -> bool {
        if let Some((id, rx)) = &self.detail {
            if let Ok(result) = rx.try_recv() {
                let id = *id;
                self.detail = None;
                if matches!(result, DetailResult::Navigate) {
                    destroy(self.root);
                    return true;
                }
                // SAFETY: the editor thread owns this window throughout the message loop.
                unsafe {
                    let _ =
                        windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(self.root, true);
                    let _ = SetForegroundWindow(self.root);
                }
                if let DetailResult::Back(fresh) = result {
                    if ["cfg_language", "cfg_layout"]
                        .iter()
                        .any(|k| self.saved.style.values.get(*k) != fresh.style.values.get(*k))
                    {
                        destroy(self.root);
                        return true;
                    }
                    if self.saved.style != fresh.style {
                        self.draft = fresh.style.clone();
                        self.saved = fresh;
                        self.build();
                        self.dirty(false);
                    }
                } else {
                    alert(self.root, self.tr("more_failed"), MB_ICONWARNING);
                }
                focus(self.control(id));
            } else if matches!(msg.message, EVENT | WM_KEYDOWN | WM_CLOSE) {
                return true;
            }
        }
        if let Some(report) = &self.report
            && let Ok(ready) = report.try_recv()
        {
            self.report = None;
            alert(
                self.root,
                self.tr(if ready {
                    "report_ready"
                } else {
                    "report_no_list"
                }),
                MB_ICONINFORMATION,
            );
        }
        if self.picker.is_some() {
            self.finish_picker();
            if self.picker.is_some()
                && matches!(
                    msg.message,
                    EVENT | WM_KEYDOWN | WM_LBUTTONDOWN | WM_LBUTTONDBLCLK
                )
            {
                return true;
            }
        }
        let w = msg.wParam.0;
        let from = HWND(msg.lParam.0 as *mut _);
        if msg.hwnd == self.root && msg.message != WM_KEYDOWN {
            match msg.message {
                RESIZE => self.resize(),
                DPI => {
                    self.collect(false);
                    self.dpi = dpi_of(self.root);
                    let old = std::mem::replace(&mut self.fonts, fonts(self.dpi));
                    for (h, _, _) in &self.footer {
                        set_font(*h, self.fonts[0].0);
                    }

                    for h in [self.nav, self.view, self.search] {
                        set_font(h, self.fonts[0].0);
                    }
                    self.build();
                    drop(old);
                }
                SCROLL => match msg.lParam.0 as u32 {
                    WM_MOUSEWHEEL => {
                        self.scroll(self.x, self.y - (w >> 16) as i16 as i32 * self.px(63) / 120)
                    }
                    WM_VSCROLL => self.scroll(
                        self.x,
                        scroll_target(self.view, SB_VERT, (w & 65535) as i32, self.px(22)),
                    ),
                    _ => self.scroll(
                        scroll_target(self.view, SB_HORZ, (w & 65535) as i32, self.px(22)),
                        self.y,
                    ),
                },
                EVENT => {
                    // Rebuilding a page destroys the original senders of pending edit notifications.
                    // SAFETY: Win32 validates window membership; commands from dialog keys lack a handle.
                    if from.0.is_null() || unsafe { IsChild(self.root, from) }.as_bool() {
                        self.command(w & 65535, (w >> 16) as u32);
                    }
                }
                RESET_COLOR => {
                    let sender = HWND(w as *mut _);
                    if let Some(i) = self
                        .fields
                        .iter()
                        .position(|f| matches!(f.kind,Kind::Color(h,_) if h==sender))
                    {
                        self.dirty(true);
                        self.pick(i, true);
                    }
                }
                _ => return false,
            }
            return true;
        }
        let list = self.control(RULES);
        if self.tab == 3
            && msg.hwnd == list
            && msg.message == WM_LBUTTONDOWN
            && (msg.lParam.0 as u16 as i32) < self.px(20)
        {
            let hit = send(list, LB_ITEMFROMPOINT, 0, msg.lParam.0) as usize;
            if hit >> 16 == 0 {
                self.toggle_rule(hit);
            }
            return true;
        }
        if msg.message != WM_KEYDOWN {
            return false;
        }
        let key = w as u16;
        // SAFETY: thread-local keyboard state; no pointer arguments.
        if key == b'F' as u16 && unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0 {
            select(self.search);
            return true;
        }
        // SAFETY: read the editor thread's own modifier state.
        if key == b'S' as u16 && unsafe { GetKeyState(VK_CONTROL.0.into()) } < 0 {
            self.command(APPLY, BN_CLICKED);
            return true;
        }
        if key == VK_F1.0 {
            self.command(HELP, 0);
            return true;
        }
        if key == VK_F3.0 || (key == VK_RETURN.0 && msg.hwnd == self.search) {
            self.jump();
            return true;
        }
        if self.tab == 3 && msg.hwnd == list && key == VK_SPACE.0 {
            self.toggle_rule(self.selected);
            return true;
        }
        if key == VK_ESCAPE.0 || key == VK_RETURN.0 {
            let open = |combo: HWND| {
                // SAFETY: editable combo boxes give keyboard focus to a nested EDIT.
                (msg.hwnd == combo || unsafe { IsChild(combo, msg.hwnd) }.as_bool())
                    && send(combo, CB_GETDROPPEDSTATE, 0, 0) != 0
            };
            if (self.tab == 0 && open(self.control(LIST_VIEW)))
                || self.fields.iter().any(|f| {
                    matches!(f.kind, Kind::Choice | Kind::Paint | Kind::Number(..)) && open(f.h)
                })
            {
                return false;
            }
            if key == VK_ESCAPE.0 {
                destroy(self.root);
                return true;
            }
            if self.tab == 3 && msg.hwnd == self.control(EXPRESSION) {
                self.save_pattern();
                self.display_rules();
                focus(list);
                return true;
            }
            // SAFETY: dialog item id lookup is an integer read on this thread.
            let id = unsafe { GetDlgCtrlID(msg.hwnd) } as usize;
            if id >= SWATCH || (id != 0 && id < FIELD && !matches!(id, NAV | RULES)) {
                self.command(id, BN_CLICKED);
            } else {
                self.command(OK, 0);
            }
            return true;
        }
        false
    }

    fn command(&mut self, id: usize, notification: u32) {
        // Edit controls post EN_CHANGE during creation, before the new page is painted.
        if notification == EN_CHANGE
            && id >= FIELD
            && let Some(field) = self.fields.get(id - FIELD)
            && text(field.h) == self.draft.text(field.key, &field.default)
        {
            if matches!(field.kind, Kind::Color(..)) || self.tab == 1 {
                self.update_swatches();
            }
            return;
        }
        if (id >= FIELD
            && matches!(
                notification,
                EN_CHANGE | CBN_SELCHANGE | CBN_EDITCHANGE | BN_CLICKED
            ))
            || (matches!(id, RESET|NEW..=CLEAR_BG|FONT_PICK..=ALL_FONTS|APPLY_TO)
                && notification == BN_CLICKED)
        {
            self.dirty(true);
        }
        if (forms::ACTION..FIELD).contains(&id) && notification == BN_CLICKED {
            let Some(&action) = self.actions.get(id - forms::ACTION) else {
                return;
            };
            if !self.collect(true) {
                return;
            }
            if action == "Report" {
                if self.report.is_none() {
                    let owner = self.root.0 as isize;
                    let (tx, rx) = flume::bounded(1);
                    self.report = Some(rx);
                    (self.apply)(Change::Report(
                        self.draft.clone(),
                        Box::new(move |ready| {
                            if tx.send(ready).is_ok() {
                                wake(owner);
                            }
                        }),
                    ));
                }
                return;
            }
            if self.modified() {
                if !alert(
                    self.root,
                    self.tr("more_prompt"),
                    MB_YESNO | MB_ICONQUESTION,
                ) {
                    return;
                }
                if self.save() {
                    destroy(self.root);
                    return;
                }
            }
            if matches!(action, "Layout" | "Plugins") {
                (self.apply)(if action == "Layout" {
                    Change::Layout
                } else {
                    Change::Plugins
                });
                destroy(self.root);
                return;
            }
            let (result, rx) = flume::bounded(1);
            self.detail = Some((id, rx));
            // SAFETY: only this editor is disabled, not the application's main window.
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(self.root, false);
            }
            (self.apply)(Change::Detail(DetailRequest {
                action,
                title: text(self.control(id)).trim_end_matches('…').to_owned(),
                owner: self.root.0 as isize,
                targets: self.saved.targets.clone(),
                result,
            }));
            return;
        }
        if (ACCENT..=CLEAR_IMAGE).contains(&id)
            && notification == BN_CLICKED
            && PAGES[self.tab] == "controls_more"
        {
            if !self.collect(true) {
                return;
            }
            match id {
                IMAGE => self.pick_background(),
                CLEAR_IMAGE => self.set_background(String::new()),
                _ => {
                    let key = if id == ACCENT {
                        "cfg_accent"
                    } else {
                        "cfg_tint"
                    };
                    let initial = self.draft.rgb(key, 0x5c97de);
                    if let Some(value) = choose_color(self.root, initial, &mut self.custom) {
                        self.draft
                            .values
                            .insert(key.into(), format!("#{value:06x}"));
                        self.build();
                        self.dirty(self.modified());
                        focus(self.control(id));
                    }
                }
            }
            return;
        }
        if id >= SWATCH && notification == BN_CLICKED {
            self.pick(id - SWATCH, false);
            return;
        }
        if id >= FIELD {
            if notification == BN_CLICKED {
                self.dependency(id);
            }
            if matches!(
                notification,
                EN_CHANGE | CBN_SELCHANGE | CBN_EDITCHANGE | BN_CLICKED
            ) {
                self.update_swatches();
            }
            return;
        }
        match (id, notification) {
            (NAV, LBN_SELCHANGE) => {
                let i = send(self.nav, LB_GETCURSEL, 0, 0) as usize;
                let current = self
                    .navigation
                    .iter()
                    .position(|p| *p == Some(self.tab))
                    .unwrap();
                let next = if i < current && i > 0 {
                    i - 1
                } else {
                    i.saturating_add(1)
                };
                let page = self
                    .navigation
                    .get(i)
                    .copied()
                    .flatten()
                    .or_else(|| self.navigation.get(next).copied().flatten());
                if let Some(page) = page
                    && self.tab != page
                    && self.collect(true)
                {
                    self.tab = page;
                    self.last_match = None;
                    self.x = 0;
                    self.y = 0;
                    self.build();
                }
                self.select_tab();
                self.dirty(self.modified());
            }
            (LIST_VIEW, CBN_SELCHANGE) => {
                let view = self.control(LIST_VIEW);
                let i = send(view, CB_GETCURSEL, 0, 0) as usize;
                if i < LIST.len() && self.collect(true) {
                    self.list_view = i;
                    self.build();
                    focus(self.control(LIST_VIEW));
                } else {
                    send(view, CB_SETCURSEL, self.list_view, 0);
                }
            }
            (OK | APPLY, BN_CLICKED) => {
                if self.collect(true) {
                    if self.save() || id == OK {
                        destroy(self.root);
                    }
                }
            }
            (CANCEL, BN_CLICKED) => destroy(self.root),
            (HELP, BN_CLICKED) => {
                alert(
                    self.root,
                    &self.tr("help_text").replace("\\n", "\r\n"),
                    MB_ICONINFORMATION,
                );
            }
            (JUMP, BN_CLICKED) => self.jump(),
            (RESET, BN_CLICKED) => {
                if alert(
                    self.root,
                    self.tr("reset_prompt"),
                    MB_YESNO | MB_ICONQUESTION,
                ) {
                    for f in &self.fields {
                        if let Some(v) = self
                            .defaults
                            .values
                            .get(f.key)
                            .filter(|_| f.key.starts_with("cfg_") && f.key != "cfg_layout")
                        {
                            self.draft.values.insert(f.key.into(), v.clone());
                        } else if !matches!(f.key, "cfg_tag" | "cfg_layout") {
                            self.draft.values.remove(f.key);
                        }
                    }
                    if self.tab == 0 {
                        for group in LIST {
                            for &(key, ..) in group {
                                self.draft.values.remove(key);
                            }
                        }
                    }
                    if self.tab == 2 {
                        for key in CUSTOM_CELLS {
                            self.draft.values.remove(key);
                        }
                    }
                    if self.tab == 3 {
                        self.draft.rules = Style::default().rules;
                        self.selected = 0;
                    }
                    self.build();
                }
            }
            (APPLY_TO, BN_CLICKED) if self.tab == 2 => {
                if alert(
                    self.root,
                    self.tr("apply_to_prompt"),
                    MB_YESNO | MB_ICONQUESTION,
                ) {
                    for group in &LIST[1..] {
                        for (&(key, ..), &(source, ..)) in group.iter().zip(LIST[0]) {
                            if let Some(value) = self.draft.values.get(source).cloned() {
                                self.draft.values.insert(key.into(), value);
                            } else {
                                self.draft.values.remove(key);
                            }
                        }
                    }
                }
            }
            (CELLS, BN_CLICKED) if self.collect(true) => {
                self.cells = !self.cells;
                self.build();
                if self.cells {
                    self.scroll(self.x, self.px(self.height));
                }
            }
            (FONT_PICK..=ALL_FONTS, BN_CLICKED) if self.tab == 4 && self.collect(true) => {
                self.pick_font(id)
            }
            (RULES, LBN_SELCHANGE | LBN_DBLCLK) if self.tab == 3 => {
                let i = send(self.control(RULES), LB_GETCURSEL, 0, 0) as usize;
                if i < self.draft.rules.len() {
                    self.save_pattern();
                    self.selected = i;
                    self.rule_details();
                }
                if notification == LBN_DBLCLK {
                    select(self.control(EXPRESSION));
                }
            }
            (EXPRESSION, EN_CHANGE | EN_KILLFOCUS) if self.tab == 3 => {
                if self.save_pattern() {
                    self.dirty(true);
                    let i = send(self.control(RULES), LB_GETCURSEL, 0, 0) as usize;
                    if i < self.draft.rules.len() {
                        self.selected = i;
                    }
                    self.display_rules();
                }
            }
            (NEW..=CLEAR_BG, BN_CLICKED) if self.tab == 3 => self.rule_command(id),
            _ => {}
        }
    }

    fn collect(&mut self, warn: bool) -> bool {
        if self.tab == 3 {
            self.save_pattern();
            if warn
                && let Some(i) = self
                    .draft
                    .rules
                    .iter()
                    .position(|r| r.pattern.trim().is_empty())
            {
                self.selected = i;
                self.display_rules();
                alert(self.root, self.tr("invalid_rule"), MB_ICONWARNING);
                select(self.control(EXPRESSION));
                return false;
            }
        }
        for f in &self.fields {
            let mut value = text(f.h);
            let mut error = None;
            match f.kind {
                Kind::Check => value = send(f.h, BM_GETCHECK, 0, 0).to_string(),
                Kind::Choice => value = send(f.h, CB_GETCURSEL, 0, 0).to_string(),
                Kind::Paint => {
                    let index = send(f.h, CB_GETCURSEL, 0, 0) as usize;
                    if let Some(name) = forms::paint_values(f.key).get(index) {
                        value = (*name).to_owned();
                    }
                }
                Kind::Color(..) => match parse_hex(&value) {
                    Some(c) => value = format!("{c:06X}"),
                    None => error = Some(self.tr("invalid_hex").to_owned()),
                },
                Kind::Number(min, max) => {
                    if value.is_empty() && min == 0 {
                        value = "0".into();
                    }
                    if !value.parse::<i32>().is_ok_and(|n| (min..=max).contains(&n)) {
                        error = Some(format!("{} {min} – {max}", self.tr("invalid_int")));
                    }
                }
                Kind::Size => {
                    if !value
                        .parse::<f32>()
                        .is_ok_and(|n| (6.0..=72.0).contains(&n))
                    {
                        error = Some(self.tr("invalid_font").into());
                    }
                }
                Kind::Text if f.key == "title" && !value.contains("<app>") => {
                    error = Some(self.tr("invalid_title").into())
                }
                Kind::Text if f.key.starts_with("font_") && value.trim().is_empty() => {
                    error = Some(self.tr("invalid_font").into())
                }
                Kind::Text
                    if f.key == "interpreter"
                        && self.draft.flag("interpreter_enabled", false)
                        && crate::xy_style::templates::executable(&value).is_none() =>
                {
                    error = Some(self.tr("invalid_interpreter").into())
                }
                _ => {}
            }
            let explicit_template = self.tab == 5
                && matches!(f.kind, Kind::Text)
                && !value.is_empty()
                && (send(f.h, EM_GETMODIFY, 0, 0) != 0 || self.draft.values.contains_key(f.key));
            if let Some(problem) = error {
                if warn {
                    let h = f.h;
                    self.reveal(h);
                    alert(self.root, &problem, MB_ICONWARNING);
                    select(h);
                    return false;
                }
            } else if value == f.default
                && !explicit_template
                && (!f.key.starts_with("cfg_") || f.key == "cfg_tag")
            {
                self.draft.values.remove(f.key);
            } else {
                self.draft.values.insert(f.key.into(), value);
            }
        }
        true
    }

    fn jump(&mut self) {
        let needle = text(self.search).trim().to_lowercase();
        if needle.is_empty() {
            select(self.search);
            return;
        }
        if !self.collect(true) {
            return;
        }
        let start = self
            .last_match
            .as_ref()
            .filter(|(old, _)| *old == needle)
            .map_or(0, |(_, at)| at + 1);
        let order: Vec<_> = self.navigation.iter().filter_map(|&p| p).collect();
        let original = order.iter().position(|&p| p == self.tab).unwrap();
        for step in 0..=order.len() {
            let page = order[(original + step) % order.len()];
            let heading = self.tr(PAGES[page]).to_lowercase().contains(&needle)
                || PAGES[page].contains(&needle);
            if step != 0 {
                if step != order.len()
                    && !heading
                    && page >= 6
                    && !forms::has_match(PAGES[page], self.chinese, &needle)
                {
                    continue;
                }
                self.tab = page;
                self.build();
            }
            if step > 0 && heading {
                self.last_match = None;
                self.scroll(0, 0);
                self.select_tab();
                focus(self.nav);
                return;
            }
            let from = if step == 0 { start } else { 0 };
            if let Some((ix, f)) = self.fields.iter().enumerate().skip(from).find(|(_, f)| {
                self.tr(f.caption).to_lowercase().contains(&needle) || f.key.contains(&needle)
            }) {
                let target = f.h;
                self.last_match = Some((needle, ix));
                self.select_tab();
                self.reveal(target);
                focus(target);
                return;
            }
            if let Some(ix) = (0..self.actions.len()).find(|i| {
                self.fields.len() + *i >= from
                    && text(self.control(forms::ACTION + *i))
                        .to_lowercase()
                        .contains(&needle)
            }) {
                self.last_match = Some((needle, self.fields.len() + ix));
                self.select_tab();
                let target = self.control(forms::ACTION + ix);
                self.reveal(target);
                focus(target);
                return;
            }
        }
        alert(self.root, self.tr("not_found"), MB_ICONINFORMATION);
        select(self.search);
    }

    fn update_swatches(&self) {
        let color = |key: &str, base| {
            self.fields
                .iter()
                .find_map(|f| match f.kind {
                    Kind::Color(_, (_, fallback, ..)) if f.key == key => {
                        Some(parse_hex(&text(f.h)).unwrap_or(fallback))
                    }
                    _ => None,
                })
                .unwrap_or(base)
        };
        for f in &self.fields {
            if let Kind::Color(h, (_, _, fg, bg)) = f.kind {
                paint(h, color(fg, 0), color(bg, 0xffffff));
            }
        }
        if self.tab == 1 {
            self.dark_samples();
        }
    }
    fn pick(&mut self, i: usize, reset: bool) {
        let Some(f) = self.fields.get(i) else { return };
        let Kind::Color(_, (_, fallback, ..)) = f.kind else {
            return;
        };
        let value = if reset {
            Some(fallback)
        } else {
            choose_color(
                self.root,
                parse_hex(&text(f.h)).unwrap_or(fallback),
                &mut self.custom,
            )
        };
        if let Some(value) = value {
            set_text(f.h, &format!("{value:06X}"));
            self.update_swatches();
        }
    }
    fn pick_font(&mut self, id: usize) {
        let i = if id == ALL_FONTS { 0 } else { id - FONT_PICK };
        let (name, size, family, pt) = FONTS[i];
        let family = self.draft.text(name, family);
        let pt = self.draft.text(size, pt);
        if id == ALL_FONTS {
            let (face, points) = (family.to_owned(), pt.to_owned());
            for (key, number, ..) in &FONTS[1..] {
                self.draft.values.insert((*key).into(), face.clone());
                self.draft.values.insert((*number).into(), points.clone());
            }
        } else if let Some((face, points)) =
            choose_font(self.root, family, pt.parse().unwrap_or(9.0))
        {
            self.draft.values.insert(name.into(), face);
            self.draft.values.insert(size.into(), points);
        } else {
            return;
        }
        self.build();
        focus(self.control(id));
    }

    fn save_pattern(&mut self) -> bool {
        let pattern = text(self.control(EXPRESSION));
        if let Some(r) = self.draft.rules.get_mut(self.selected)
            && r.pattern != pattern
        {
            r.pattern = pattern;
            return true;
        }
        false
    }
    fn display_rules(&mut self) {
        let list = self.control(RULES);
        let top = send(list, LB_GETTOPINDEX, 0, 0).max(0) as usize;
        send(list, WM_SETREDRAW, 0, 0);
        send(list, LB_RESETCONTENT, 0, 0);
        for rule in &self.draft.rules {
            let index = send(list, LB_ADDSTRING, 0, wide(&rule.pattern).as_ptr() as isize);
            let data = (i64::from(rule.enabled) << 48)
                | (i64::from(rule.foreground.unwrap_or(0) & 0xff_ffff) << 24)
                | i64::from(rule.background.unwrap_or(0xffffff) & 0xff_ffff);
            if index >= 0 {
                send(list, LB_SETITEMDATA, index as usize, data as isize);
            }
        }
        self.selected = self.selected.min(self.draft.rules.len().saturating_sub(1));
        send(list, LB_SETTOPINDEX, top, 0);
        send(list, LB_SETCURSEL, self.selected, 0);
        send(list, WM_SETREDRAW, 1, 0);
        // SAFETY: redraw the private list control after the batch update.
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::InvalidateRect(Some(list), None, true);
        }
        self.rule_details();
    }
    fn rule_details(&self) {
        let rule = self.draft.rules.get(self.selected);
        let edit = self.control(EXPRESSION);
        let pattern = rule.map_or("", |r| r.pattern.as_str());
        if text(edit) != pattern {
            set_text(edit, pattern);
        }
        let fg = rule.and_then(|r| r.foreground).unwrap_or(0);
        let bg = rule.and_then(|r| r.background).unwrap_or(0xffffff);
        paint(self.control(TEXT_COLOR), fg, bg);
        paint(self.control(BG_COLOR), fg, bg);
        for id in [
            EDIT, DELETE, UP, DOWN, TEXT_COLOR, BG_COLOR, CLEAR_TEXT, CLEAR_BG, EXPRESSION,
        ] {
            let enabled = rule.is_some()
                && (id != UP || self.selected > 0)
                && (id != DOWN || self.selected + 1 < self.draft.rules.len());
            // SAFETY: all ids belong to the current page.
            unsafe {
                let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                    self.control(id),
                    enabled,
                );
            }
        }
    }
    fn toggle_rule(&mut self, i: usize) {
        self.dirty(true);
        self.save_pattern();
        if let Some(rule) = self.draft.rules.get_mut(i) {
            rule.enabled = !rule.enabled;
            self.selected = i;
            self.display_rules();
            focus(self.control(RULES));
        }
    }
    fn rule_command(&mut self, id: usize) {
        self.save_pattern();
        let i = self.selected;
        let rules = &mut self.draft.rules;
        if id == NEW {
            if let Some(empty) = rules.iter().position(|r| r.pattern.trim().is_empty()) {
                self.selected = empty;
            } else {
                self.selected = rules.len();
                rules.push(Rule {
                    enabled: true,
                    ..Default::default()
                });
            }
        } else if i < rules.len() {
            match id {
                DELETE => {
                    rules.remove(i);
                }
                UP if i > 0 => {
                    rules.swap(i, i - 1);
                    self.selected -= 1;
                }
                DOWN if i + 1 < rules.len() => {
                    rules.swap(i, i + 1);
                    self.selected += 1;
                }
                TEXT_COLOR | BG_COLOR | CLEAR_TEXT | CLEAR_BG => {
                    let fg = matches!(id, TEXT_COLOR | CLEAR_TEXT);
                    let color = if fg {
                        &mut rules[i].foreground
                    } else {
                        &mut rules[i].background
                    };
                    if matches!(id, CLEAR_TEXT | CLEAR_BG) {
                        *color = None;
                    } else if let Some(value) = choose_color(
                        self.root,
                        color.unwrap_or(if fg { 0 } else { 0xffffff }),
                        &mut self.custom,
                    ) {
                        *color = Some(value);
                    }
                }
                _ => {}
            }
        }
        self.display_rules();
        if matches!(id, NEW | EDIT) {
            let edit = self.control(EXPRESSION);
            self.reveal(edit);
            select(edit);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_editor_languages_share_the_same_pages_and_choices() {
        let zh = labels(true);
        let en = labels(false);
        assert_eq!(
            zh.len(),
            include_str!("style_editor/labels.tsv").lines().count()
                + forms::titles(true)
                    .map(|(k, _)| k)
                    .collect::<std::collections::BTreeSet<_>>()
                    .len()
        );
        assert!(zh.keys().eq(en.keys()));
        for language in [&zh, &en] {
            assert!(language.values().all(|text| !text.trim().is_empty()));
            for key in PAGES
                .into_iter()
                .chain(CUSTOM_CELLS)
                .chain(FONTS.map(|entry| entry.0))
                .chain(FILTER_FLAGS.iter().map(|entry| entry.0))
            {
                assert!(language.contains_key(key), "missing {key}");
            }
            for group in [TREE, TABS, LIST[0], OTHER, LEFT, HIGHLIGHTS] {
                for &(key, ..) in group {
                    assert!(language.contains_key(key), "missing {key}");
                }
            }
            for (key, count) in [
                ("list_view", LIST.len()),
                ("grid_choices", 4),
                ("appearance_choices", 3),
                ("focus_choices", 3),
            ] {
                assert_eq!(language[key].split('|').count(), count);
            }
        }
    }
}
