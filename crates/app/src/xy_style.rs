//! Window-independent colors and styles. The editor works on a draft; rendering only
//! reads the last applied immutable settings, including precompiled name filters.
pub(crate) mod fonts;
pub(crate) mod list;
#[cfg(windows)]
pub(crate) mod schema;
pub(crate) mod templates;

use crate::settings::Settings;
use arke_core::wildcard::Wildcard;
use gpui::{Hsla, rgb};
use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Rule {
    pub(crate) enabled: bool,
    pub(crate) pattern: String,
    pub(crate) foreground: Option<u32>,
    pub(crate) background: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(crate) struct Style {
    pub(crate) values: BTreeMap<String, String>,
    pub(crate) rules: Vec<Rule>,
}

impl Default for Style {
    fn default() -> Self {
        let rules = [
            ("len:>=260 //overlong filenames", 0xffffff, Some(0xdb4437)),
            ("attr:junction", 0xff00ff, None),
            ("attr:system", 0xff0000, Some(0xffff80)),
            ("attr:encrypted", 0x008000, None),
            ("attr:compressed", 0x0000ff, None),
            (
                "ageM: <= 30 n //modified in the last 30 mins",
                0xffff80,
                Some(0x5c9e1b),
            ),
            ("ageM: d //modified today", 0xffffff, Some(0x74c622)),
            ("attr:d", 0x708090, None),
            ("size:0", 0x106fcd, Some(0xdce6f5)),
            ("*.exe;*.bat", 0xd24257, None),
            ("*.htm;*.html;*.php", 0x4287d2, None),
            ("*.txt;*.ini", 0x38a050, None),
            ("*.png;*.jpg;*.gif;*.bmp", 0x933968, None),
            ("*.zip;*.rar", 0xcc6600, None),
            ("*.dll;*.ocx", 0x7800f0, None),
            ("*.mp3;*.wav", 0xff8000, None),
        ]
        .into_iter()
        .map(|(s, fg, bg)| Rule {
            enabled: s != "attr:d",
            pattern: s.into(),
            foreground: Some(fg),
            background: bg,
        })
        .collect();
        Self {
            values: BTreeMap::new(),
            rules,
        }
    }
}

pub(crate) fn windows_icons() -> bool {
    cfg!(windows) && crate::theme::classic() && current().flag("windows_icons", true)
}

impl Style {
    pub(crate) fn text<'a>(&'a self, key: &str, default: &'a str) -> &'a str {
        self.values.get(key).map_or(default, String::as_str)
    }
    pub(crate) fn flag(&self, key: &str, default: bool) -> bool {
        match self.text(key, "") {
            "1" | "true" => true,
            "0" | "false" => false,
            _ => default,
        }
    }
    pub(crate) fn number(&self, key: &str, default: i32) -> i32 {
        self.text(key, "").parse().unwrap_or(default)
    }
    pub(crate) fn rgb(&self, key: &str, default: u32) -> u32 {
        self.color(key).unwrap_or(default)
    }
    pub(crate) fn color(&self, key: &str) -> Option<u32> {
        let s = self.values.get(key)?.trim().trim_start_matches('#');
        (s.len() == 6)
            .then(|| u32::from_str_radix(s, 16).ok())
            .flatten()
    }
    pub(crate) fn local_tools_from(&mut self, local: Option<&Self>) {
        self.values
            .retain(|key, _| !key.starts_with("tag:") && !key.starts_with("cfg_"));
        if let Some(local) = local {
            self.values.extend(
                local
                    .values
                    .iter()
                    .filter(|(k, _)| k.starts_with("tag:"))
                    .map(|(k, v)| (k.clone(), v.clone())),
            );
        }
        for k in ["interpreter", "interpreter_enabled"] {
            self.values.remove(k);
            if let Some(v) = local.and_then(|s| s.values.get(k)) {
                self.values.insert(k.into(), v.clone());
            }
        }
    }
}

pub(crate) fn tag_key(path: &std::path::Path) -> Option<String> {
    let s = path.to_str()?;
    (path.is_absolute() && !arke_core::site::off_disk(path))
        .then(|| format!("tag:{}", s.to_lowercase()))
}

pub(crate) fn tag_for(folder: &std::path::Path, name: &str) -> Option<String> {
    let active = ACTIVE.read();
    if !active.show_tags {
        return None;
    }
    let key = tag_key(&folder.join(name))?;
    active
        .style
        .values
        .get(&key)
        .filter(|s| !s.is_empty())
        .cloned()
}

fn age_slot(rule: &Rule) -> Option<usize> {
    age_slot_pattern(&rule.pattern)
}

fn age_slot_pattern(pattern: &str) -> Option<usize> {
    match pattern.split("//").next()?.trim() {
        "ageM: <= 30 n" => Some(0),
        "ageM: d" => Some(1),
        _ => None,
    }
}

fn recolor(style: &mut Style, palette: crate::settings::AgePalette) {
    for rule in &mut style.rules {
        if let Some(i) = age_slot(rule) {
            rule.background = Some(palette.0[i]);
            rule.foreground = Some(palette.ink(i));
        }
    }
}

pub(crate) fn sync_quick(s: &mut Settings, before: &Settings) {
    if !Arc::ptr_eq(&s.xy_style, &before.xy_style) {
        return;
    }
    if s.classic_age_palette != before.classic_age_palette
        && s.xy_style.rules != Style::default().rules
    {
        recolor(Arc::make_mut(&mut s.xy_style), s.classic_age_palette);
    }
    if s.classic_colors != before.classic_colors
        && s.classic_colors != crate::settings::FileColors::Off
        && !s.xy_style.flag("filters_enabled", true)
    {
        Arc::make_mut(&mut s.xy_style)
            .values
            .remove("filters_enabled");
    }
}

#[cfg(windows)]
pub(crate) fn draft(s: &Settings) -> Style {
    let mut style = (*s.xy_style).clone();
    if style.rules == Style::default().rules {
        recolor(&mut style, s.classic_age_palette);
    }
    if s.classic_colors == crate::settings::FileColors::Off {
        style.values.insert("filters_enabled".into(), "0".into());
    }
    style
}

#[cfg(windows)]
pub(crate) fn accept(s: &mut Settings, style: Style) {
    let original = draft(s);
    if style == original {
        return;
    }
    if !style.flag("filters_enabled", true) {
        s.classic_colors = crate::settings::FileColors::Off;
    } else if style.rules != original.rules || s.classic_colors == crate::settings::FileColors::Off
    {
        s.classic_colors = crate::settings::FileColors::Modified;
    }
    for rule in &style.rules {
        if let (Some(i), Some(bg)) = (age_slot(rule), rule.background) {
            s.classic_age_palette.0[i] = bg;
        }
    }
    s.xy_style = Arc::new(style);
}

struct Active {
    style: Arc<Style>,
    filters: Vec<(Matcher, Option<u32>, Option<u32>)>,
    custom: bool,
    show_tags: bool,
    mode: crate::settings::FileColors,
    palette: crate::settings::AgePalette,
}

impl Active {
    fn new(style: Arc<Style>) -> Self {
        let custom = style.rules != Style::default().rules
            || !style.flag("filters_enabled", true)
            || !style.flag("filters_list", true)
            || style.number("age_hours", 0) > 0
            || style.color("tree_fg").is_some()
            || style.color("tree_bg").is_some();
        let filters = style
            .rules
            .iter()
            .filter(|r| r.enabled)
            .map(|r| {
                (
                    Matcher::parse(&r.pattern, style.flag("ignore_accents", true)),
                    r.foreground,
                    r.background,
                )
            })
            .collect();
        Self {
            show_tags: style.flag("show_tags", true)
                && style.values.keys().any(|key| key.starts_with("tag:")),
            style,
            filters,
            custom,
            mode: crate::settings::FileColors::Modified,
            palette: crate::settings::AgePalette::GREEN,
        }
    }
}

static ACTIVE: LazyLock<RwLock<Active>> =
    LazyLock::new(|| RwLock::new(Active::new(Arc::default())));

pub(crate) fn current() -> Arc<Style> {
    Arc::clone(&ACTIVE.read().style)
}
pub(crate) fn custom_filters() -> bool {
    ACTIVE.read().custom
}

pub(crate) fn apply(settings: &Settings) -> bool {
    let style = &settings.xy_style;
    {
        let old = ACTIVE.read();
        if Arc::ptr_eq(&old.style, style)
            && old.mode == settings.classic_colors
            && old.palette == settings.classic_age_palette
        {
            return false;
        }
    }
    crate::theme::set_dark_levels(
        style.number("darkness", 25),
        style.number("contrast", 15),
        style.number("tint", 0),
        style.flag("adaptive", true),
    );
    list::set_spacing(style);
    fonts::apply(style);
    let mut active = Active::new(Arc::clone(style));
    active.mode = settings.classic_colors;
    active.palette = settings.classic_age_palette;
    if style.rules == Style::default().rules {
        for ((_, fg, bg), rule) in active
            .filters
            .iter_mut()
            .zip(style.rules.iter().filter(|r| r.enabled))
        {
            if let Some(i) = age_slot(rule) {
                *fg = Some(active.palette.ink(i));
                *bg = Some(active.palette.0[i]);
            }
        }
    }
    *ACTIVE.write() = active;
    true
}

#[derive(Clone, Copy)]
enum Compare {
    Less,
    AtMost,
    Equal,
    AtLeast,
    Greater,
}
impl Compare {
    fn parse(s: &str) -> Option<(Self, u64)> {
        let s = s.trim();
        let op = if s.starts_with("<=") {
            Self::AtMost
        } else if s.starts_with(">=") {
            Self::AtLeast
        } else if s.starts_with('>') {
            Self::Greater
        } else if s.starts_with('<') {
            Self::Less
        } else {
            Self::Equal
        };
        Some((
            op,
            s.trim_start_matches(['>', '<', '=']).trim().parse().ok()?,
        ))
    }
    fn test(self, a: u64, b: u64) -> bool {
        match self {
            Self::Less => a < b,
            Self::AtMost => a <= b,
            Self::Equal => a == b,
            Self::AtLeast => a >= b,
            Self::Greater => a > b,
        }
    }
}

enum Matcher {
    Name(Vec<Wildcard>, bool),
    Attribute(u32),
    Length(Compare, u64),
    Size(Compare, u64),
    Today(bool),
    RecentToday,
    Age(bool, Compare, u64),
    Date(bool, String),
    Never,
}

fn fold(s: &str) -> String {
    s.chars()
        .map(|c| match c.to_ascii_lowercase() {
            'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ç' => 'c',
            'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' => 'i',
            'ñ' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            c => c,
        })
        .collect()
}

impl Matcher {
    fn parse(pattern: &str, ignore: bool) -> Self {
        let raw = pattern
            .split("//")
            .next()
            .unwrap_or_default()
            .trim()
            .to_lowercase();
        let (kind, value) = raw.split_once(':').unwrap_or(("name", &raw));
        let s = value.trim();
        if s.is_empty() {
            return Self::Never;
        }
        match kind.trim() {
            "name" => Self::Name(
                s.split(';')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| {
                        if ignore {
                            Wildcard::new(&fold(s))
                        } else {
                            Wildcard::new(s)
                        }
                    })
                    .collect(),
                ignore,
            ),
            "attr" => Self::Attribute(match s {
                "junction" | "link" | "l" => 0x400,
                "system" | "s" => 4,
                "encrypted" | "e" => 0x4000,
                "compressed" | "c" => 0x800,
                "dir" | "directory" | "d" => 16,
                "hidden" | "h" => 2,
                "readonly" | "r" => 1,
                "archive" | "a" => 32,
                _ => 0,
            }),
            "len" => Compare::parse(s).map_or(Self::Never, |(op, n)| Self::Length(op, n)),
            "size" => {
                let value = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                let scale = match &s[value.len()..] {
                    "" | "b" => 1,
                    "k" | "kb" => 1024,
                    "m" | "mb" => 1024 * 1024,
                    "g" | "gb" => 1024 * 1024 * 1024,
                    _ => return Self::Never,
                };
                Compare::parse(value).map_or(Self::Never, |(op, n)| {
                    Self::Size(op, n.saturating_mul(scale))
                })
            }
            "agem" | "agec" | "age" => {
                let created = kind == "agec";
                if age_slot_pattern(pattern) == Some(0) {
                    return Self::RecentToday;
                }
                if matches!(s, "d" | "today") {
                    return Self::Today(created);
                }
                let value = s.trim_end_matches(|c: char| c.is_ascii_alphabetic());
                let scale = match &s[value.len()..] {
                    "s" => 1,
                    "n" | "min" => 60,
                    "h" => 3600,
                    "d" | "" => 86400,
                    "w" => 604800,
                    _ => return Self::Never,
                };
                Compare::parse(value).map_or(Self::Never, |(op, n)| {
                    Self::Age(created, op, n.saturating_mul(scale))
                })
            }
            "datem" | "datec" | "date" | "dm" | "dc" => {
                Self::Date(matches!(kind, "datec" | "dc"), s.to_owned())
            }
            _ => Self::Never,
        }
    }
    fn matches(
        &self,
        entry: &arke_core::Entry,
        now: SystemTime,
        offset: i64,
        max_hours: i32,
    ) -> bool {
        let time = |created| {
            if created {
                entry.created
            } else {
                entry.modified
            }
        };
        let epoch = |t: SystemTime| {
            t.duration_since(UNIX_EPOCH)
                .ok()
                .map(|v| v.as_secs() as i64)
        };
        let age = |created| {
            now.duration_since(time(created)?)
                .ok()
                .map(|v| v.as_secs())
                .filter(|&a| max_hours <= 0 || a <= max_hours as u64 * 3600)
        };
        match self {
            Self::Attribute(mask) => {
                entry.attributes & mask != 0
                    || (*mask == 16 && entry.is_dir_like())
                    || (*mask == 0x400 && entry.is_link())
            }
            Self::Name(patterns, ignore) => {
                let name = &entry.sort_key;
                if *ignore && !name.is_ascii() {
                    let n = fold(name);
                    patterns.iter().any(|v| v.is_match(&n))
                } else {
                    patterns.iter().any(|v| v.is_match(name))
                }
            }
            Self::Length(op, n) => op.test(entry.name.encode_utf16().count() as u64, *n),
            Self::Size(op, n) => !entry.is_dir_like() && op.test(entry.size, *n),
            Self::Age(c, op, n) => age(*c).is_some_and(|a| op.test(a, *n)),
            Self::RecentToday => {
                Self::Today(false).matches(entry, now, offset, max_hours)
                    && entry
                        .modified
                        .and_then(|t| now.duration_since(t).ok())
                        .is_some_and(|a| a <= std::time::Duration::from_secs(1800))
            }
            Self::Today(c) => age(*c)
                .zip(epoch(now))
                .is_some_and(|(a, t)| a <= (t + offset).rem_euclid(86400) as u64),
            Self::Date(c, value) => time(*c).and_then(epoch).is_some_and(|t| {
                let clock = arke_core::index_query::Clock {
                    now: epoch(now).unwrap_or(0),
                    utc_offset: offset,
                };
                arke_core::index_query::Query::parse(&format!("dm:{value}"), clock)
                    .modified
                    .is_some_and(|(start, end)| (start..end).contains(&t))
            }),
            Self::Never => false,
        }
    }
}

pub(crate) fn tree_color(
    entry: Option<&arke_core::Entry>,
    label: &str,
    ink: gpui::Rgba,
) -> Option<(Hsla, Option<Hsla>)> {
    let active = ACTIVE.read();
    if active.mode == crate::settings::FileColors::Off
        || !active.style.flag("filters_enabled", true)
        || !active.style.flag("filters_tree", true)
    {
        return None;
    }
    let fallback;
    let e = if let Some(e) = entry {
        e
    } else {
        fallback = arke_core::Entry::new(label, arke_core::EntryKind::Dir, 0, None, 16);
        &fallback
    };
    active.matched(
        e,
        ink,
        SystemTime::now(),
        crate::platform::sys::clock().utc_offset,
    )
}

impl Active {
    fn matched(
        &self,
        entry: &arke_core::Entry,
        ink: gpui::Rgba,
        now: SystemTime,
        offset: i64,
    ) -> Option<(Hsla, Option<Hsla>)> {
        let max_hours = self.style.number("age_hours", 0);
        let (_, fg, bg) = self
            .filters
            .iter()
            .find(|(m, _, _)| m.matches(entry, now, offset, max_hours))?;
        Some((fg.map_or(ink, rgb).into(), bg.map(|v| rgb(v).into())))
    }
}

pub(crate) fn filter_color(
    entry: &arke_core::Entry,
    now: SystemTime,
    offset: i64,
) -> Option<(Hsla, Option<Hsla>)> {
    let active = ACTIVE.read();
    let style = &active.style;
    if !style.flag("filters_enabled", true) || !style.flag("filters_list", true) {
        return None;
    }
    let mirror =
        entry.is_dir_like() && style.flag("mirror_tree", true) && style.flag("filters_tree", true);
    let ink = style
        .color(if mirror { "tree_fg" } else { "list_fg" })
        .map_or_else(crate::theme::list_ink, rgb);
    active.matched(entry, ink, now, offset).or_else(|| {
        if !mirror || (style.color("tree_fg").is_none() && style.color("tree_bg").is_none()) {
            return None;
        }
        Some((ink.into(), style.color("tree_bg").map(|c| rgb(c).into())))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imported_colors_never_replace_the_local_interpreter() {
        let mut local = Settings::default();
        Arc::make_mut(&mut local.xy_style)
            .values
            .insert("interpreter".into(), r"C:\local.exe".into());
        let mut remote = Settings::default();
        let map = &mut Arc::make_mut(&mut remote.xy_style).values;
        map.insert("interpreter_enabled".into(), "1".into());
        map.insert("interpreter".into(), r"C:\remote.exe".into());
        map.insert("left_bg".into(), "336699".into());
        let result = local.imported(remote);
        assert_eq!(result.xy_style.text("interpreter", ""), r"C:\local.exe");
        assert!(!result.xy_style.flag("interpreter_enabled", false));
        assert_eq!(result.xy_style.color("left_bg"), Some(0x336699));
        assert!(
            !String::from_utf8(crate::settings::export_json(&result).unwrap())
                .unwrap()
                .contains("local.exe")
        );
    }

    #[cfg(windows)]
    #[test]
    fn changing_a_palette_preserves_rule_priority_and_respects_off() {
        use crate::settings::{AgePalette, FileColors};
        let mut s = Settings::fresh_profile();
        let mut style = draft(&s);
        let first = style.rules.pop().unwrap();
        style.rules.insert(0, first.clone());
        style.values.insert("filters_enabled".into(), "0".into());
        accept(&mut s, style);
        assert_eq!(s.classic_colors, FileColors::Off);
        let before = s.clone();
        s.classic_colors = FileColors::Modified;
        s.classic_age_palette = AgePalette::BLUE;
        sync_quick(&mut s, &before);
        let d = draft(&s);
        assert!(d.flag("filters_enabled", true));
        assert_eq!(d.rules[0], first);
        assert_eq!(
            d.rules
                .iter()
                .find(|r| age_slot(r) == Some(0))
                .unwrap()
                .background,
            Some(AgePalette::BLUE.0[0])
        );
    }

    #[test]
    fn rules_match_time_edges_attributes_names_and_size() {
        use std::time::Duration;
        let now = UNIX_EPOCH + Duration::from_secs(20 * 86400 + 3600);
        let entry = arke_core::Entry::new(
            "report.PDF",
            arke_core::entry::EntryKind::File,
            2048,
            Some(now - Duration::from_secs(1800)),
            0x800,
        );
        for (pattern, want) in [
            ("ageM: <= 30 n //recent", true),
            ("ageM:<30n", false),
            ("ageM:d", true),
            ("size:>=2KB", true),
            ("*.doc;*.pdf", true),
            ("attr:compressed", true),
            ("attr:d", false),
            ("len:>=260", false),
            ("ageM:bad", false),
        ] {
            assert_eq!(
                Matcher::parse(pattern, true).matches(&entry, now, 0, 0),
                want,
                "{pattern}"
            );
        }
        assert!(!Matcher::parse("ageM: <= 30 n", true).matches(&entry, now, -3000, 0));
        assert!(!Matcher::parse("ageM:d", true).matches(&entry, now, -3000, 0));
    }
}
