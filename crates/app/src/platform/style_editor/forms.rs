use super::*;

pub(super) const ACTION: usize = 200;
const FORM: &str = include_str!("forms.tsv");

#[derive(Clone, Copy)]
struct Row {
    key: &'static str,
    title: &'static str,
    kind: &'static str,
    options: &'static str,
}
fn rows(chinese: bool) -> impl Iterator<Item = Row> {
    FORM.lines().map(move |line| {
        let mut fields = line.split('\t');
        let key = fields.next().unwrap();
        let zh = fields.next().unwrap();
        let en = fields.next().unwrap();
        let kind = fields.next().unwrap();
        let opts = fields.next().unwrap_or_default();
        Row {
            key,
            title: if chinese { zh } else { en },
            kind,
            options: if chinese {
                opts
            } else {
                fields.next().unwrap_or_default()
            },
        }
    })
}
pub(super) fn titles(chinese: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
    rows(chinese).map(|r| (r.key, r.title))
}
fn page_rows(key: &str, chinese: bool) -> impl Iterator<Item = Row> {
    rows(chinese)
        .skip_while(move |r| r.kind != "page" || r.key != key)
        .skip(1)
        .take_while(|r| r.kind != "page")
}

pub(super) fn has_match(page: &str, chinese: bool, needle: &str) -> bool {
    page_rows(page, chinese)
        .any(|r| r.key.contains(needle) || r.title.to_lowercase().contains(needle))
}

pub(super) fn paint_values(key: &str) -> &'static [&'static str] {
    if key == "cfg_accent" {
        &["arke", "windows"]
    } else {
        &["none", "accent", "paper", "white"]
    }
}

impl Editor {
    pub(super) fn form(&mut self) -> i32 {
        let mut y = 70;
        self.actions.clear();
        for row in page_rows(PAGES[self.tab], self.chinese) {
            let key = row.key;
            let before = self.fields.len();
            match row.kind {
                "heading" => {
                    if y > 70 {
                        y += 12;
                    }
                    self.label(key, [8, y, 546, 19], 1);
                    y += 22;
                }
                "note" => {
                    self.label(key, [8, y + 4, 544, 42], 0);
                    y += 49;
                }
                "check" | "off" | "on" => {
                    self.check(key, row.kind == "on", 22, y, 532);
                    y += 22;
                }
                "paint" => {
                    self.label(key, [22, y + 3, 197, 20], 0);
                    let values = paint_values(key);
                    let value = self.draft.text(key, values[0]);
                    let mut items = row.options.to_owned();
                    let index = values.iter().position(|v| *v == value).unwrap_or_else(|| {
                        items.push('|');
                        items.push_str(value);
                        values.len()
                    });
                    let h = self.combo(FIELD + before, &items, index, 226, y, 213);
                    self.fields.push(Field {
                        key,
                        caption: key,
                        default: values[0].into(),
                        kind: Kind::Paint,
                        h,
                    });
                    self.button(
                        if key == "cfg_accent" { ACCENT } else { TINT },
                        "choose",
                        [446, y, 108, 23],
                    );
                    y += 30;
                }
                "image" => {
                    self.label(key, [22, y + 3, 115, 20], 0);
                    self.field(key, "", Kind::Text, [140, y, 244, 22]);
                    self.button(IMAGE, "image_browse", [390, y, 80, 23]);
                    self.button(CLEAR_IMAGE, "clear", [475, y, 79, 23]);
                    y += 30;
                }
                "choice" | "language" => {
                    self.label(key, [22, y + 3, 201, 20], 0);
                    let mut items = row.options.to_owned();
                    if row.kind == "language" {
                        for lang in arke_lang::LANGS {
                            items.push('|');
                            items.push_str(lang.native);
                        }
                    }
                    let value = self.draft.number(key, 0).max(0) as usize;
                    let h = self.combo(FIELD + before, &items, value, 226, y, 328);
                    self.fields.push(Field {
                        key,
                        caption: key,
                        default: "0".into(),
                        kind: Kind::Choice,
                        h,
                    });
                    y += 29;
                }
                "text" => {
                    self.label(key, [22, y + 3, 197, 20], 0);
                    let h = self.field(key, "", Kind::Text, [226, y, 328, 21]);
                    y += 29;
                    if key == "cfg_tag" {
                        send(h, EM_LIMITTEXT, 60, 0);
                        self.item(
                            0,
                            w!("STATIC"),
                            &format!("{} {}", self.tr("tag_count"), self.saved.targets.len()),
                            WINDOW_STYLE(0),
                            [22, y, 530, 21],
                            self.fonts[0].0,
                        );
                        y += 24;
                    }
                }
                range if range.contains(':') => {
                    let mut parts = range.split(':');
                    let base = parts.next().unwrap();
                    let min = parts.next().unwrap().parse().unwrap();
                    let max = parts.next().unwrap().parse().unwrap();
                    self.label(key, [22, y + 3, 310, 20], 0);
                    self.field(key, base, Kind::Number(min, max), [339, y, 87, 21]);
                    y += 28;
                }
                action => {
                    self.button(ACTION + self.actions.len(), key, [22, y + 3, 310, 24]);
                    self.actions.push(action);
                    y += 32;
                }
            }
            if let Some(field) = self.fields.get(before) {
                if config::installed_only(key)
                    && !crate::platform::takeover::integration_available()
                    || key == "cfg_tag" && self.saved.targets.is_empty()
                {
                    // SAFETY: this child belongs to the current page on the editor thread.
                    unsafe {
                        let _ = windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(
                            field.h, false,
                        );
                    }
                }
            }
        }
        y + 16
    }

    pub(super) fn dependency(&mut self, id: usize) {
        let Some(f) = self.fields.get(id - FIELD) else {
            return;
        };
        if !matches!(f.kind, Kind::Check) {
            return;
        }
        let on = send(f.h, BM_GETCHECK, 0, 0) == 1;
        let mut set = |key: &str, on: bool| {
            self.draft
                .values
                .insert(key.into(), u8::from(on).to_string());
            if let Some(row) = self.fields.iter().find(|f| f.key == key) {
                send(row.h, BM_SETCHECK, usize::from(on), 0);
            }
        };
        match (f.key, on) {
            ("cfg_keep_running" | "cfg_open_folders_in_arke", false) => {
                set("cfg_win_e_opens_arke", false);
                set("cfg_this_pc_opens_dirweave", false);
                set("cfg_open_folders_in_arke", false);
            }
            ("cfg_win_e_opens_arke" | "cfg_this_pc_opens_dirweave", true) => {
                set("cfg_open_folders_in_arke", true);
                set("cfg_keep_running", true);
            }
            ("cfg_open_folders_in_arke", true) => set("cfg_keep_running", true),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_page_and_control_has_a_binding_and_two_labels() {
        let mut tabs: Vec<_> = config::GROUPS
            .iter()
            .flat_map(|(_, range)| range.clone())
            .collect();
        tabs.sort_unstable();
        assert_eq!(tabs, (0..30).collect::<Vec<_>>());
        for chinese in [false, true] {
            let draft = config::snapshot(&crate::settings::Settings::fresh_profile());
            for page in &PAGES[6..] {
                assert!(page_rows(page, chinese).count() >= 2, "{page}");
            }
            for row in rows(chinese) {
                assert!(!row.title.is_empty());
                if row.kind == "choice" {
                    assert!(row.options.split('|').count() >= 2);
                }
                if row.key.starts_with("cfg_") && row.key != "cfg_tag" {
                    assert!(draft.values.contains_key(row.key), "{}", row.key);
                }
            }
        }
    }
}
