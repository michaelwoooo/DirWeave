//! All positions are in 96-DPI dialog pixels. A single viewport scrolls the entire
//! form, so changing display scale cannot strand individual controls off screen.
use super::*;

type Rect = [i32; 4];
const STATIC_NO_PREFIX: WINDOW_STYLE = WINDOW_STYLE(0x80);
const SAMPLE: usize = 35;

impl Editor {
    pub(super) fn item(
        &self,
        id: usize,
        class: PCWSTR,
        label: &str,
        style: WINDOW_STYLE,
        r: Rect,
        font: HFONT,
    ) -> HWND {
        let h = child(self.page, id, class, label, style, Default::default(), font);
        place(h, r.map(|n| self.px(n)));
        h
    }
    pub(super) fn label(&self, key: &'static str, r: Rect, weight: usize) {
        let label = self.tr(key).replace("\\n", "\r\n");
        self.item(
            0,
            w!("STATIC"),
            &label,
            STATIC_NO_PREFIX,
            r,
            self.fonts[weight].0,
        );
    }
    pub(super) fn button(&self, id: usize, key: &'static str, r: Rect) {
        self.item(
            id,
            w!("BUTTON"),
            self.tr(key),
            WS_TABSTOP,
            r,
            self.fonts[0].0,
        );
    }
    pub(super) fn check(&mut self, key: &'static str, default: bool, x: i32, y: i32, width: i32) {
        let h = self.item(
            FIELD + self.fields.len(),
            w!("BUTTON"),
            self.tr(key),
            WS_TABSTOP | WINDOW_STYLE(BS_AUTOCHECKBOX as u32),
            [x, y, width, 19],
            self.fonts[0].0,
        );
        send(
            h,
            BM_SETCHECK,
            usize::from(self.draft.flag(key, default)),
            0,
        );
        self.fields.push(Field {
            key,
            caption: key,
            kind: Kind::Check,
            default: u8::from(default).to_string(),
            h,
        });
    }
    pub(super) fn combo(
        &self,
        id: usize,
        items: &str,
        index: usize,
        x: i32,
        y: i32,
        width: i32,
    ) -> HWND {
        let h = self.item(
            id,
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE(CBS_DROPDOWNLIST as u32),
            [x, y, width, 180],
            self.fonts[0].0,
        );
        for option in items.split('|') {
            send(h, CB_ADDSTRING, 0, wide(option).as_ptr() as isize);
        }
        send(h, CB_SETCURSEL, index.min(items.split('|').count() - 1), 0);
        h
    }
    fn edit_box(&self, id: usize, initial: &str, align: i32, r: Rect) -> HWND {
        self.item(
            id,
            w!("EDIT"),
            initial,
            WS_TABSTOP | WS_BORDER | WINDOW_STYLE((align | ES_AUTOHSCROLL) as u32),
            r,
            self.fonts[0].0,
        )
    }
    pub(super) fn field(&mut self, key: &'static str, default: &str, kind: Kind, r: Rect) -> HWND {
        let (align, limit) = match kind {
            Kind::Number(..) => (ES_RIGHT | ES_NUMBER, 10),
            Kind::Size => (ES_CENTER, 6),
            _ if key == "drop_replace" => (ES_CENTER, 1),
            _ if key.starts_with("font_") => (ES_CENTER, 31),
            _ => (ES_LEFT, 4096),
        };
        let h = self.edit_box(
            FIELD + self.fields.len(),
            self.draft.text(key, default),
            align,
            r,
        );
        send(h, EM_LIMITTEXT, limit, 0);
        let caption = if matches!(key, "name_min" | "name_max") {
            "name_limits"
        } else {
            key
        };
        self.fields.push(Field {
            key,
            caption,
            default: default.into(),
            kind,
            h,
        });
        h
    }
    fn number(&mut self, key: &'static str, default: i32, max: i32, x: i32, y: i32, width: i32) {
        self.field(
            key,
            &default.to_string(),
            Kind::Number(0, max),
            [x, y, width, 20],
        );
        let start = x + width + 9;
        self.label(key, [start, y + 2, FORM_WIDTH - start, 18], 0);
    }
    fn numeric_choice(&mut self, key: &'static str, default: i32, max: i32, x: i32, y: i32) {
        let h = self.item(
            FIELD + self.fields.len(),
            w!("COMBOBOX"),
            "",
            WS_TABSTOP | WS_VSCROLL | WINDOW_STYLE((CBS_DROPDOWN | CBS_AUTOHSCROLL) as u32),
            [x, y, 74, 175],
            self.fonts[0].0,
        );
        send(h, WM_SETREDRAW, 0, 0);
        for n in 0..=max {
            send(h, CB_ADDSTRING, 0, wide(n.to_string()).as_ptr() as isize);
        }
        let value = self.draft.number(key, default).clamp(0, max);
        send(h, CB_SETCURSEL, value as usize, 0);
        send(h, CB_LIMITTEXT, 3, 0);
        send(h, WM_SETREDRAW, 1, 0);
        self.fields.push(Field {
            key,
            caption: key,
            default: default.to_string(),
            kind: Kind::Number(0, max),
            h,
        });
        self.label(
            key,
            [
                x + 82,
                y + 3,
                if x < 50 { 140 } else { FORM_WIDTH - x - 83 },
                18,
            ],
            0,
        );
    }
    fn swatches(
        &mut self,
        group: &[Swatch],
        labels: &[Swatch],
        x: i32,
        y: i32,
        width: i32,
        bold: bool,
    ) {
        for (index, (&swatch, &(caption, ..))) in group.iter().zip(labels).enumerate() {
            let (key, base, ..) = swatch;
            let y = y + index as i32 * 22;
            let i = self.fields.len();
            let color = self.item(
                SWATCH + i,
                w!("BUTTON"),
                self.tr(caption),
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                [x, y, width - 69, 20],
                self.fonts[usize::from(bold)].0,
            );
            let initial = format!("{:06X}", self.draft.rgb(key, base));
            let h = self.edit_box(FIELD + i, &initial, ES_CENTER, [x + width - 66, y, 66, 20]);
            send(h, EM_LIMITTEXT, 7, 0);
            self.fields.push(Field {
                key,
                caption,
                kind: Kind::Color(color, swatch),
                default: format!("{base:06X}"),
                h,
            });
        }
    }
    fn sample_font(&mut self, group: usize) -> HFONT {
        let (key, size, family, pt) = FONTS[group];
        let point = self
            .draft
            .text(size, pt)
            .parse::<f32>()
            .unwrap_or(9.0)
            .clamp(6.0, 12.0);
        let f = Font::new(
            self.draft.text(key, family),
            (point * self.dpi as f32 / 72.0).round() as i32,
            false,
        );
        let handle = f.0;
        self.samples.push(f);
        handle
    }
    pub(super) fn layout(&mut self) -> i32 {
        self.label(PAGES[self.tab], [6, 19, 554, 42], 2);
        match self.tab {
            0 => self.colors(),
            1 => self.highlights(),
            2 => self.styles(),
            3 => self.filters(),
            4 => self.fonts(),
            5 => self.templates(),
            _ => self.form(),
        }
    }
    fn colors(&mut self) -> i32 {
        self.label("color_hint", [8, 74, 550, 53], 0);
        for (key, x, y) in [
            ("tree", 8, 134),
            ("tabs", 294, 134),
            ("list", 8, 324),
            ("other", 294, 324),
            ("left", 8, 519),
            ("right", 294, 519),
        ] {
            self.label(key, [x, y, 262, 18], 1);
        }
        self.swatches(TREE, TREE, 8, 154, 262, false);
        self.swatches(TABS, TABS, 294, 154, 262, false);
        self.check("tab_colors", false, 294, 244, 262);
        self.check("tab_match_bar", true, 294, 264, 262);
        self.check("tab_keep_custom", false, 314, 284, 242);
        self.combo(LIST_VIEW, self.tr("list_view"), self.list_view, 8, 344, 262);
        self.swatches(LIST[self.list_view], LIST[0], 8, 370, 262, false);
        self.swatches(OTHER, OTHER, 294, 347, 262, false);
        self.swatches(LEFT, LEFT, 8, 538, 262, true);
        self.swatches(RIGHT, LEFT, 294, 538, 262, true);
        self.check("bar_match_tab", false, 8, 630, 548);
        664
    }
    fn highlights(&mut self) -> i32 {
        for (i, (key, options, initial)) in [
            ("grid_style", "grid_choices", 0),
            ("border_style", "appearance_choices", 0),
            ("selection_style", "appearance_choices", 0),
            ("focus_style", "focus_choices", 0),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 67 + i as i32 * 28;
            self.label(key, [8, y + 3, 129, 18], 0);
            let index = self.draft.number(key, initial).max(0) as usize;
            let h = self.combo(
                FIELD + self.fields.len(),
                self.tr(options),
                index,
                142,
                y,
                416,
            );
            self.fields.push(Field {
                key,
                caption: key,
                kind: Kind::Choice,
                default: initial.to_string(),
                h,
            });
        }
        for (i, group, check, y) in [
            (0, "focused", "focused_custom", 196),
            (2, "unfocused", "unfocused_custom", 278),
        ] {
            self.label(group, [8, y, 546, 18], 0);
            self.check(check, false, 28, y + 21, 108);
            let pair = &HIGHLIGHTS[i..i + 2];
            self.swatches(pair, pair, 142, y + 21, 346, false);
        }
        self.label("trace_group", [8, 359, 228, 18], 0);
        self.swatches(&HIGHLIGHTS[4..5], &HIGHLIGHTS[4..5], 142, 379, 346, false);
        self.check("trace_match_bar", true, 142, 403, 417);
        self.check("trace_parents", false, 142, 424, 417);
        self.numeric_choice("trace_width", 3, 16, 142, 446);
        self.label("recent_group", [8, 477, 260, 18], 0);
        self.swatches(&HIGHLIGHTS[5..], &HIGHLIGHTS[5..], 142, 496, 346, false);
        self.check("recent_trace", false, 142, 520, 417);
        self.numeric_choice("recent_limit", 23, 100, 142, 544);
        self.label("dark_mode", [8, 595, 129, 18], 0);
        for i in 0..2 {
            self.item(
                SAMPLE + i,
                w!("BUTTON"),
                "ABC",
                WINDOW_STYLE(BS_OWNERDRAW as u32) | WS_DISABLED,
                [142, 590 + 48 * i as i32, 84, 48],
                self.fonts[0].0,
            );
        }
        self.numeric_choice("darkness", 25, 100, 240, 590);
        self.numeric_choice("contrast", 15, 100, 240, 618);
        self.numeric_choice("tint", 0, 100, 240, 646);
        self.check("adaptive", true, 240, 674, 310);
        704
    }
    pub(super) fn dark_samples(&self) {
        let value = |key, default| {
            self.fields
                .iter()
                .find(|f| f.key == key)
                .and_then(|f| text(f.h).parse::<u32>().ok())
                .unwrap_or(default)
                .min(100)
        };
        let level = value("darkness", 25) * 2;
        let contrast = value("contrast", 15);
        let tint = value("tint", 0);
        let ink = (220 + contrast).min(255) * 0x010101;
        let paper = (level << 16) | (level << 8) | (level + tint).min(255);
        paint(self.control(SAMPLE), ink, 0x1663a4);
        paint(self.control(SAMPLE + 1), ink, paper);
    }
    fn styles(&mut self) -> i32 {
        self.check("global_style", false, 8, 70, 547);
        self.check("remember_tabs", true, 8, 90, 547);
        self.button(APPLY_TO, "apply_to", [28, 112, 120, 23]);
        for (i, (key, default)) in [
            ("mirror_tree", true),
            ("translucent_grid", false),
            ("underline_selected", false),
            ("dotted_focus", false),
            ("translucent_box", true),
        ]
        .into_iter()
        .enumerate()
        {
            self.check(key, default, 8, 150 + 20 * i as i32, 547);
        }
        self.numeric_choice("row_spacing", 2, 128, 8, 260);
        self.numeric_choice("spacing", 2, 64, 245, 260);
        self.number("age_hours", 0, 999999, 8, 289, 56);
        self.label("clipboard", [8, 326, 544, 18], 1);
        self.check("clipboard_dim", false, 20, 346, 536);
        self.check("clipboard_bg", false, 20, 366, 536);
        self.label("columns", [8, 398, 533, 18], 1);
        for (i, (key, default)) in [
            ("light_ext", false),
            ("vertical_grid", true),
            ("middle_ellipsis", false),
            ("autofit_name", false),
        ]
        .into_iter()
        .enumerate()
        {
            self.check(key, default, 20, 417 + 20 * i as i32, 536);
        }
        self.field("name_min", "219", Kind::Number(0, 65535), [39, 498, 49, 20]);
        self.field("name_max", "0", Kind::Number(0, 65535), [93, 498, 49, 20]);
        self.label("name_limits", [151, 500, 405, 18], 0);
        self.check("autofit_columns", false, 20, 521, 537);
        self.check("autofit_size", false, 20, 541, 537);
        self.check("ignore_headers", false, 20, 561, 537);
        for (i, key) in ["column_max", "column_min", "name_margin"]
            .into_iter()
            .enumerate()
        {
            self.number(key, 0, 65535, 20, 583 + i as i32 * 24, 49);
        }
        self.check("custom_cells", false, 20, 658, 530);
        self.button(CELLS, "configure", [40, 679, 110, 23]);
        if self.cells {
            for (i, key) in CUSTOM_CELLS.into_iter().enumerate() {
                let x = 40 + i as i32 * 168;
                self.label(key, [x, 712, 152, 18], 0);
                self.field(key, "", Kind::Text, [x, 731, 152, 22]);
            }
            765
        } else {
            712
        }
    }
    fn filters(&mut self) -> i32 {
        self.label("filter_hint", [8, 72, 552, 38], 0);
        for (i, &(key, default)) in FILTER_FLAGS.iter().enumerate() {
            self.check(
                key,
                default,
                if i == 0 { 8 } else { 28 },
                114 + i as i32 * 20,
                532,
            );
        }
        let style = WINDOW_STYLE(
            (LBS_NOTIFY | LBS_OWNERDRAWFIXED | LBS_HASSTRINGS | LBS_NOINTEGRALHEIGHT) as u32,
        ) | WS_TABSTOP
            | WS_VSCROLL
            | WS_BORDER;
        let list = self.item(
            RULES,
            w!("LISTBOX"),
            self.tr("filters"),
            style,
            [8, 288, 391, 351],
            self.fonts[0].0,
        );
        send(list, LB_SETITEMHEIGHT, 0, self.px(21) as isize);
        for (id, key, y) in [
            (NEW, "new", 288),
            (EDIT, "edit", 314),
            (DELETE, "delete", 340),
            (UP, "up", 372),
            (DOWN, "down", 398),
        ] {
            self.button(id, key, [411, y, 87, 23]);
        }
        self.label("set_colors", [411, 507, 153, 18], 0);
        for (id, clear, key, y) in [
            (TEXT_COLOR, CLEAR_TEXT, "text", 526),
            (BG_COLOR, CLEAR_BG, "background", 553),
        ] {
            self.item(
                id,
                w!("BUTTON"),
                self.tr(key),
                WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                [411, y, 87, 23],
                self.fonts[0].0,
            );
            self.button(clear, "clear", [504, y, 59, 23]);
        }
        self.label("expression", [8, 649, 41, 19], 0);
        let edit = self.edit_box(EXPRESSION, "", ES_LEFT, [52, 647, 511, 23]);
        set_font(edit, self.sample_font(2));
        send(edit, EM_LIMITTEXT, 4096, 0);
        self.label("rule_hint", [8, 676, 552, 35], 0);
        712
    }
    fn fonts(&mut self) -> i32 {
        for (i, (key, size, family, points)) in FONTS.into_iter().enumerate() {
            let y = 72 + i as i32 * 58;
            self.label(key, [8, y, 520, 18], 0);
            let field = self.field(key, family, Kind::Text, [28, y + 19, 229, 25]);
            set_font(field, self.sample_font(i));
            self.field(size, points, Kind::Size, [259, y + 19, 56, 25]);
            self.button(FONT_PICK + i, "choose", [321, y + 19, 97, 24]);
        }
        self.button(ALL_FONTS, "apply_all", [424, 91, 120, 24]);
        self.check("font_zoom", true, 8, 326, 544);
        363
    }
    fn templates(&mut self) -> i32 {
        let font = self.sample_font(3);
        self.label("file_suffix", [8, 73, 539, 18], 1);
        for (key, base, y) in [
            ("increment", "-01", 97),
            ("increment_copy", "*-<date yyyymmdd>", 122),
        ] {
            set_font(self.field(key, base, Kind::Text, [20, y, 158, 21]), font);
            self.label(key, [184, y + 2, 374, 18], 0);
        }
        self.label("drop_title", [8, 169, 539, 18], 1);
        set_font(
            self.field(
                "drop_name",
                "<from>_<to>_<subject>_<date yyyy-mm-dd_hh-nn-ss>",
                Kind::Text,
                [20, 192, 526, 21],
            ),
            font,
        );
        self.label("drop_name", [20, 217, 526, 18], 0);
        self.field("drop_replace", "", Kind::Text, [20, 243, 42, 20]);
        self.label("drop_replace", [69, 245, 476, 18], 0);
        self.number("drop_max", 0, 255, 20, 267, 42);
        self.check("drop_increment", false, 20, 292, 528);
        self.label("title_group", [8, 336, 539, 18], 1);
        set_font(
            self.field(
                "title",
                "<path> - <app> <ver>",
                Kind::Text,
                [20, 359, 526, 21],
            ),
            font,
        );
        self.label("title", [20, 386, 525, 37], 0);
        self.label("status_group", [8, 424, 539, 18], 1);
        set_font(
            self.field("status", "", Kind::Text, [20, 447, 526, 21]),
            font,
        );
        self.check("status_enabled", false, 20, 471, 526);
        self.label("interpreter_group", [8, 524, 535, 18], 1);
        self.check("interpreter_enabled", false, 20, 547, 534);
        self.label("interpreter", [39, 570, 510, 18], 0);
        set_font(
            self.field("interpreter", "", Kind::Text, [39, 589, 507, 21]),
            font,
        );
        632
    }
}
