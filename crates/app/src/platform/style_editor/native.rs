//! Win32 controls used only by the editor's message loop. The window procedure never
//! borrows the editable model: a common dialog can pump these same messages recursively.

use arke_core::wide;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::Dialogs::*;
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, EM_SETSEL, ODS_FOCUS, ODS_SELECTED, ODT_LISTBOX, SetScrollInfo,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::SetFocus;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

pub(super) const EVENT: u32 = WM_APP + 1;
pub(super) const RESIZE: u32 = WM_APP + 2;
pub(super) const RESET_COLOR: u32 = WM_APP + 3;
pub(super) const SCROLL: u32 = WM_APP + 4;
pub(super) const DPI: u32 = WM_APP + 5;
pub(super) const CLASS: PCWSTR = w!("DirWeaveStyleEditor");

pub(super) fn wake(owner: isize) {
    // SAFETY: a pointer-free wakeup. The editor receives all results via its own channels.
    unsafe {
        let _ = PostMessageW(
            Some(HWND(owner as *mut _)),
            WM_NULL,
            Default::default(),
            Default::default(),
        );
    }
}

pub(super) fn scale(dpi: u32, n: i32) -> i32 {
    (n * dpi as i32 + 48) / 96
}

pub(super) fn dpi_of(window: HWND) -> u32 {
    // SAFETY: a missing or no longer valid owner is allowed and returns zero.
    match unsafe { GetDpiForWindow(window) } {
        0 => 96,
        dpi => dpi,
    }
}

fn instance() -> HINSTANCE {
    // SAFETY: the current executable remains loaded for the entire thread lifetime.
    unsafe { GetModuleHandleW(None) }.unwrap_or_default().into()
}

pub(super) fn single_instance(
    class: PCWSTR,
    kind: &str,
    activate: impl FnOnce(HWND),
) -> Option<windows::core::Owned<windows::Win32::Foundation::HANDLE>> {
    use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
    use windows::Win32::System::Threading::CreateMutexW;
    let pid = std::process::id();
    let name = wide(format!("Local\\DirWeave.{kind}.{pid}"));
    // SAFETY: the named object lives exactly as long as the editor thread. No lock is
    // acquired or waited for; the kernel serializes create-vs-open for concurrent launches.
    unsafe {
        let handle = CreateMutexW(None, false, PCWSTR(name.as_ptr())).ok()?;
        let existing = GetLastError() == ERROR_ALREADY_EXISTS;
        let instance = windows::core::Owned::new(handle);
        if !existing {
            return Some(instance);
        }
        let mut previous = None;
        while let Ok(window) = FindWindowExW(None, previous, class, PCWSTR::null()) {
            let mut owner = 0;
            GetWindowThreadProcessId(window, Some(&raw mut owner));
            if owner == pid {
                if IsIconic(window).as_bool() {
                    let _ = ShowWindowAsync(window, SW_RESTORE);
                }
                let _ = SetForegroundWindow(GetLastActivePopup(window));
                activate(window);
                break;
            }
            previous = Some(window);
        }
        None
    }
}

pub(super) fn root(owner: HWND, title: &str, class: PCWSTR, size: [i32; 2]) -> Option<HWND> {
    let inst = instance();
    let dpi = dpi_of(owner);
    // SAFETY: all class resources are system-owned or static. The work-area output and
    // UTF-16 title buffer remain live through their respective synchronous calls.
    unsafe {
        let wc = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            lpfnWndProc: Some(proc),
            hInstance: inst,
            hIcon: LoadIconW(Some(inst), PCWSTR(1 as *const u16)).unwrap_or_default(),
            hIconSm: LoadImageW(
                Some(inst),
                PCWSTR(1 as *const u16),
                IMAGE_ICON,
                scale(dpi, 16),
                scale(dpi, 16),
                LR_SHARED,
            )
            .map(|image| HICON(image.0))
            .unwrap_or_default(),
            lpszClassName: class,
            hCursor: LoadCursorW(None, IDC_ARROW).ok()?,
            hbrBackground: GetSysColorBrush(COLOR_BTNFACE),
            ..Default::default()
        };
        RegisterClassExW(&raw const wc);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(
            MonitorFromWindow(owner, MONITOR_DEFAULTTONEAREST),
            &raw mut info,
        )
        .as_bool()
        {
            return None;
        }
        let m = info.rcWork;
        let width = scale(dpi, size[0]).min(m.right - m.left);
        let height = scale(dpi, size[1]).min(m.bottom - m.top);
        CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class,
            PCWSTR(wide(title).as_ptr()),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            m.left + (m.right - m.left - width) / 2,
            m.top + (m.bottom - m.top - height) / 2,
            width,
            height,
            (!owner.0.is_null()).then_some(owner),
            None,
            Some(inst),
            None,
        )
        .ok()
    }
}

pub(super) fn child(
    parent: HWND,
    id: usize,
    class: PCWSTR,
    label: &str,
    style: WINDOW_STYLE,
    ex: WINDOW_EX_STYLE,
    font: HFONT,
) -> HWND {
    // SAFETY: for child windows the menu parameter is an integer control id. Win32 copies
    // the label and keeps the font alive only by handle, owned by the editor.
    let h = unsafe {
        CreateWindowExW(
            ex,
            class,
            PCWSTR(wide(label).as_ptr()),
            style | WS_VISIBLE | WS_CHILD,
            0,
            0,
            0,
            0,
            Some(parent),
            Some(HMENU(id as *mut _)),
            Some(instance()),
            None,
        )
    }
    .unwrap_or_default();
    set_font(h, font);
    h
}

pub(super) fn place(h: HWND, rect: [i32; 4]) {
    let [x, y, width, height] = rect;
    // SAFETY: child handle used on the creating thread.
    unsafe {
        let _ = MoveWindow(h, x, y, width.max(1), height.max(1), true);
    }
}

pub(super) fn client(h: HWND) -> (i32, i32) {
    let mut rect = RECT::default();
    // SAFETY: `rect` is writable for this call.
    unsafe {
        let _ = GetClientRect(h, &raw mut rect);
    }
    (rect.right, rect.bottom)
}

pub(super) fn destroy(h: HWND) {
    if !h.0.is_null() {
        // SAFETY: the editor destroys only its own windows on their creating thread.
        unsafe {
            let _ = DestroyWindow(h);
        }
    }
}

pub(super) fn send(h: HWND, msg: u32, w: usize, l: isize) -> isize {
    // SAFETY: restricted to private controls. Pointer-valued arguments are buffers that live
    // until the synchronous message returns.
    unsafe { SendMessageW(h, msg, Some(WPARAM(w)), Some(LPARAM(l))).0 }
}

pub(super) fn text(h: HWND) -> String {
    // SAFETY: the output slice bounds the write even if the text changes.
    unsafe {
        let mut buf = vec![0; GetWindowTextLengthW(h).clamp(0, 65535) as usize + 1];
        let n = GetWindowTextW(h, &mut buf) as usize;
        String::from_utf16_lossy(&buf[..n])
    }
}

pub(super) fn set_text(h: HWND, text: &str) {
    // SAFETY: Windows copies the NUL-terminated label before the temporary drops.
    unsafe {
        let _ = SetWindowTextW(h, PCWSTR(wide(text).as_ptr()));
    }
}

pub(super) fn focus(h: HWND) {
    // SAFETY: input belongs to our window thread.
    unsafe {
        let _ = SetFocus(Some(h));
    }
}

pub(super) fn select(h: HWND) {
    focus(h);
    send(h, EM_SETSEL, 0, -1);
}

pub(super) fn alert(h: HWND, msg: &str, flags: MESSAGEBOX_STYLE) -> bool {
    // SAFETY: synchronous call with the editor as owner.
    unsafe { MessageBoxW(Some(h), PCWSTR(wide(msg).as_ptr()), w!("DirWeave"), flags) == IDYES }
}

pub(super) fn scroll(h: HWND, axis: SCROLLBAR_CONSTANTS, total: i32, page: i32, value: i32) -> i32 {
    let info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
        nMin: 0,
        nMax: total.max(1) - 1,
        nPage: page.max(1) as u32,
        nPos: value,
        ..Default::default()
    };
    // SAFETY: `info` is initialized and the scrollbar belongs to the viewport.
    unsafe { SetScrollInfo(h, axis, &raw const info, true) }
}

pub(super) fn scroll_target(h: HWND, axis: SCROLLBAR_CONSTANTS, command: i32, step: i32) -> i32 {
    let mut s = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    // SAFETY: `s` has the correct structure size.
    unsafe {
        let _ = GetScrollInfo(h, axis, &raw mut s);
    }
    match SCROLLBAR_COMMAND(command) {
        SB_TOP => 0,
        SB_BOTTOM => s.nMax,
        SB_LINEUP => s.nPos - step,
        SB_LINEDOWN => s.nPos + step,
        SB_PAGEUP => s.nPos - s.nPage as i32,
        SB_PAGEDOWN => s.nPos + s.nPage as i32,
        SB_THUMBPOSITION | SB_THUMBTRACK => s.nTrackPos,
        _ => s.nPos,
    }
}

fn logfont(face: &str, px: i32, bold: bool) -> LOGFONTW {
    let mut f = LOGFONTW {
        lfHeight: -px,
        lfWeight: if bold { 700 } else { 400 },
        lfCharSet: DEFAULT_CHARSET,
        lfQuality: CLEARTYPE_QUALITY,
        ..Default::default()
    };
    let name = wide(face);
    let n = name.len().min(f.lfFaceName.len() - 1);
    f.lfFaceName[..n].copy_from_slice(&name[..n]);
    f
}

pub(super) struct Font(pub HFONT);
impl Font {
    pub(super) fn new(face: &str, px: i32, bold: bool) -> Self {
        // SAFETY: the LOGFONT name is bounded and NUL-terminated.
        Self(unsafe { CreateFontIndirectW(&logfont(face, px, bold)) })
    }
}
impl Drop for Font {
    fn drop(&mut self) {
        // SAFETY: the controls using this font have already been removed or assigned new fonts.
        unsafe {
            let _ = DeleteObject(HGDIOBJ(self.0.0));
        }
    }
}

pub(super) fn set_font(h: HWND, font: HFONT) {
    send(h, WM_SETFONT, font.0 as usize, 1);
}

pub(super) fn choose_font(owner: HWND, face: &str, pt: f32) -> Option<(String, String)> {
    let mut font = logfont(
        face,
        (pt * dpi_of(owner) as f32 / 72.).round() as i32,
        false,
    );
    let mut info = CHOOSEFONTW {
        lStructSize: size_of::<CHOOSEFONTW>() as u32,
        hwndOwner: owner,
        lpLogFont: &raw mut font,
        Flags: CF_SCREENFONTS
            | CF_INITTOLOGFONTSTRUCT
            | CF_NOSTYLESEL
            | CF_FORCEFONTEXIST
            | CF_LIMITSIZE
            | CF_NOVERTFONTS,
        nSizeMin: 6,
        nSizeMax: 72,
        ..Default::default()
    };
    // SAFETY: the dialog writes to `info` and `font` only during this call.
    if !unsafe { ChooseFontW(&raw mut info) }.as_bool() {
        return None;
    }
    let n = font
        .lfFaceName
        .iter()
        .position(|&v| v == 0)
        .unwrap_or(font.lfFaceName.len());
    Some((
        String::from_utf16_lossy(&font.lfFaceName[..n]),
        format!("{:.2}", info.iPointSize as f32 / 10.),
    ))
}

fn bgr(rgb: u32) -> COLORREF {
    COLORREF((rgb & 0xff00) | ((rgb & 0xff) << 16) | ((rgb >> 16) & 0xff))
}

pub(super) fn choose_color(owner: HWND, rgb: u32, custom: &mut [COLORREF; 16]) -> Option<u32> {
    let mut info = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: owner,
        rgbResult: bgr(rgb),
        lpCustColors: custom.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    // SAFETY: `custom` holds all sixteen COLORREFs for the duration of the modal call.
    unsafe { ChooseColorW(&raw mut info) }
        .as_bool()
        .then(|| bgr(info.rgbResult.0).0)
}

pub(super) fn paint(h: HWND, fg: u32, bg: u32) {
    // SAFETY: owner-drawn buttons use their own window word for numeric color data only.
    unsafe {
        SetWindowLongPtrW(
            h,
            GWLP_USERDATA,
            ((i64::from(fg) << 24) | i64::from(bg)) as isize,
        );
        let _ = InvalidateRect(Some(h), None, true);
    }
}

fn draw(item: &DRAWITEMSTRUCT) {
    let h = item.hwndItem;
    let dc = item.hDC;
    let mut rc = item.rcItem;
    let list = item.CtlType == ODT_LISTBOX;
    if list && item.itemID == u32::MAX {
        return;
    }
    // SAFETY: owner draw is synchronous. Buffers target our controls, and selected GDI
    // objects are restored before returning the borrowed device context to Windows.
    unsafe {
        let (bits, label) = if list {
            let pos = item.itemID as usize;
            let len = send(h, LB_GETTEXTLEN, pos, 0);
            if !(0..=65535).contains(&len) {
                return;
            }
            let mut name = vec![0u16; len as usize + 1];
            send(h, LB_GETTEXT, pos, name.as_mut_ptr() as isize);
            (item.itemData as u64, name)
        } else {
            (GetWindowLongPtrW(h, GWLP_USERDATA) as u64, wide(text(h)))
        };
        let mut label = label;
        label.pop();
        let dpi = dpi_of(h);
        let nav = list && item.CtlID as usize == super::NAV;
        let heading = nav && item.itemData != 0;
        let font = if heading {
            item.itemData as *mut _
        } else {
            send(h, WM_GETFONT, 0, 0) as *mut _
        };
        let old = SelectObject(dc, HGDIOBJ(font));
        let selected = !heading && item.itemState.0 & ODS_SELECTED.0 != 0;
        let bits = if nav {
            if selected { 0xcce8ff } else { 0xffffff }
        } else {
            bits
        };
        if list && !nav {
            FillRect(dc, &raw const rc, GetSysColorBrush(COLOR_WINDOW));
            let side = scale(dpi, 12);
            let y = rc.top + (rc.bottom - rc.top - side) / 2;
            let x = rc.left + scale(dpi, 4);
            let mut check = RECT {
                left: x,
                top: y,
                right: x + side,
                bottom: y + side,
            };
            let state = if bits >> 48 != 0 {
                DFCS_CHECKED
            } else {
                DFCS_BUTTONCHECK
            };
            let _ = DrawFrameControl(dc, &raw mut check, DFC_BUTTON, state);
            rc.left = check.right + scale(dpi, 4);
            let mut size = SIZE::default();
            let _ = GetTextExtentPoint32W(dc, &label, &raw mut size);
            rc.right = rc.right.min(rc.left + size.cx + scale(dpi, 8));
        }
        let brush = CreateSolidBrush(bgr(bits as u32 & 0xff_ffff));
        FillRect(dc, &raw const rc, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
        if !list || selected {
            let border = if selected {
                COLOR_HIGHLIGHT
            } else {
                COLOR_3DSHADOW
            };
            FrameRect(dc, &raw const item.rcItem, GetSysColorBrush(border));
        }
        rc.left += scale(
            dpi,
            if heading {
                8
            } else if nav {
                25
            } else {
                3
            },
        );
        rc.right -= scale(dpi, 3);
        let align = if list { DT_LEFT } else { DT_CENTER };
        let old_mode = SetBkMode(dc, TRANSPARENT);
        let old_fg = SetTextColor(dc, bgr((bits >> 24) as u32 & 0xff_ffff));
        DrawTextW(
            dc,
            &mut label,
            &raw mut rc,
            DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX | align,
        );
        SetTextColor(dc, old_fg);
        SetBkMode(dc, BACKGROUND_MODE(old_mode as u32));
        SelectObject(dc, old);
        if !nav && item.itemState.0 & ODS_FOCUS.0 != 0 {
            let _ = DrawFocusRect(dc, &raw const item.rcItem);
        }
    }
}

unsafe extern "system" fn proc(h: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: Win32 supplies the message-specific structures during synchronous dispatch.
    // Only integer values and child handles are posted to the editor's private event loop.
    unsafe {
        let root = GetAncestor(h, GA_ROOT);
        let post = |msg, w, l| {
            let _ = PostMessageW(Some(root), msg, w, l);
        };
        match msg {
            WM_DRAWITEM if l.0 != 0 => {
                draw(&*(l.0 as *const DRAWITEMSTRUCT));
                return LRESULT(1);
            }
            WM_NOTIFY if w.0 == super::text_diff::LIST && l.0 != 0 => {
                use windows::Win32::UI::Controls as ctl;
                if (*(l.0 as *const ctl::NMHDR)).code == ctl::NM_CUSTOMDRAW {
                    let draw = &mut *(l.0 as *mut ctl::NMLVCUSTOMDRAW);
                    if draw.nmcd.dwDrawStage == ctl::CDDS_PREPAINT {
                        return LRESULT(ctl::CDRF_NOTIFYITEMDRAW as isize);
                    }
                    if draw.nmcd.dwDrawStage == ctl::CDDS_ITEMPREPAINT
                        && draw.nmcd.lItemlParam.0 != 0
                        && GetSysColor(COLOR_WINDOW) == 0xffffff
                        && GetSysColor(COLOR_WINDOWTEXT) == 0
                    {
                        draw.clrTextBk = bgr(draw.nmcd.lItemlParam.0 as u32);
                    }
                }
            }
            WM_NOTIFY if w.0 == super::manager::LIST && l.0 != 0 => {
                let header = &*(l.0 as *const windows::Win32::UI::Controls::NMHDR);
                if header.code == windows::Win32::UI::Controls::LVN_ITEMCHANGED {
                    post(EVENT, w, LPARAM(0));
                }
            }
            WM_COMMAND => post(EVENT, w, l),
            WM_CONTEXTMENU => post(RESET_COLOR, w, LPARAM(0)),
            WM_SIZE if h == root && w.0 != SIZE_MINIMIZED as usize => {
                post(RESIZE, WPARAM(0), LPARAM(0))
            }
            WM_DPICHANGED if h == root && l.0 != 0 => {
                let r = *(l.0 as *const RECT);
                let _ = SetWindowPos(
                    h,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                post(DPI, WPARAM(0), LPARAM(0));
            }
            WM_GETMINMAXINFO if h == root && l.0 != 0 => {
                let min = &mut *(l.0 as *mut MINMAXINFO);
                let dpi = dpi_of(h);
                min.ptMinTrackSize.x = scale(dpi, 540);
                min.ptMinTrackSize.y = scale(dpi, 368);
            }
            WM_VSCROLL | WM_HSCROLL | WM_MOUSEWHEEL if l.0 == 0 || msg == WM_MOUSEWHEEL => {
                post(SCROLL, w, LPARAM(msg as isize))
            }
            WM_DESTROY if GetWindowLongW(h, GWL_STYLE) as u32 & WS_CHILD.0 == 0 => {
                PostQuitMessage(0)
            }
            _ => return DefWindowProcW(h, msg, w, l),
        }
    }
    LRESULT(0)
}
