//! Bounded, read-only comparison for two local UTF-8 files. Runs on the comparison thread.
use super::*;
use crate::plugins::Problem;
use std::{io::Read, path::Path};
use windows::Win32::UI::Controls::{self as ctl, LVCOLUMNW, LVITEMW};
use windows::core::PWSTR;

pub(super) const LIST: usize = 80;
const LIMIT: usize = 1024 * 1024;
const MAX_LINES: usize = 4000;
const MAX_COLUMNS: usize = 220;
#[derive(Debug, PartialEq)]
struct Row(Option<usize>, Option<usize>, bool);

fn lines(path: &Path) -> Result<String, Problem> {
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take((LIMIT + 1) as u64).read_to_end(&mut data))
        .map_err(|_| Problem::Missing)?;
    if data.len() > LIMIT || data.contains(&0) {
        return Err(Problem::Unsupported);
    }
    let text = String::from_utf8(data).map_err(|_| Problem::Unsupported)?;
    if text.split_inclusive('\n').count() > MAX_LINES
        || text
            .split_inclusive('\n')
            .any(|s| s.encode_utf16().count() > MAX_COLUMNS)
    {
        return Err(Problem::Unsupported);
    }
    Ok(text)
}

fn align(a: &[&str], b: &[&str]) -> Vec<Row> {
    // Intern exact lines first so repeated long prefixes cannot amplify the DP bound.
    let mut pool = std::collections::HashMap::new();
    let mut intern = |s| {
        let next = pool.len();
        *pool.entry(s).or_insert(next)
    };
    let a: Vec<_> = a.iter().map(|s| intern(*s)).collect();
    let b: Vec<_> = b.iter().map(|s| intern(*s)).collect();
    let w = b.len() + 1;
    let mut lcs = vec![0u16; (a.len() + 1) * w];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            let pos = i * w + j;
            lcs[pos] = if a[i] == b[j] {
                1 + lcs[pos + w + 1]
            } else {
                lcs[pos + 1].max(lcs[pos + w])
            };
        }
    }
    let (mut i, mut j) = (0, 0);
    let mut rows = Vec::new();
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            rows.push(Row(Some(i), Some(j), false));
            i += 1;
            j += 1;
            continue;
        }
        let (left, right) = (i, j);
        while (i < a.len() || j < b.len()) && (i == a.len() || j == b.len() || a[i] != b[j]) {
            if j == b.len() || i < a.len() && lcs[(i + 1) * w + j] >= lcs[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
        for k in 0..(i - left).max(j - right) {
            rows.push(Row(
                (left + k < i).then_some(left + k),
                (right + k < j).then_some(right + k),
                true,
            ));
        }
    }
    rows
}
fn cell(lines: &[&str], n: Option<usize>) -> String {
    n.map_or_else(String::new, |i| {
        let s = lines[i];
        let (body, end) = if let Some(v) = s.strip_suffix("\r\n") {
            (v, "CRLF")
        } else if let Some(v) = s.strip_suffix('\n') {
            (v, "LF")
        } else {
            (s, "EOF")
        };
        format!(
            "{:>4}   {}   [{}]",
            i + 1,
            body.replace('\t', "→   ").replace('\r', "␍"),
            end
        )
    })
}

fn headers<'a>(left: &'a Path, right: &'a Path) -> [&'a Path; 2] {
    let common = left.ancestors().skip(1).find(|p| right.starts_with(p));
    [left, right].map(|path| {
        common
            .and_then(|base| path.strip_prefix(base).ok())
            .unwrap_or(path)
    })
}

pub(crate) fn show(left: &Path, right: &Path) -> Result<(), Problem> {
    let a = lines(left)?;
    let b = lines(right)?;
    let a: Vec<_> = a.split_inclusive('\n').collect();
    let b: Vec<_> = b.split_inclusive('\n').collect();
    let rows = align(&a, &b);
    let changes: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(i, r)| r.2.then_some(i))
        .collect();
    let tr = labels(rust_i18n::locale().starts_with("zh"));
    let title = format!("{} - DirWeave", tr["diff_title"]);
    // SAFETY: the list and all its child controls belong to this thread for the whole loop.
    unsafe {
        let _ = ctl::InitCommonControlsEx(&ctl::INITCOMMONCONTROLSEX {
            dwSize: size_of::<ctl::INITCOMMONCONTROLSEX>() as u32,
            dwICC: ctl::ICC_LISTVIEW_CLASSES,
        });
        let h = root(HWND::default(), &title, w!("DirWeaveTextDiff"), [1020, 620])
            .ok_or(Problem::Launch)?;
        let mut font = fonts(dpi_of(h));
        let list = child(
            h,
            LIST,
            ctl::WC_LISTVIEWW,
            "",
            WS_BORDER
                | WS_TABSTOP
                | WINDOW_STYLE(
                    ctl::LVS_REPORT
                        | ctl::LVS_SINGLESEL
                        | ctl::LVS_SHOWSELALWAYS
                        | ctl::LVS_NOSORTHEADER,
                ),
            Default::default(),
            font[0].0,
        );
        let prev = child(
            h,
            81,
            w!("BUTTON"),
            tr["diff_prev"],
            WS_TABSTOP,
            Default::default(),
            font[0].0,
        );
        let next = child(
            h,
            82,
            w!("BUTTON"),
            tr["diff_next"],
            WS_TABSTOP,
            Default::default(),
            font[0].0,
        );
        let summary = child(
            h,
            83,
            w!("STATIC"),
            &format!(
                "{} {}    ·    {}",
                tr["diff_count"],
                changes.len(),
                tr["diff_hint"]
            ),
            WINDOW_STYLE(0x80),
            Default::default(),
            font[0].0,
        );
        let size = || {
            let (w, height) = client(h);
            let px = |n| scale(dpi_of(h), n);
            place(summary, [px(12), px(12), w - px(245), px(24)]);
            place(prev, [w - px(224), px(7), px(103), px(25)]);
            place(next, [w - px(113), px(7), px(103), px(25)]);
            place(list, [px(10), px(40), w - px(20), height - px(51)]);
            let width = (w - px(85)) / 2;
            for i in [1, 2] {
                send(list, ctl::LVM_SETCOLUMNWIDTH, i, width as isize);
            }
        };
        send(
            list,
            ctl::LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (ctl::LVS_EX_FULLROWSELECT
                | ctl::LVS_EX_DOUBLEBUFFER
                | ctl::LVS_EX_LABELTIP
                | ctl::LVS_EX_GRIDLINES) as isize,
        );
        let [left_label, right_label] = headers(left, right);
        for (j, path) in [
            String::from("±"),
            left_label.display().to_string(),
            right_label.display().to_string(),
        ]
        .into_iter()
        .enumerate()
        {
            let mut title = wide(path);
            let col = LVCOLUMNW {
                mask: ctl::LVCF_TEXT | ctl::LVCF_WIDTH,
                cx: scale(dpi_of(h), 37),
                pszText: PWSTR(title.as_mut_ptr()),
                ..Default::default()
            };
            send(list, ctl::LVM_INSERTCOLUMNW, j, &raw const col as isize);
        }
        size();
        for (i, Row(l, r, changed)) in rows.iter().enumerate() {
            let (mark, background) = match (l, r, changed) {
                (None, _, _) => ("+", 0xe1f4e2),
                (_, None, _) => ("−", 0xffe6e3),
                (_, _, true) => ("≠", 0xfff1c2),
                _ => ("", 0),
            };
            for (j, s) in [mark.to_owned(), cell(&a, *l), cell(&b, *r)]
                .into_iter()
                .enumerate()
            {
                let mut label = wide(s);
                let item = LVITEMW {
                    mask: if j == 0 {
                        ctl::LVIF_TEXT | ctl::LVIF_PARAM
                    } else {
                        ctl::LVIF_TEXT
                    },
                    lParam: windows::Win32::Foundation::LPARAM(background),
                    iItem: i as i32,
                    iSubItem: j as i32,
                    pszText: PWSTR(label.as_mut_ptr()),
                    ..Default::default()
                };
                send(
                    list,
                    if j == 0 {
                        ctl::LVM_INSERTITEMW
                    } else {
                        ctl::LVM_SETITEMTEXTW
                    },
                    i,
                    &raw const item as isize,
                );
            }
        }
        let _ = ShowWindow(h, SW_SHOW);
        focus(list);
        for button in [prev, next] {
            let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                button,
                !changes.is_empty(),
            );
        }
        let select_row = |i: usize| {
            let both = ctl::LIST_VIEW_ITEM_STATE_FLAGS(ctl::LVIS_FOCUSED.0 | ctl::LVIS_SELECTED.0);
            let item = LVITEMW {
                state: both,
                stateMask: both,
                ..Default::default()
            };
            send(list, ctl::LVM_SETITEMSTATE, i, &raw const item as isize);
            send(list, ctl::LVM_ENSUREVISIBLE, i, 0);
        };
        if let Some(&first) = changes.first() {
            select_row(first);
        }
        let mut msg = MSG::default();
        while GetMessageW(&raw mut msg, None, 0, 0).0 > 0 {
            if msg.message == WM_KEYDOWN && msg.wParam.0 == VK_ESCAPE.0 as usize {
                destroy(h);
                continue;
            }
            if msg.hwnd == h && msg.message == DPI {
                let old = std::mem::replace(&mut font, fonts(dpi_of(h)));
                for handle in [list, prev, next, summary] {
                    set_font(handle, font[0].0);
                }
                drop(old);
                size();
                continue;
            }
            if msg.hwnd == h && msg.message == RESIZE {
                size();
                continue;
            }
            if msg.hwnd == h
                && msg.message == EVENT
                && matches!(msg.wParam.0, 81 | 82)
                && !changes.is_empty()
            {
                let current = send(
                    list,
                    ctl::LVM_GETNEXTITEM,
                    usize::MAX,
                    ctl::LVNI_SELECTED as isize,
                ) as usize;
                let i = if msg.wParam.0 == 81 {
                    changes
                        .iter()
                        .rev()
                        .find(|&&i| i < current)
                        .unwrap_or(&changes[changes.len() - 1])
                } else {
                    changes
                        .iter()
                        .find(|&&i| i > current)
                        .unwrap_or(&changes[0])
                };
                select_row(*i);
                continue;
            }
            if !IsDialogMessageW(h, &raw const msg).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn headers_keep_distinguishing_components_and_filename() {
        assert_eq!(
            headers(Path::new("base/left/file"), Path::new("base/right/file")),
            [Path::new("left/file"), Path::new("right/file")]
        );
        assert_eq!(
            headers(Path::new("base/one"), Path::new("base/two")),
            [Path::new("one"), Path::new("two")]
        );
    }
    #[test]
    fn align_insert_remove_replace_and_trailing_newline() {
        assert_eq!(
            align(&["a", "b", "c"], &["a", "x", "y", "c"]),
            [
                Row(Some(0), Some(0), false),
                Row(Some(1), Some(1), true),
                Row(None, Some(2), true),
                Row(Some(2), Some(3), false)
            ]
        );
        assert_eq!(align(&["a"], &[]), [Row(Some(0), None, true)]);
        assert!(align(&[], &[]).is_empty());
        assert_eq!(
            align(&["a", "a"], &["a", "a"]),
            [Row(Some(0), Some(0), false), Row(Some(1), Some(1), false)]
        );
        assert!(align(&["foo\r\n"], &["foo\n"])[0].2);
        assert!(align(&["foo\n"], &["foo"])[0].2);
    }
    #[test]
    fn native_text_rejects_binary_and_oversized_input() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("test");
        for bytes in [
            vec![0],
            vec![255],
            vec![b'a'; LIMIT + 1],
            vec![b'\n'; MAX_LINES + 1],
            "😀".repeat(MAX_COLUMNS / 2 + 1).into_bytes(),
        ] {
            std::fs::write(&p, bytes).unwrap();
            assert_eq!(lines(&p), Err(Problem::Unsupported));
        }
    }
}
