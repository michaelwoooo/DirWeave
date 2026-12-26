//! The status row (#528): the folder's item count and, with a selection, how many are selected
//! and their size, in a thin row along the bottom of each pane's paper, like File Explorer's
//! status bar. It used to be in the pane row, where it took room from the path bar.
//!
//! - A row of its own under the list (and the preview pane beside it), so it never covers a row:
//!   the list ends above it. Each pane of a split tab has its own; it doesn't reach the sidebar.
//! - Quiet: small subtle text on the paper itself, starting where the Name column does, nothing
//!   on the right. Only spacing sets it off from the list: a hairline sat right under the list's
//!   sideways scrollbar and looked cramped, in a split pane most of all. It has no background, so
//!   the paper's rounded bottom corners stay as they are.
//! - The size is what the selection's totals already know (`selection_totals.rs`): files, and
//!   folders once their size has been computed; nothing is computed for it. Where the list
//!   doesn't work out folder sizes, it says how many selected folders that leaves out, with
//!   "Calculate size" after it, which works out just those (#991, `asked_sizes.rs`).
//! - With one item selected the row adds when it was modified and created, from the same totals.
//! - A click on the item count shows the folder's own size after it (`status_total.rs`, #775),
//!   another click hides it again.
//! - Settings › Browsing hides it and the list takes the room. Screen readers still find
//!   the counts then, in a status line of no size.

use arke_core::format::{format_count, format_size};
use gpui::{AnyElement, App, ClickEvent, Context, div, prelude::*};
use rust_i18n::t;

use super::Explorer;
use crate::a11y::A11yExt as _;
use crate::theme;

impl Explorer {
    /// The count and any optional details. No text on a failed folder or empty disc.
    fn status_info(&self, cx: &App) -> Option<String> {
        let blank_disc =
            self.blank_disc.is_some() && self.view().is_none_or(|entries| entries.is_empty());
        if self.failed.is_some() || blank_disc {
            return None;
        }
        let mut parts = self.info_parts(cx);
        parts.extend(self.status_total_parts());
        Some(parts.join(" · "))
    }

    fn status_texts(&self, cx: &App) -> Option<(String, Option<String>)> {
        let info = self.status_info(cx)?;
        let selection = self.chip_selection_text();
        (!info.is_empty() || selection.is_some()).then_some((info, selection))
    }

    /// The window-wide Classic row. Search hits have their own selection, not the folder's
    /// totals; keep their count (and the limit on very large selections) just as in Arke.
    pub(crate) fn classic_status_texts(
        &self,
        cx: &App,
    ) -> Option<(String, String, Option<String>)> {
        let info = self.status_info(cx)?;
        let mut selection = t!(
            "sel.count",
            count = format_count(self.status_selection_count())
        )
        .into_owned();
        if !self.search.mode
            && let Some(totals) = self.selection_totals()
        {
            if let Some(bytes) = totals.size {
                let exact = usize::try_from(bytes).map_or_else(|_| bytes.to_string(), format_count);
                let size = if bytes < 1024 {
                    t!("props.bytes_only", bytes = exact)
                } else {
                    t!("props.bytes", size = format_size(bytes), bytes = exact)
                };
                selection.push_str(" · ");
                selection.push_str(&size);
                if totals.uncounted_dirs > 0 {
                    selection.push_str(&tn!("sel.left_out", totals.uncounted_dirs));
                }
            }
            selection.push_str(" · ");
            selection.push_str(&t!(
                "props.contains",
                files = tn!("props.n_files", totals.files),
                folders = tn!("props.n_folders", totals.dirs)
            ));
            if totals.asked_dirs_computing > 0 {
                selection.push_str(" · ");
                selection.push_str(&t!("props.calculating"));
            }
        }
        let drive = self
            .display_path()
            .filter(|_| !self.search.global)
            .and_then(|path| drive_status(path, &self.places));
        if crate::xy_style::current().flag("status_enabled", false) {
            let items = if self.search.mode {
                self.search
                    .results
                    .as_ref()
                    .map_or(0, |r| r.matched as usize)
            } else if self.show_loading {
                0
            } else {
                self.view().map_or(0, |v| v.len())
            };
            if let Some(text) = crate::xy_style::templates::status(
                self.display_path(),
                &info,
                &selection,
                drive.as_deref(),
                items,
                self.status_selection_count(),
            ) {
                return Some((text, String::new(), None));
            }
        }
        Some((info, selection, drive))
    }

    fn status_selection_count(&self) -> usize {
        if !self.search.mode {
            self.selection.len()
        } else if self.search_pick.picked {
            self.search_selected_count()
        } else {
            0
        }
    }

    /// "3 selected · 1.2 MB": the size as far as the selection's totals know it (folders count
    /// once their size is known). In search results only the count, once something is selected
    /// (until then the hit under the cursor only stands in for a selection).
    fn chip_selection_text(&self) -> Option<String> {
        let count = self.status_selection_count();
        if count == 0 {
            return None;
        }
        let mut text = t!("sel.count", count = format_count(count)).into_owned();
        if let Some(size) = self.selected_size().filter(|_| !self.search.mode) {
            text.push_str(" · ");
            text.push_str(&format_size(size));
            // Folders whose size the list doesn't work out here: how many the total leaves out
            // ("Calculate size" follows, `asked_sizes.rs`).
            if let Some(totals) = self.selection_totals()
                && totals.unsized_dirs > 0
            {
                text.push_str(&tn!("sel.left_out", totals.unsized_dirs));
            }
        }
        if !self.search.mode
            && self
                .selection_totals()
                .is_some_and(|t| t.asked_dirs_computing > 0)
        {
            text.push_str(" · ");
            text.push_str(&t!("props.calculating"));
        }
        // One file or folder: when it was changed and made, as File Explorer's details line has
        // them. Dates come from the totals already taken, formatted once a minute at most.
        if count == 1
            && !self.search.mode
            && let Some(totals) = self.selection_totals()
        {
            let full = crate::prefs::full_dates();
            if let Some((_, modified)) = totals.modified {
                let date = self.date_text(Some(modified), full);
                text.push_str(" · ");
                text.push_str(&t!("sel.modified", date = date.to_string()));
            }
            if let Some(created) = totals.created {
                let date = self.date_text(Some(created), full);
                text.push_str(" · ");
                text.push_str(&t!("sel.created", date = date.to_string()));
            }
        }
        Some(text)
    }

    /// The status row along the bottom of the paper, under the list. Always drawn while the
    /// setting is on and a list is shown, also while it has nothing to say yet, so the list
    /// doesn't change height as a folder loads. With the setting off, only a status line for
    /// screen readers.
    pub(super) fn render_status_row(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        // Classic puts the active pane's status under the entire window instead. The window's
        // screen reader status line still works when the visible row is off.
        if theme::classic() {
            return None;
        }
        let texts = self.status_texts(cx);
        let spoken = crate::a11y::active()
            .then(|| {
                texts
                    .as_ref()
                    .map(|(info, selection)| join(info, selection.as_deref(), ", "))
            })
            .flatten();
        if !self.display.status_chip {
            let spoken = spoken?;
            return Some(
                div()
                    .id("status-row-a11y")
                    .a11y(gpui::Role::Status, spoken)
                    .absolute()
                    .size_0()
                    .into_any_element(),
            );
        }
        if self.failed.is_some() {
            return None;
        }
        let (info, selection) = texts.unwrap_or_default();
        let system = crate::workspace::Workspace::system_status_enabled(cx);
        Some(
            div()
                .id("status-row")
                .debug_selector(|| "status-row".to_owned())
                .a11y_lazy(gpui::Role::Status, move || spoken.unwrap_or_default())
                .flex_none()
                .h(theme::s_24())
                .flex()
                .items_center()
                .gap(theme::s_16())
                // Where the Name column starts (the list's inset and the row's padding).
                .pl(theme::list_inset() + super::layout::row_pad_l())
                .pr(theme::s_16())
                .overflow_hidden()
                .text_size(theme::fs_12())
                .text_color(theme::text_subtle())
                .when(!info.is_empty(), |d| d.child(self.status_count(info, cx)))
                .children(selection.map(|selection| {
                    div()
                        .when(!system, |d| d.flex_none())
                        .when(system, |d| d.min_w_0().overflow_hidden())
                        .flex()
                        .items_center()
                        .gap(theme::s_8())
                        .child(
                            div()
                                .id("status-row-selection")
                                .debug_selector(|| "status-row-selection".to_owned())
                                .when(system, |d| {
                                    d.min_w_0()
                                        .truncate()
                                        .tooltip(crate::workspace::tooltip(selection.clone()))
                                })
                                .child(selection),
                        )
                        .children(self.status_calculate(cx))
                }))
                .map(|row| crate::workspace::Workspace::with_system_status(row, cx))
                .into_any_element(),
        )
    }

    /// Both layouts keep the same click-to-size controls and background walks.
    pub(crate) fn status_count(&self, info: String, cx: &Context<Self>) -> AnyElement {
        div()
            .id("status-row-count")
            .debug_selector(|| "status-row-info".to_owned())
            .min_w_0()
            .truncate()
            .when(self.status_total_available(), |d| {
                let hint = if self.status_total_shown() {
                    t!("info.size_hide")
                } else {
                    t!("info.size_show")
                };
                d.cursor_pointer()
                    .on_click(
                        cx.listener(|this, _: &ClickEvent, _, cx| this.toggle_status_total(cx)),
                    )
                    .tooltip(crate::workspace::tooltip(hint))
            })
            .child(info)
            .into_any_element()
    }

    pub(crate) fn status_calculate(&self, cx: &Context<Self>) -> Option<AnyElement> {
        self.offers_selected_sizes().then(|| {
            div()
                .id("status-row-calculate")
                .debug_selector(|| "status-row-calculate".to_owned())
                .a11y(gpui::Role::Button, t!("sel.calculate_size"))
                .cursor_pointer()
                .text_color(theme::text_muted())
                .underline()
                .hover(|s| s.text_color(theme::text()))
                .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                    this.calculate_selected_sizes(cx);
                }))
                .child(t!("sel.calculate_size"))
                .into_any_element()
        })
    }

    /// Whether the row offers to work out the selected folders' size (`asked_sizes.rs`).
    fn offers_selected_sizes(&self) -> bool {
        !self.search.mode && self.selection_totals().is_some_and(|t| t.unsized_dirs > 0)
    }

    /// The row's text as a screen reader reads it ("6 items, 1 selected · 12 B"), for the
    /// window's status bar (`workspace/render.rs`), also while the row is hidden.
    pub(crate) fn status_line(&self, cx: &App) -> Option<String> {
        if theme::classic() {
            let (info, selection, drive) = self.classic_status_texts(cx)?;
            let text = join(&info, Some(&selection), ", ");
            return Some(join(&text, drive.as_deref(), ", "));
        }
        self.status_texts(cx)
            .map(|(info, selection)| join(&info, selection.as_deref(), ", "))
    }
}

/// Use only the cached sidebar snapshot. Match Windows volumes by key (including paths inside
/// archives); on Unix take the most specific mount, even if its capacity isn't known.
fn drive_status(path: &std::path::Path, places: &[crate::shell::Place]) -> Option<String> {
    use crate::shell::PlaceKind;
    use arke_core::watches::volume_key;

    let key = volume_key(path);
    let drive = places
        .iter()
        .filter(|place| {
            matches!(place.kind, PlaceKind::Drive { .. }) && !place.path.as_os_str().is_empty()
        })
        .filter(|place| match &key {
            Some(key) => volume_key(&place.path).as_ref() == Some(key),
            None => path.starts_with(&place.path),
        })
        .max_by_key(|place| place.path.as_os_str().len())?;
    let PlaceKind::Drive {
        space: Some((free, total)),
        ..
    } = drive.kind
    else {
        return None;
    };
    if total == 0 || free > total {
        return None;
    }
    let used = total - free;
    let percent = (u128::from(used) * 100 + u128::from(total / 2)) / u128::from(total);
    let name = key.unwrap_or_else(|| drive.path.display().to_string());
    Some(
        t!(
            "classic_status.drive",
            drive = name,
            used = format_size(used),
            free = format_size(free),
            percent = percent
        )
        .into_owned(),
    )
}

/// The info and the selection's text on one line, `sep` between them.
fn join(info: &str, selection: Option<&str>, sep: &str) -> String {
    match selection {
        Some(selection) if !info.is_empty() => format!("{info}{sep}{selection}"),
        Some(selection) => selection.to_owned(),
        None => info.to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::drive_status;
    use crate::shell::{Place, PlaceKind};

    fn drive(path: &str, space: Option<(u64, u64)>) -> Place {
        Place {
            label: String::new(),
            path: path.into(),
            kind: PlaceKind::Drive {
                remote: false,
                space,
            },
        }
    }

    #[test]
    fn capacity_follows_the_closest_mount_or_is_omitted() {
        let path = Path::new("/media/data/sub");
        let mounts = |space| [drive("/", Some((1, 2))), drive("/media/data", space)];
        for space in [None, Some((0, 0)), Some((10, 9))] {
            assert_eq!(drive_status(path, &mounts(space)), None);
        }
        let text = drive_status(path, &mounts(Some((30, 100)))).unwrap_or_default();
        for value in ["70 B", "30 B", "70%"] {
            assert!(text.contains(value), "{text}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn drive_letter_is_case_insensitive() {
        let drives = [drive(r"C:\", Some((2, 10))), drive(r"E:\", Some((5, 10)))];
        let text = drive_status(Path::new(r"e:\work"), &drives).unwrap_or_default();
        assert!(text.contains("E:") && text.contains("50%"), "{text}");
        assert_eq!(drive_status(Path::new(r"D:\work"), &drives), None);
    }
}
