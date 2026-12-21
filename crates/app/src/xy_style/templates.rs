//! Templates are plain text; substituted names and paths never become new tokens.
use super::Style;
use crate::build_info;
use arke_core::path::{split_hidden_extension, validate_file_name};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn expand(mut text: &str, mut value: impl FnMut(&str) -> Option<String>) -> Option<String> {
    if text.trim().is_empty() || text.len() > 2048 || text.contains(char::is_control) {
        return None;
    }
    let mut out = String::new();
    while let Some((literal, rest)) = text.split_once('<') {
        out.push_str(literal);
        let Some((key, tail)) = rest.split_once('>') else {
            out.push('<');
            text = rest;
            break;
        };
        if let Some(v) = value(&key.to_ascii_lowercase()) {
            out.push_str(&v);
        } else {
            out.push_str(&text[literal.len()..text.len() - tail.len()]);
        }
        if out.len() > 32768 {
            return None;
        }
        text = tail;
    }
    out.push_str(text);
    Some(out)
}

fn caption(
    pattern: &str,
    path: Option<&Path>,
    title: bool,
    fields: &[(&str, &str)],
) -> Option<String> {
    let mut branded = false;
    let text = expand(pattern, |key| {
        Some(match key {
            "app" => {
                branded = true;
                build_info::NAME.to_owned()
            }
            "ver" => build_info::DISPLAY_VERSION.to_owned(),
            "path" => path.map(arke_core::path::shown_text).unwrap_or_default(),
            "folder" => path
                .map(|p| {
                    p.file_name().map_or_else(
                        || arke_core::path::shown_text(p),
                        |n| n.to_string_lossy().into_owned(),
                    )
                })
                .unwrap_or_default(),
            "ini" => crate::settings::default_path()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            _ => fields.iter().find(|(k, _)| *k == key)?.1.to_owned(),
        })
    })?;
    ((!title || branded) && !text.trim().is_empty()).then_some(text)
}

pub(crate) fn title(path: &Path) -> Option<String> {
    if !crate::theme::classic() {
        return None;
    }
    caption(super::current().text("title", ""), Some(path), true, &[])
}

pub(crate) fn status(
    path: Option<&Path>,
    info: &str,
    selection: &str,
    drive: Option<&str>,
    items: usize,
    selected: usize,
) -> Option<String> {
    let style = super::current();
    if !style.flag("status_enabled", false) {
        return None;
    }
    caption(
        style.text("status", ""),
        path,
        false,
        &[
            ("info", info),
            ("selection", selection),
            ("drive", drive.unwrap_or_default()),
            ("items", &items.to_string()),
            ("selected", &selected.to_string()),
        ],
    )
}

/// This is only consulted when confirming a command typed into the address bar.
pub(crate) fn interpreter(style: &Style, command: &str) -> Option<PathBuf> {
    if !style.flag("interpreter_enabled", false)
        || !(command.eq_ignore_ascii_case("cmd") || command.eq_ignore_ascii_case("cmd.exe"))
    {
        return None;
    }
    executable(style.text("interpreter", ""))
}

pub(crate) fn executable(raw: &str) -> Option<PathBuf> {
    let exe = raw.trim();
    let [drive, b':', b'\\', ..] = exe.as_bytes() else {
        return None;
    };
    if !drive.is_ascii_alphabetic()
        || !exe.to_ascii_lowercase().ends_with(".exe")
        || exe[3..]
            .split('\\')
            .any(|part| validate_file_name(part).is_err())
    {
        return None;
    }
    Some(PathBuf::from(exe))
}

fn date(mut pattern: &str, local: i64) -> String {
    let (y, m, d) = arke_core::time::civil_from_days(local.div_euclid(86400));
    let seconds = local.rem_euclid(86400);
    let mut out = String::new();
    while !pattern.is_empty() {
        let part = [
            ("yyyy", y),
            ("yy", y.rem_euclid(100)),
            ("mm", m),
            ("dd", d),
            ("hh", seconds / 3600),
            ("nn", seconds / 60 % 60),
            ("ss", seconds % 60),
        ]
        .into_iter()
        .find(|(token, _)| pattern.starts_with(token));
        if let Some((token, number)) = part {
            out.push_str(&format!("{number:0width$}", width = token.len()));
            pattern = &pattern[token.len()..];
        } else if let Some(ch) = pattern.chars().next() {
            out.push(ch);
            pattern = &pattern[ch.len_utf8()..];
        }
    }
    out
}

fn date_token(key: &str, local: i64) -> Option<String> {
    if key == "date" {
        return Some(date("yyyymmdd", local));
    }
    Some(date(key.strip_prefix("date ")?, local))
}

fn local_now() -> i64 {
    let clock = crate::platform::sys::clock();
    clock.now + clock.utc_offset
}

fn counter(pattern: &str) -> Option<(usize, usize, u32, Option<u8>)> {
    let bytes = pattern.as_bytes();
    if let Some(end) = bytes.iter().rposition(u8::is_ascii_digit).map(|i| i + 1) {
        let start = bytes[..end]
            .iter()
            .rposition(|b| !b.is_ascii_digit())
            .map_or(0, |i| i + 1);
        return Some((start, end, pattern[start..end].parse().ok()?, None));
    }
    let i = bytes
        .iter()
        .enumerate()
        .rfind(|(i, b)| {
            b.is_ascii_alphabetic()
                && (*i == 0 || !bytes[*i - 1].is_ascii_alphabetic())
                && !bytes.get(*i + 1).is_some_and(u8::is_ascii_alphabetic)
        })?
        .0;
    let base = if bytes[i].is_ascii_uppercase() {
        b'A'
    } else {
        b'a'
    };
    Some((i, i + 1, u32::from(bytes[i] - base) + 1, Some(base)))
}

fn letters(mut n: u32, base: u8) -> String {
    let mut text = String::new();
    while n > 0 {
        n -= 1;
        text.insert(0, char::from(base + (n % 26) as u8));
        n /= 26;
    }
    text
}

fn numbered(pattern: &str, name: &str, is_dir: bool, taken: &HashSet<String>) -> Option<String> {
    numbered_with_limit(pattern, name, is_dir, taken, None)
}

fn numbered_with_limit(
    pattern: &str,
    name: &str,
    is_dir: bool,
    taken: &HashSet<String>,
    staged: Option<(&HashSet<String>, usize)>,
) -> Option<String> {
    if pattern.is_empty() || pattern.len() > 255 || pattern.matches('*').count() > 1 {
        return None;
    }
    let (stem, extension) = if is_dir {
        (name, "")
    } else {
        split_hidden_extension(name)
    };
    let (start, end, first, alpha) = counter(pattern)?;
    let count = taken.len() + staged.map_or(0, |(siblings, _)| siblings.len());
    for offset in 0..=count.min(100_000) {
        let index = first.checked_add(offset as u32)?;
        let number = match alpha {
            Some(base) => letters(index, base),
            None => format!("{index:0width$}", width = end - start),
        };
        let affix = format!("{}{}{}", &pattern[..start], number, &pattern[end..]);
        let stem = if let Some((_, max)) = staged {
            let suffix = affix.encode_utf16().count() - usize::from(affix.contains('*'));
            let room = max.checked_sub(suffix + extension.encode_utf16().count())?;
            let mut used = 0;
            let n = stem
                .chars()
                .take_while(|ch| {
                    used += ch.len_utf16();
                    used <= room
                })
                .map(char::len_utf8)
                .sum::<usize>();
            if n == 0 {
                return None;
            }
            &stem[..n]
        } else {
            stem
        };
        let mut next = if affix.contains('*') {
            affix.replace('*', stem)
        } else {
            format!("{stem}{affix}")
        };
        next.push_str(extension);
        validate_file_name(&next).ok()?;
        let key = next.to_lowercase();
        if !taken.contains(&key)
            && !staged.is_some_and(|(siblings, _)| siblings.contains(&key))
            && !next.eq_ignore_ascii_case(name)
        {
            return Some(next);
        }
    }
    None
}

pub(crate) fn collision(
    style: &Style,
    name: &str,
    is_dir: bool,
    copy: bool,
    taken: &HashSet<String>,
) -> Option<String> {
    let increment = style.text("increment", "");
    let pattern = if copy {
        style.text("increment_copy", increment)
    } else {
        increment
    };
    if pattern.to_ascii_lowercase().contains("<date") {
        let now = local_now();
        let affix = expand(pattern, |key| date_token(key, now))?;
        let (stem, ext) = if is_dir {
            (name, "")
        } else {
            split_hidden_extension(name)
        };
        let mut dated = if affix.contains('*') {
            affix.replace('*', stem)
        } else {
            format!("{stem}{affix}")
        };
        dated.push_str(ext);
        validate_file_name(&dated).ok()?;
        if !taken.contains(&dated.to_lowercase()) && !dated.eq_ignore_ascii_case(name) {
            return Some(dated);
        }
        return numbered(style.text("increment", "-01"), &dated, is_dir, taken);
    }
    numbered(pattern, name, is_dir, taken)
}

#[cfg(any(windows, test))]
fn mail_headers(raw: &[u8]) -> (String, String, String) {
    let mut fields = [String::new(), String::new(), String::new()];
    let mut last: Option<usize> = None;
    for line in String::from_utf8_lossy(raw)
        .lines()
        .take_while(|line| !line.is_empty())
    {
        if line.starts_with([' ', '\t']) {
            if let Some(i) = last {
                fields[i].push(' ');
                fields[i].push_str(line.trim());
            }
            continue;
        }
        last = None;
        if let Some((key, value)) = line.split_once(':')
            && let Some(i) = ["from", "to", "subject"]
                .iter()
                .position(|k| key.eq_ignore_ascii_case(k))
            && fields[i].is_empty()
        {
            fields[i].push_str(value.trim());
            last = Some(i);
        }
    }
    let [from, to, subject] = fields;
    (from, to, subject)
}

#[cfg(any(windows, test))]
fn message_limit(style: &Style) -> usize {
    match style.number("drop_max", 0) {
        n @ 1..=255 => n as usize,
        _ => 255,
    }
}

#[cfg(any(windows, test))]
fn message_name(
    style: &Style,
    original: &str,
    fields: &(String, String, String),
    local: i64,
) -> Option<String> {
    let (stem, ext) = split_hidden_extension(original);
    let (from, to, subject) = fields;
    let pattern = style.text(
        "drop_name",
        "<from>_<to>_<subject>_<date yyyy-mm-dd_hh-nn-ss>",
    );
    let text = expand(pattern, |key| match key {
        "from" => Some(from.clone()),
        "to" => Some(to.clone()),
        "subject" => Some(if subject.is_empty() {
            stem.to_owned()
        } else {
            subject.clone()
        }),
        _ => date_token(key, local),
    })?;
    let invalid = |ch: char| {
        ch.is_control() || matches!(ch, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
    };
    let replacement = style
        .text("drop_replace", "")
        .chars()
        .next()
        .filter(|ch| !invalid(*ch));
    let mut left = message_limit(style).checked_sub(ext.len())?;
    let mut name = String::new();
    for c in text.trim_matches(['_', ' ', '.']).chars() {
        let Some(c) = (if invalid(c) { replacement } else { Some(c) }) else {
            continue;
        };
        if c.len_utf16() > left {
            break;
        }
        left -= c.len_utf16();
        name.push(c);
    }
    let name = name.trim_end_matches([' ', '.']);
    if name.is_empty() {
        return None;
    }
    let name = format!("{name}{ext}");
    validate_file_name(&name).ok()?;
    Some(name)
}

#[cfg(windows)]
pub(crate) fn name_messages(
    stage: &Path,
    paths: &mut [PathBuf],
    dest: &Path,
    fs: &dyn arke_core::Fs,
    cancel: &std::sync::atomic::AtomicBool,
) {
    use crate::platform::VirtualDrop;
    use std::io::Read as _;
    use std::sync::atomic::Ordering;
    let style = super::current();
    let increment = style.flag("drop_increment", false);
    if !["drop_name", "drop_replace", "drop_max"]
        .iter()
        .any(|k| style.values.contains_key(*k))
        && !increment
    {
        return;
    }
    let mut taken: Option<HashSet<String>> = None;
    let mut staged: HashSet<String> = paths
        .iter()
        .filter_map(|p| p.file_name())
        .map(|n| n.to_string_lossy().to_lowercase())
        .collect();
    let clock = crate::platform::sys::clock();
    for path in paths {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        if path.parent() != Some(stage) {
            continue;
        }
        let Some(original) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        let ext = split_hidden_extension(original).1;
        if !ext.eq_ignore_ascii_case(".msg") && !ext.eq_ignore_ascii_case(".eml") {
            continue;
        }
        let Ok(meta) = path.symlink_metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let fields = if ext.eq_ignore_ascii_case(".msg") {
            VirtualDrop::message_fields(path).unwrap_or_default()
        } else {
            let mut buf = Vec::new();
            if let Ok(file) = std::fs::File::open(&*path) {
                let _ = file.take(65536).read_to_end(&mut buf);
            }
            mail_headers(&buf)
        };
        let stamp = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
            .map_or(clock.now, |d| d.as_secs() as i64)
            + clock.utc_offset;
        let Some(mut name) = message_name(&style, original, &fields, stamp) else {
            continue;
        };
        if increment {
            let names = taken.get_or_insert_with(|| {
                fs.read_dir(dest)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .take_while(|_| !cancel.load(Ordering::Relaxed))
                    .map(|e| e.name.to_lowercase())
                    .collect()
            });
            let key = name.to_lowercase();
            if key == original.to_lowercase() && !names.contains(&key) {
                continue;
            }
            if names.contains(&key) || staged.contains(&key) {
                let Some(next) = numbered_with_limit(
                    style.text("increment", "-01"),
                    &name,
                    false,
                    names,
                    Some((&staged, message_limit(&style))),
                ) else {
                    continue;
                };
                name = next;
            }
        }
        if let Some(target) = VirtualDrop::rename_staged(path, &name) {
            staged.remove(&original.to_lowercase());
            staged.insert(name.to_lowercase());
            *path = target;
        }
    }
}

pub(crate) fn new_name(stem: &str, ext: Option<&str>, taken: &HashSet<String>) -> String {
    let name = ext.map_or_else(|| stem.to_owned(), |ext| format!("{stem}.{ext}"));
    if !taken.contains(&name.to_lowercase()) {
        return name;
    }
    collision(&super::current(), &name, ext.is_none(), false, taken).unwrap_or_else(|| match ext {
        Some(ext) => arke_core::path::unique_file_name(stem, ext, |n| taken.contains(n)),
        None => arke_core::path::unique_name(stem, |n| taken.contains(n)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_requires_an_explicit_app_token_and_does_not_reparse_values() {
        let fields = [("selection", "<app>"), ("selected", "7")];
        assert!(caption("<selection>", None, true, &fields).is_none());
        assert_eq!(
            caption("<selection> (<selected>) <other>", None, false, &fields).as_deref(),
            Some("<app> (7) <other>")
        );
        assert_eq!(
            caption("<folder> - <app>", Some(Path::new("home/work")), true, &[]),
            Some(format!("work - {}", build_info::NAME))
        );
        assert!(caption("<app>\n<path>", None, true, &[]).is_none());
    }

    #[test]
    fn counters_keep_the_extension_and_skip_reserved_names() {
        let taken = HashSet::from(["a.tar-01.gz".to_string(), "a.tar-02.gz".to_string()]);
        assert_eq!(
            numbered("-01", "A.tar.gz", false, &taken).as_deref(),
            Some("A.tar-03.gz")
        );
        assert_eq!(
            numbered("_000", "v1.2", true, &taken).as_deref(),
            Some("v1.2_000")
        );
        assert_eq!(
            numbered("copy *-01", ".gitignore", false, &taken).as_deref(),
            Some("copy .gitignore-01")
        );
        assert_eq!(
            numbered(" (b)", "a.txt", false, &taken).as_deref(),
            Some("a (b).txt")
        );
        assert_eq!(letters(27, b'A'), "AA");
        for invalid in ["../*-01", "foo\\*-1", "*?01", "-01.", "", "copy"] {
            assert!(numbered(invalid, "folder", true, &taken).is_none());
        }
        assert_eq!(collision(&Style::default(), "a", false, true, &taken), None);
    }

    #[test]
    fn mail_names_use_headers_only_and_obey_the_utf16_limit() {
        let headers =
            mail_headers(b"From: A\r\nTo: B\r\nSubject: C:\r\n D\r\n\r\nSubject: ignored");
        let mut style = Style::default();
        style.values.insert("drop_replace".into(), "-".into());
        assert_eq!(
            message_name(&style, "old.eml", &headers, 3661).as_deref(),
            Some("A_B_C- D_1970-01-01_01-01-01.eml")
        );
        style.values.insert("drop_max".into(), "8".into());
        style.values.insert("drop_name".into(), "<subject>".into());
        let fields = (String::new(), String::new(), "abc🦀def".to_owned());
        assert_eq!(
            message_name(&style, "old.MSG", &fields, 0).as_deref(),
            Some("abc.MSG")
        );
        let taken = HashSet::from(["a-01.msg".to_owned()]);
        let staged = HashSet::from(["a-02.msg".to_owned()]);
        assert_eq!(
            numbered_with_limit("-01", "abcd.msg", false, &taken, Some((&staged, 8))).as_deref(),
            Some("a-03.msg")
        );
        assert_eq!(date("yyyymmdd", -1), "19691231");
    }

    #[test]
    fn interpreter_is_a_local_executable_for_bare_cmd_only() {
        let mut style = Style::default();
        let exe = r"C:\Local Tools\prompt.exe";
        style.values.insert("interpreter".into(), exe.into());
        assert!(interpreter(&style, "cmd").is_none());
        style
            .values
            .insert("interpreter_enabled".into(), "true".into());
        assert_eq!(interpreter(&style, "CMD.EXE"), Some(PathBuf::from(exe)));
        assert!(interpreter(&style, "cmd /c echo").is_none());
        for invalid in [
            r"cmd.exe",
            r"C:foo.exe",
            r"C:\..\foo.exe",
            r"\\share\f.exe",
            r"C:\foo.bat",
            r"C:\foo.exe /c test.exe",
            r#"C:\x.exe" "a.exe"#,
            r"C:\test:stream.exe",
            "C:\\x\0.exe",
        ] {
            assert!(executable(invalid).is_none(), "{invalid}");
        }
        style.local_tools_from(None);
        assert!(interpreter(&style, "cmd").is_none());
    }

    #[cfg(windows)]
    #[test]
    fn staged_names_cannot_escape_or_overwrite_another_message() {
        use crate::platform::VirtualDrop;
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.msg");
        let b = dir.path().join("b.msg");
        std::fs::write(&a, b"one").unwrap();
        std::fs::write(&b, b"two").unwrap();
        assert_eq!(VirtualDrop::rename_staged(&a, "b.msg"), None);
        assert_eq!(VirtualDrop::rename_staged(&a, r"..\b.msg"), None);
        assert_eq!(std::fs::read(&b).unwrap(), b"two");
        let renamed = VirtualDrop::rename_staged(&a, "c.msg").unwrap();
        assert_eq!(std::fs::read(renamed).unwrap(), b"one");
    }
}
