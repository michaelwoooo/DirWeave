//! Local Everything 1.4+ IPC. Only query already indexed fixed disks, never start a
//! program or load a DLL. The public QUERY2W / LIST2 wire format uses 32-bit HWNDs.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use arke_core::index::{BuildRules, IndexHit, Overlay, Seen, is_build_dir, is_indexable};
use arke_core::index_query::{Kind, NameMatch, Query};
use arke_core::journal::Listed;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, FindWindowW, GWLP_USERDATA, GetWindowLongPtrW,
    GetWindowThreadProcessId, HWND_MESSAGE, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx,
    PM_NOREMOVE, PeekMessageW, QS_SENDMESSAGE, RegisterClassW, SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, SetWindowLongPtrW, WM_COPYDATA, WM_USER, WNDCLASSW,
};
use windows::core::w;

const QUERY2W: usize = 18;
const REPLY: usize = 0x4457_4553;
const FIELDS: u32 = 0x04 | 0x10 | 0x40 | 0x100; // full path, size, modified, attributes
const PAGE: u32 = 512;
const HEADER: usize = 20;
const MAX_REPLY: usize = 16 * 1024 * 1024;

struct Reply {
    from: HWND,
    bytes: Cell<Option<Vec<u8>>>,
}

unsafe extern "system" fn receive(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg != WM_COPYDATA {
        // SAFETY: forward the original window procedure arguments.
        return unsafe { DefWindowProcW(hwnd, msg, w, l) };
    }
    // SAFETY: only `request` sets this pointer, on this thread, for the lifetime of its window.
    let slot = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const Reply;
    if slot.is_null() || l.0 == 0 {
        return LRESULT(0);
    }
    // SAFETY: the OS marshals COPYDATASTRUCT and its buffer for this synchronous message.
    let (reply, data) = unsafe { (&*slot, &*(l.0 as *const COPYDATASTRUCT)) };
    let len = data.cbData as usize;
    if w.0 != reply.from.0 as usize
        || data.dwData != REPLY
        || data.lpData.is_null()
        || !(HEADER..=MAX_REPLY).contains(&len)
    {
        return LRESULT(0);
    }
    // SAFETY: copy before returning, while the bounded WM_COPYDATA buffer is still live.
    let bytes = unsafe { std::slice::from_raw_parts(data.lpData.cast::<u8>(), len) };
    reply.bytes.set(Some(bytes.to_vec()));
    LRESULT(1)
}

struct Receiver(HWND);
impl Drop for Receiver {
    fn drop(&mut self) {
        // SAFETY: on the creating thread, before the borrowed reply slot goes away.
        unsafe {
            SetWindowLongPtrW(self.0, GWLP_USERDATA, 0);
            let _ = DestroyWindow(self.0);
        }
    }
}

pub(crate) fn ready() -> bool {
    server().and_then(|hwnd| info(hwnd, 401, 0)) == Some(1)
}

fn server() -> Option<HWND> {
    // SAFETY: literal window class and a writable process id.
    let window = unsafe { FindWindowW(w!("EVERYTHING_TASKBAR_NOTIFICATION"), None) }.ok()?;
    let mut pid = 0;
    // SAFETY: no process handle is retained.
    unsafe { GetWindowThreadProcessId(window, Some(&raw mut pid)) };
    let exe = super::windows::pipe::process_exe(pid)?;
    let name = exe.file_name()?.to_str()?;
    (name.eq_ignore_ascii_case("Everything.exe") || name.eq_ignore_ascii_case("Everything64.exe"))
        .then_some(window)
}

fn info(server: HWND, code: usize, arg: isize) -> Option<usize> {
    let mut value = 0;
    // SAFETY: Everything WM_USER status requests carry two integers, not pointers.
    let ok = unsafe {
        SendMessageTimeoutW(
            server,
            WM_USER,
            WPARAM(code),
            LPARAM(arg),
            SMTO_ABORTIFHUNG,
            300,
            Some(&raw mut value),
        )
    };
    (ok.0 != 0).then_some(value)
}

fn request(
    server: HWND,
    query: &str,
    offset: u32,
    limit: u32,
    sort: u32,
    cancel: &AtomicBool,
) -> Result<Vec<u8>, &'static str> {
    let slot = Reply {
        from: server,
        bytes: Cell::new(None),
    };
    let class = WNDCLASSW {
        lpszClassName: w!("DirWeaveEverythingReply"),
        lpfnWndProc: Some(receive),
        ..Default::default()
    };
    // SAFETY: class and procedure have static lifetime. Re-registering an existing class is harmless.
    let window = unsafe {
        RegisterClassW(&raw const class);
        Receiver(
            CreateWindowExW(
                Default::default(),
                class.lpszClassName,
                None,
                Default::default(),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .map_err(|_| "cannot create IPC reply window")?,
        )
    };
    // SAFETY: `window` is dropped before `slot`, and its procedure only runs on this worker.
    unsafe { SetWindowLongPtrW(window.0, GWLP_USERDATA, (&raw const slot) as isize) };
    let mut packet: Vec<u8> = [
        window.0.0 as u32,
        REPLY as u32,
        0,
        offset,
        limit,
        FIELDS,
        sort,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    packet.extend(query.encode_utf16().chain([0]).flat_map(u16::to_le_bytes));
    let data = COPYDATASTRUCT {
        dwData: QUERY2W,
        cbData: u32::try_from(packet.len()).map_err(|_| "IPC query too large")?,
        lpData: packet.as_mut_ptr().cast(),
    };
    let mut accepted = 0;
    // SAFETY: the packet outlives the synchronous copy. The response comes in a separate message.
    let sent = unsafe {
        SendMessageTimeoutW(
            server,
            WM_COPYDATA,
            WPARAM(window.0.0 as usize),
            LPARAM((&raw const data) as isize),
            SMTO_ABORTIFHUNG,
            750,
            Some(&raw mut accepted),
        )
    };
    if sent.0 == 0 {
        return Err("IPC send failed or timed out");
    }
    if accepted == 0 {
        return Err("IPC query rejected");
    }
    let start = Instant::now();
    while !cancel.load(Ordering::Relaxed) && start.elapsed() < Duration::from_secs(4) {
        // SAFETY: PeekMessage dispatches incoming synchronous messages on this thread. No
        // other thread's posted input is consumed, and cancellation is checked between waits.
        unsafe {
            let _ = PeekMessageW(&mut MSG::default(), Some(window.0), 0, 0, PM_NOREMOVE);
        }
        if let Some(bytes) = slot.bytes.take() {
            return Ok(bytes);
        }
        // SAFETY: no handles, only a bounded wait for sent messages.
        unsafe { MsgWaitForMultipleObjectsEx(None, 25, QS_SENDMESSAGE, MWMO_INPUTAVAILABLE) };
    }
    Err(if cancel.load(Ordering::Relaxed) {
        "cancelled"
    } else {
        "IPC reply timed out"
    })
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn long(data: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(data.get(at..at + 8)?.try_into().ok()?))
}

fn header(data: &[u8], offset: u32, limit: u32) -> Option<(u32, u32)> {
    let total = word(data, 0)?;
    let n = word(data, 4)?;
    (n <= limit
        && word(data, 8)? == offset
        && word(data, 12)? == FIELDS
        && HEADER + n as usize * 8 <= data.len()
        && (n == 0 || offset.checked_add(n)? <= total))
        .then_some((total, n))
}

fn item(data: &[u8], i: u32, count: u32) -> Option<(PathBuf, u64, u64, u32)> {
    let row = HEADER + i as usize * 8;
    let at = word(data, row + 4)? as usize;
    if at < HEADER + count as usize * 8 || at >= data.len() {
        return None;
    }
    let units = word(data, at)? as usize;
    if units == 0 || units > 32767 {
        return None;
    }
    let end = at + 4 + 2 * units;
    if data.get(end..end + 2)? != [0, 0] {
        return None;
    }
    let name: Vec<_> = data[at + 4..end]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let path = PathBuf::from(String::from_utf16_lossy(&name));
    let size = long(data, end + 2)?;
    let time = long(data, end + 10)?;
    let mut attr = word(data, end + 18)?;
    if word(data, row)? & 1 != 0 {
        attr |= 0x10;
    }
    Some((path, size, time, attr))
}

pub(crate) struct Source {
    roots: Vec<PathBuf>,
    count: usize,
    rules: BuildRules,
}

fn drive(root: &Path) -> Option<u8> {
    let [letter, b':', b'\\'] = *root.to_str()?.as_bytes() else {
        return None;
    };
    letter
        .is_ascii_alphabetic()
        .then(|| letter.to_ascii_uppercase() - b'A')
}

fn scope(roots: &[PathBuf]) -> String {
    let drives = roots
        .iter()
        .map(|r| format!("\"{}\"", r.display()))
        .collect::<Vec<_>>();
    format!("<{}>", drives.join("|"))
}

fn expression(roots: &[PathBuf], q: &Query) -> String {
    let mut out = scope(roots);
    match q.kind {
        Some(Kind::File) => out.push_str(" file:"),
        Some(Kind::Folder) => out.push_str(" folder:"),
        None => {}
    }
    if !q.ext.is_empty() && q.ext.iter().all(|e| e.chars().all(char::is_alphanumeric)) {
        out.push_str(" ext:");
        out.push_str(&q.ext.join(";"));
    }
    if let Some((lo, hi)) = q.size {
        out.push_str(&format!(" size:>={lo}"));
        if hi < u64::MAX {
            out.push_str(&format!(" size:<={hi}"));
        }
    }
    // Send only literal name candidates, never raw Everything operators or content searches.
    let tail = q.text.rsplit(['/', '\\']).next().unwrap_or_default();
    for token in tail.split_whitespace().filter(|t| !t.starts_with('!')) {
        let word = token.trim_start_matches(['\'', '^']).trim_end_matches('$');
        if word.is_empty() || word.contains(['"', '\0', ':', '<', '>', '|']) {
            continue;
        }
        out.push_str(" \"");
        if q.names == NameMatch::Similar {
            out.push('*');
            for c in word.chars().take(48) {
                out.push(c);
                out.push('*');
            }
        } else {
            out.push_str(word);
        }
        out.push('"');
    }
    for glob in &q.globs {
        let pattern = glob.pattern();
        if !pattern.contains(['"', '\0', ':', '<', '>', '|', '/', '\\']) {
            out.push_str(&format!(" \"{pattern}\""));
        }
    }
    out
}

impl Source {
    pub(crate) fn detect(roots: &[PathBuf], rules: BuildRules) -> Option<Self> {
        let hwnd = server()?;
        if info(hwnd, 401, 0)? != 1 {
            return None;
        }
        let roots: Vec<_> = roots
            .iter()
            .filter(|r| drive(r).is_some_and(|d| info(hwnd, 400, d.into()) == Some(1)))
            .cloned()
            .collect();
        if roots.is_empty() {
            return None;
        }
        let data = request(hwnd, &scope(&roots), 0, 0, 1, &AtomicBool::new(false)).ok()?;
        let (count, _) = header(&data, 0, 0)?;
        (count != 0).then_some(Self {
            roots,
            count: count as usize,
            rules,
        })
    }

    fn covers(&self, path: &Path) -> bool {
        let Some(raw) = path.to_str() else {
            return false;
        };
        if !path.is_absolute()
            || raw.contains(['\0', '/'])
            || raw.get(2..).is_none_or(|s| s.contains(':'))
            || raw.split('\\').any(|c| c == ".." || c == ".")
            || path.file_name().is_none()
            || !is_indexable(&self.roots, path)
            || self.rules.is_inside_excluded(path)
        {
            return false;
        }
        if !self.rules.skip_build_dirs {
            return true;
        }
        !path.ancestors().skip(1).any(|dir| {
            let Some(name) = dir.file_name() else {
                return false;
            };
            let name = name.to_string_lossy().to_ascii_lowercase();
            let project = matches!(name.as_str(), "target" | "bin" | "obj");
            let siblings: Vec<_> = if project {
                dir.parent()
                    .and_then(|p| p.read_dir().ok())
                    .into_iter()
                    .flatten()
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
                    .collect()
            } else {
                Vec::new()
            };
            is_build_dir(&name, &mut siblings.iter().map(String::as_str))
        })
    }
}

impl crate::plugins::IndexSource for Source {
    fn name(&self) -> &'static str {
        "Everything"
    }
    fn roots(&self) -> &[PathBuf] {
        &self.roots
    }
    fn count(&self) -> usize {
        self.count
    }
    fn running(&self) -> bool {
        server().is_some()
    }
    fn search(
        &self,
        query: &Query,
        limit: usize,
        show_hidden: bool,
        cancel: &AtomicBool,
    ) -> Result<Vec<IndexHit>, &'static str> {
        let hwnd = server().ok_or("IPC server not found")?;
        if info(hwnd, 401, 0).ok_or("database status request failed or timed out")? != 1 {
            return Err("database not ready");
        }
        let text = expression(&self.roots, query);
        let sort = if query.text.is_empty() && info(hwnd, 410, 14) == Some(1) {
            14
        } else {
            1
        };
        let mut offset = 0;
        let mut hits = Vec::new();
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("cancelled");
            }
            let data = request(hwnd, &text, offset, PAGE, sort, cancel)?;
            let (total, n) = header(&data, offset, PAGE).ok_or("invalid IPC reply header")?;
            if n == 0 {
                break;
            }
            let mut candidates = Overlay::default();
            for i in 0..n {
                if cancel.load(Ordering::Relaxed) {
                    return Err("cancelled");
                }
                let (path, size, time, attributes) =
                    item(&data, i, n).ok_or("invalid IPC result row")?;
                if attributes == u32::MAX || !self.covers(&path) {
                    continue;
                }
                let entry = Listed {
                    parent: arke_core::journal::LISTED_ROOT,
                    name: path
                        .file_name()
                        .ok_or("missing result name")?
                        .to_string_lossy()
                        .into_owned(),
                    attributes,
                    size: if size == u64::MAX { 0 } else { size },
                    mtime: if time == u64::MAX {
                        0
                    } else {
                        ((time / 10_000_000).saturating_sub(11_644_473_600))
                            .min(u64::from(u32::MAX)) as u32
                    },
                    link: attributes & 0x400 != 0,
                }
                .to_entry();
                candidates.record(path, Some(Seen::of(&entry)));
            }
            hits.extend(candidates.apply(Vec::new(), query, limit, show_hidden));
            offset = offset.checked_add(n).ok_or("IPC result offset overflow")?;
            if offset >= total || hits.len() >= limit {
                break;
            }
        }
        Ok(hits)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugins::IndexSource as _;

    #[test]
    fn bounded_replies_and_local_scope() {
        let mut bytes = vec![0; HEADER + 8];
        assert!(header(&bytes, 0, PAGE).is_none());
        bytes[12..16].copy_from_slice(&FIELDS.to_le_bytes());
        assert_eq!(header(&bytes, 0, 0), Some((0, 0)));
        bytes[24..28].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(item(&bytes, 0, 1).is_none());
        let source = Source {
            roots: vec![r"C:\".into()],
            count: 1,
            rules: BuildRules {
                excluded: vec![r"C:\temp".into()],
                skip_build_dirs: true,
                ..Default::default()
            },
        };
        assert!(source.covers(Path::new(r"C:\work\ok.txt")));
        for bad in [
            r"D:\other",
            r"C:\temp\ignored",
            r"C:\work\..\escape",
            r"C:\work\a:stream",
            r"C:\work\.git\HEAD",
            r"\\server\share\file",
        ] {
            assert!(!source.covers(Path::new(bad)));
        }
    }

    #[test]
    fn only_literal_terms_are_sent_to_everything() {
        let roots = vec![PathBuf::from(r"I:\")];
        let q = Query::parse("report ext:pdf content:omit !old", Default::default());
        assert_eq!(expression(&roots, &q), r#"<"I:\"> ext:pdf "report""#);
        let q = Query::parse("regex:.* | file: >", Default::default());
        assert!(!expression(&roots, &q).contains("regex:"));
    }

    #[test]
    #[ignore = "requires a running Everything indexing the test fixture"]
    fn live_everything_fixture() {
        let path = PathBuf::from(std::env::var_os("DIRWEAVE_TEST_FIXTURE").unwrap());
        let root = path.ancestors().last().unwrap().to_owned();
        let start = Instant::now();
        let source = Source::detect(&[root], BuildRules::default()).unwrap();
        println!("Available: {} items in {:?}", source.count, start.elapsed());
        let text = path.file_stem().unwrap().to_str().unwrap();
        let query = Query {
            names: NameMatch::Exact,
            ..Query::parse(text, Default::default())
        };
        let hits = source
            .search(&query, 1000, false, &AtomicBool::new(false))
            .unwrap();
        assert!(hits.iter().any(|h| h.path == path
            && h.size == path.metadata().unwrap().len()
            && h.modified.is_some()));
        println!("Confirmed test result after {:?}", start.elapsed());
    }
}
