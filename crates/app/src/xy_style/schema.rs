//! Editable appearance fields, grouped by page. Values are independent of the UI language.

pub(crate) const PAGES: [&str; 30] = [
    "colors",
    "highlights",
    "styles",
    "filters",
    "fonts",
    "templates",
    "tree_list",
    "sort_rename",
    "refresh_history",
    "menus_mouse",
    "event_actions",
    "safety_network",
    "controls_more",
    "startup_exit",
    "tags_page",
    "custom_columns",
    "info_hover",
    "report_data",
    "file_ops",
    "undo_log",
    "find_files",
    "filter_type",
    "preview_page",
    "preview_formats",
    "thumbnails",
    "mouse_zoom",
    "tabs_page",
    "dual_pane",
    "shell_integration",
    "features",
];

/// Keys in one swatch: the value being changed, its default, and the foreground/background
/// pair used to preview it. An empty key uses the neutral ink or paper of the editor.
pub(crate) type Swatch = (&'static str, u32, &'static str, &'static str);

pub(crate) const TREE: &[Swatch] = &[
    ("tree_fg", 0x000000, "tree_fg", "tree_bg"),
    ("tree_bg", 0xffffff, "tree_fg", "tree_bg"),
    ("tree_highlight", 0xffff80, "tree_fg", "tree_highlight"),
    ("tree_branch", 0xf7f7f7, "tree_fg", "tree_branch"),
    ("tree_locked", 0xf0f0f0, "tree_fg", "tree_locked"),
];
pub(crate) const TABS: &[Swatch] = &[
    ("tab_fg", 0x000000, "tab_fg", "tab_bg"),
    ("tab_bg", 0xffffff, "tab_fg", "tab_bg"),
    ("tab_other_fg", 0x000000, "tab_other_fg", "tab_other_bg"),
    ("tab_other_bg", 0xf0f0f0, "tab_other_fg", "tab_other_bg"),
];
macro_rules! list_colors {
    ($prefix:literal) => {
        &[
            (
                concat!($prefix, "fg"),
                0x000000,
                concat!($prefix, "fg"),
                concat!($prefix, "bg"),
            ),
            (
                concat!($prefix, "bg"),
                0xffffff,
                concat!($prefix, "fg"),
                concat!($prefix, "bg"),
            ),
            (
                concat!($prefix, "sort"),
                0xfdfdfd,
                concat!($prefix, "fg"),
                concat!($prefix, "sort"),
            ),
            (
                concat!($prefix, "focus"),
                0xfff4fd,
                concat!($prefix, "fg"),
                concat!($prefix, "focus"),
            ),
            (
                concat!($prefix, "selected"),
                0xeaeaea,
                concat!($prefix, "fg"),
                concat!($prefix, "selected"),
            ),
            (
                concat!($prefix, "grid"),
                0xf5f9fe,
                concat!($prefix, "fg"),
                concat!($prefix, "grid"),
            ),
        ]
    };
}
pub(crate) const LIST: [&[Swatch]; 3] = [
    list_colors!("list_"),
    list_colors!("search_"),
    list_colors!("recycle_"),
];
pub(crate) const OTHER: &[Swatch] = &[
    ("mark1", 0x106fcd, "mark1", ""),
    ("mark2", 0x106fcd, "mark2", ""),
    ("inactive_bg", 0xf6f6f6, "", "inactive_bg"),
    ("number_fg", 0x9a9a9a, "number_fg", "number_bg"),
    ("number_bg", 0xfafafa, "number_fg", "number_bg"),
    ("box_border", 0x0078d7, "left_fg", "box_border"),
];
pub(crate) const LEFT: &[Swatch] = &[
    ("left_fg", 0xffffff, "left_fg", "left_bg"),
    ("left_bg", 0x5c97de, "left_fg", "left_bg"),
    (
        "left_inactive_fg",
        0xffffff,
        "left_inactive_fg",
        "left_inactive_bg",
    ),
    (
        "left_inactive_bg",
        0xb1b6bc,
        "left_inactive_fg",
        "left_inactive_bg",
    ),
];
pub(crate) const RIGHT: &[Swatch] = &[
    ("right_fg", 0xffffff, "right_fg", "right_bg"),
    ("right_bg", 0xb08062, "right_fg", "right_bg"),
    (
        "right_inactive_fg",
        0xffffff,
        "right_inactive_fg",
        "right_inactive_bg",
    ),
    (
        "right_inactive_bg",
        0xb9b4b1,
        "right_inactive_fg",
        "right_inactive_bg",
    ),
];
pub(crate) const HIGHLIGHTS: &[Swatch] = &[
    ("focused_fg", 0xffffff, "focused_fg", "focused_bg"),
    ("focused_bg", 0x0078d7, "focused_fg", "focused_bg"),
    ("unfocused_fg", 0x000000, "unfocused_fg", "unfocused_bg"),
    ("unfocused_bg", 0xd0dbe6, "unfocused_fg", "unfocused_bg"),
    ("trace", 0xb6e956, "", "trace"),
    ("recent", 0xe956b6, "", "recent"),
];

pub(crate) const FONTS: [(&str, &str, &str, &str); 4] = [
    ("font_main", "size_main", "Microsoft YaHei", "9.08"),
    ("font_controls", "size_controls", "Microsoft YaHei", "9.08"),
    ("font_regex", "size_regex", "Courier New", "9.68"),
    ("font_code", "size_code", "Courier New", "9.68"),
];

pub(crate) const FILTER_FLAGS: &[(&str, bool)] = &[
    ("filters_enabled", true),
    ("filters_list", true),
    ("filters_tree", true),
    ("ignore_accents", true),
    ("name_only", false),
    ("round_bg", false),
    ("shape_bg", false),
    ("full_column", false),
];

pub(crate) const CUSTOM_CELLS: [&str; 3] = ["cell_size", "cell_date", "cell_type"];

pub(crate) fn parse_hex(raw: &str) -> Option<u32> {
    let text = raw.trim();
    let text = text.strip_prefix('#').unwrap_or(text);
    if text.len() != 6 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(text, 16).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_fields_accept_a_pasted_rgb_but_not_alpha_or_partial_text() {
        assert_eq!(parse_hex(" #5c97De "), Some(0x5c97de));
        assert_eq!(parse_hex("000000"), Some(0));
        for invalid in ["fff", "#AABBCCDD", "##FFFFFF", "+00001", "invalid"] {
            assert!(parse_hex(invalid).is_none());
        }
    }

    #[test]
    fn each_preview_refers_to_a_real_swatch() {
        let groups = [
            TREE, TABS, LIST[0], LIST[1], LIST[2], OTHER, LEFT, RIGHT, HIGHLIGHTS,
        ];
        let keys = groups
            .iter()
            .flat_map(|g| g.iter().map(|c| c.0))
            .collect::<std::collections::BTreeSet<_>>();
        assert_eq!(keys.len(), groups.iter().map(|g| g.len()).sum::<usize>());
        for &(_, _, fg, bg) in groups.into_iter().flatten() {
            assert!(fg.is_empty() || keys.contains(fg));
            assert!(bg.is_empty() || keys.contains(bg));
        }
    }
}
