//! Details view columns: the header (sorting, multi-key sorting, resizing, reordering, the
//! right-click column menu) and the cells of each row.
//!
//! - Click a header to sort by it alone (again to flip). Shift+click adds it as the next sort key
//!   (up to three); small 1/2/3 marks show the order once there is more than one.
//! - Columns run left to right from Name, each with its own width (saved app-wide). A column's
//!   divider is on its right edge: drag it to size that column, double-click it to fit the
//!   content on screen. Past the last column the list is blank; wider than the pane, it scrolls
//!   sideways and the header moves with it.
//! - Drag a header onto another to move it; the order is saved in settings, app-wide like widths.
//!   Name stays first.
//! - Right-click the header to switch columns on and off (the same settings as the Settings page).
//! - Link target is read in the background (`Fs::read_link`, never on the UI thread) and cached
//!   per listing.

use rust_i18n::t;
use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use arke_core::{Entry, Gen, SearchColumn};
use gpui::{
    AnyElement, ClickEvent, Context, IntoElement, MouseButton, MouseDownEvent, Pixels,
    SharedString, Window, div, prelude::*, px, svg,
};

use super::view::cells::{date_cell, size_cell};
use super::{AppEvent, Explorer, ViewMode, layout, spawn_thread};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::prefs::Col;
use crate::splitter::{DragEnd, Look, Splitter};
use crate::theme::{self, UiFont as _};
use crate::workspace::TooltipBelowExt as _;

/// What the Link target column knows about one link.
#[derive(Clone, Debug, PartialEq, Eq)]
enum LinkState {
    Reading,
    Known(SharedString),
    Unreadable,
}

/// Link targets of the folder shown, read in the background once per listing version.
#[derive(Default)]
struct LinkTargets {
    /// Listing generation the targets belong to; a new folder or refresh starts over.
    generation: Option<Gen>,
    /// Listing generation and version, and Details tree revision, last scanned for links.
    seen: Option<(Gen, u64, u64)>,
    targets: HashMap<Arc<str>, LinkState>,
}

/// The Details view's own state: the column divider being dragged, widths not saved yet, and
/// where the folder's links point. Only this module changes it; the layout asks whether a drag
/// holds Name's width.
pub(super) struct DetailsView {
    /// Column widths were dragged but not saved yet (saved on release).
    resized: bool,
    /// Pressed on a column divider: which column, where (x), and its width then.
    drag: Option<(Col, Pixels, Pixels)>,
    /// Where the symlinks and junctions in this folder point (Link target column).
    link_targets: LinkTargets,
    /// Dates as their columns show them (see [`DateTexts`]); drawing reads them through `&self`.
    dates: RefCell<DateTexts>,
    /// Classic: the gutter inside Name and the rules' offsets from the row's left edge.
    /// Measured once with the columns, never from the subset of rows on screen.
    numbers: Option<Pixels>,
    dividers: Vec<Pixels>,
    pub(super) style: crate::xy_style::list::ListStyle,
    sorted: Option<(Pixels, Pixels)>,
    fitted: [Option<Pixels>; Col::ALL.len()],
    fit_stamp: Option<FitStamp>,
    manual: [bool; Col::ALL.len()],
}

enum FitList {
    Items(std::sync::Weak<Vec<Entry>>),
    Hits(std::sync::Weak<Vec<Arc<arke_core::SearchHit>>>),
}

impl PartialEq for FitList {
    fn eq(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Items(a), Self::Items(b)) => a.ptr_eq(b),
            (Self::Hits(a), Self::Hits(b)) => a.ptr_eq(b),
            _ => false,
        }
    }
}

#[derive(PartialEq)]
struct FitStamp {
    list: FitList,
    version: Option<(Gen, u64)>,
    tree: u64,
    sizes: Option<u64>,
    asked: u64,
    types: u32,
    count: usize,
    rows: std::ops::Range<usize>,
    columns: [bool; Col::ALL.len()],
    lead: Pixels,
    font: Pixels,
    extensions: bool,
    dates: bool,
}

impl DetailsView {
    pub(super) fn new() -> Self {
        Self {
            resized: false,
            drag: None,
            link_targets: LinkTargets::default(),
            dates: RefCell::default(),
            numbers: None,
            dividers: Vec::new(),
            sorted: None,
            style: Default::default(),
            fitted: [None; Col::ALL.len()],
            manual: [false; Col::ALL.len()],
            fit_stamp: None,
        }
    }

    /// A divider is being dragged and has moved: Name keeps its width until the release.
    pub(super) const fn holds_name(&self) -> bool {
        self.resized && self.drag.is_some()
    }

    /// A column divider is being dragged.
    #[cfg(test)]
    pub(super) const fn dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// Header being dragged to a new place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DraggedHeader(Col);

/// The header label following the cursor while it is dragged.
struct HeaderGhost(SharedString);

impl Render for HeaderGhost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .ui_font()
            .px(theme::s_8())
            .py(theme::s_4())
            .rounded(theme::r_8())
            // A drag preview: the overlay, lifted, no border.
            .bg(theme::overlay())
            .shadow(theme::elev_float())
            .text_size(theme::fs_12())
            .text_color(theme::text())
            .child(self.0.clone())
    }
}

impl Explorer {
    /// Whether `col` is switched on here: in the folder's own columns (#1020), or app-wide. A zip
    /// always has its own two.
    pub(super) fn col_shown(&self, col: Col) -> bool {
        if Col::OF_ZIP.contains(&col) {
            return self.zip_columns();
        }
        self.folder_columns()
            .map_or_else(|| col.shown(), |own| own.shown(col))
    }

    pub(super) fn sync_list_style(&mut self) {
        use crate::xy_style::list::Place;
        if self.details.style.sync(if self.search.mode {
            Place::Search
        } else {
            Place::Browse
        }) {
            self.details.fit_stamp = None;
            self.details.fitted.fill(None);
            self.details.manual.fill(false);
        }
    }

    fn fit_stamp(&self) -> Option<FitStamp> {
        let (list, rows) = if self.search.mode {
            let results = self.search.results.as_ref()?;
            (
                FitList::Hits(Arc::downgrade(&results.hits)),
                self.rows_on_screen(&self.search.scroll),
            )
        } else {
            (
                FitList::Items(Arc::downgrade(&self.view()?)),
                self.rows_on_screen(&self.scroll),
            )
        };
        Some(FitStamp {
            list,
            rows,
            count: self.list_len(),
            version: self.model.as_ref().map(|m| (m.generation, m.version)),
            tree: self.tree_revision(),
            sizes: self.folder_sizes.revision(),
            asked: self.asked_sizes.revision(),
            types: arke_core::format::type_names_version(),
            columns: Col::ALL.map(|col| self.col_shown(col)),
            lead: self.name_lead(None),
            font: theme::fs_list(),
            extensions: self.display.show_extensions,
            dates: crate::prefs::full_dates(),
        })
    }

    fn auto_widths(&mut self, columns: &[Col], window: &Window) {
        let style = &self.details.style;
        if !(style.fit_name.enabled || style.fit_columns.enabled || style.fit_size)
            || self.details.drag.is_some()
        {
            return;
        }
        let stamp = self.fit_stamp();
        if stamp == self.details.fit_stamp {
            return;
        }
        if stamp.as_ref().map(|s| s.version.map(|v| v.0))
            != self
                .details
                .fit_stamp
                .as_ref()
                .map(|s| s.version.map(|v| v.0))
        {
            self.details.manual.fill(false);
        }
        self.details.fit_stamp = stamp;
        self.details.fitted.fill(None);
        for col in std::iter::once(Col::Name).chain(columns.iter().copied()) {
            let fit = if col == Col::Name {
                style.fit_name
            } else {
                style.fit_columns
            };
            if (fit.enabled || (col == Col::Size && style.fit_size))
                && !self.details.manual[col as usize]
            {
                self.details.fitted[col as usize] =
                    self.content_width(col, window).map(|w| fit.limit(w));
            }
        }
    }

    /// `col`'s width here: the folder's own (#732), or the app-wide one.
    pub(super) fn col_width(&self, col: Col) -> Pixels {
        if let Some(width) = self.details.fitted[col as usize] {
            return width;
        }
        if theme::classic() && !self.search.mode && self.view_mode == ViewMode::Details {
            return self
                .col_user_width(col)
                .unwrap_or_else(|| col.classic_width(self.measured.pane_width));
        }
        self.base_col_width(col)
    }

    /// Preview sizing precedes list layout, so it cannot depend on the previous frame's spare width.
    pub(super) fn base_col_width(&self, col: Col) -> Pixels {
        self.folder_columns()
            .map_or_else(|| crate::prefs::width(col), |own| own.width(col))
    }

    /// The width the user gave `col` here (`None`: its default).
    pub(super) fn col_user_width(&self, col: Col) -> Option<Pixels> {
        self.folder_columns()
            .map_or_else(|| crate::prefs::user_width(col), |own| own.user_width(col))
    }

    /// The Details columns after Name here, left to right (shown or not).
    pub(super) fn col_order(&self) -> [Col; Col::MOVABLE.len()] {
        self.folder_columns()
            .map_or_else(crate::prefs::order, crate::prefs::FolderColumns::order)
    }

    /// The Details columns after Name that are switched on, left to right. A split pane is half
    /// as wide: Type gives way there only when the columns don't leave Name its minimum, so a
    /// wide screen's panes show it as the setting says and a narrow one's don't (the other
    /// columns keep to their sizes and scroll).
    pub(super) fn detail_columns(&self) -> impl Iterator<Item = Col> + use<> {
        let order = self.col_order();
        let shown = Col::ALL.map(|col| self.col_shown(col));
        // Classic keeps the requested columns in both panes, including when one scrolls.
        let drop_type = self.pane.split && !theme::classic() && {
            let others = order
                .iter()
                .chain(&Col::OF_ZIP)
                .filter(|col| shown[**col as usize])
                .fold(px(0.), |sum, col| {
                    sum + layout::col_gap() + self.col_width(*col)
                });
            let pad = layout::row_pad_l() + layout::row_pad_r();
            self.measured.pane_width - layout::list_chrome() < pad + layout::name_min() + others
        };
        order
            .into_iter()
            .chain(Col::OF_ZIP)
            .filter(move |&col| shown[col as usize] && !(drop_type && col == Col::Type))
    }

    /// The columns after Name the list shows, left to right: the folder's in Details, those of
    /// the search results, none in the views that show names alone.
    pub(super) fn shown_columns(&self) -> Vec<Col> {
        if self.search.mode {
            vec![Col::Location, Col::Modified, Col::Size]
        } else if self.view_mode == ViewMode::Details {
            self.detail_columns().collect()
        } else {
            Vec::new()
        }
    }

    /// The fixed-width columns of the Details view or search results in this pane (`None` in the
    /// grid and the column view, whose rows span the list). `held_name` keeps an automatic Name
    /// width as it is (see `before_render`).
    pub(super) fn compute_columns(
        &mut self,
        held_name: Option<Pixels>,
        window: &Window,
    ) -> Option<layout::Columns> {
        self.details.numbers = None;
        self.details.dividers.clear();
        self.details.sorted = None;
        if !self.search.mode && self.view_mode != ViewMode::Details {
            self.details.fitted.fill(None);
            self.details.fit_stamp = None;
            return None;
        }
        if theme::classic() && crate::prefs::classic_numbers() {
            let digits = self.list_len().max(100).ilog10() + 1;
            self.details.numbers = Some(theme::s_8() * digits as f32);
        }
        let columns = self.shown_columns();
        self.auto_widths(&columns, window);
        let others: Vec<Pixels> = columns.iter().map(|&col| self.col_width(col)).collect();
        let mut cols = layout::columns(
            self.measured.pane_width - layout::list_chrome(),
            self.details.fitted[Col::Name as usize]
                .or(self.col_user_width(Col::Name))
                .or(held_name),
            &others,
        );
        if theme::classic() {
            cols.snap_to_pane(self.measured.pane_width, |w| window.pixel_snap(w));
            if self.details.style.sort.is_some() {
                let mut left = layout::row_pad_l();
                for col in std::iter::once(Col::Name).chain(columns) {
                    let width = if col == Col::Name {
                        cols.name
                    } else {
                        self.col_width(col)
                    };
                    let sorted = if self.search.mode {
                        self.search.sort.is_some_and(|s| {
                            matches!(
                                (s.column, col),
                                (SearchColumn::Name, Col::Name)
                                    | (SearchColumn::Location, Col::Location)
                                    | (SearchColumn::Modified, Col::Modified)
                                    | (SearchColumn::Size, Col::Size)
                            )
                        })
                    } else {
                        col.sort_column() == Some(self.sort.column)
                    };
                    if sorted {
                        self.details.sorted = Some((left, width));
                        break;
                    }
                    left += width + layout::col_gap();
                }
            }
            if self.details.style.vertical && crate::prefs::classic_dividers() {
                // The middle of each gap, aligned with the header's resize handles.
                let first = layout::row_pad_l() + layout::col_gap() / 2.;
                if let Some(width) = self.details.numbers {
                    self.details.dividers.push(first + width);
                }
                let mut left = first + cols.name;
                for width in others {
                    self.details.dividers.push(left);
                    left += layout::col_gap() + width;
                }
            }
        }
        Some(cols)
    }

    pub(super) fn sorted_column(&self) -> Option<gpui::Div> {
        let (left, width) = self.details.sorted?;
        Some(
            div()
                .absolute()
                .left(left)
                .w(width)
                .top_0()
                .bottom_0()
                .bg(self.details.style.sort?),
        )
    }

    /// Passive rules, behind the row wash; they take neither space nor pointer events.
    pub(super) fn row_dividers(&self) -> impl Iterator<Item = gpui::Div> + '_ {
        self.details.dividers.iter().enumerate().map(|(ix, &left)| {
            div()
                .debug_selector(move || format!("row-divider-{ix}"))
                .absolute()
                .left(left)
                .top_0()
                .bottom_0()
                .w(px(1.))
                .bg(self.details.style.rule())
        })
    }

    /// A number belongs to an item, never a group header or the "Similar results" separator.
    /// Item indexes already follow the filter and sort, but include collapsed sections.
    pub(super) fn row_number(&self, item: Option<usize>) -> Option<gpui::Div> {
        let width = self.details.numbers?;
        let number = item.map(|ix| {
            let mut number = ix + 1;
            if !self.search.mode
                && self.sections.any_collapsed()
                && let Some(groups) = self.groups()
            {
                number -= groups
                    .hidden
                    .iter()
                    .take_while(|r| r.end <= ix)
                    .map(|r| r.len())
                    .sum::<usize>();
            }
            number
        });
        Some(
            div()
                .debug_selector(move || {
                    number.map_or_else(|| "number-header".to_owned(), |n| format!("row-number-{n}"))
                })
                .w(width)
                .flex_none()
                .overflow_hidden()
                .text_right()
                .text_size(theme::fs_column())
                .text_color(
                    self.details
                        .style
                        .number_fg
                        .unwrap_or_else(theme::text_subtle),
                )
                .when_some(self.details.style.number_bg, |d, c| d.bg(c))
                .child(number.map_or_else(|| "#".to_owned(), |n| n.to_string())),
        )
    }

    /// Width of `col` as laid out now (Name's follows the pane until the user sizes it).
    pub(super) fn column_width(&self, col: Col) -> Pixels {
        match (col, self.measured.cols) {
            (Col::Name, Some(cols)) => cols.name,
            _ => self.col_width(col),
        }
    }

    /// Whether the list can still scroll sideways toward its start (`toward_start`) or its end:
    /// Details columns wider than the pane scroll that way, the List view's columns and the column
    /// view's levels. A touchpad's sideways swipe scrolls such a list until its end, then goes
    /// back or forward.
    pub(crate) fn can_scroll_sideways(&self, toward_start: bool) -> bool {
        let handle = if let Some(strip) = self.strip_scroll() {
            strip.clone()
        } else if self.measured.cols.is_some() || self.flow_active() {
            self.header_list()
        } else {
            return false;
        };
        let (at, max) = (handle.offset().x, handle.max_offset().x);
        if toward_start {
            at < px(-0.5)
        } else {
            -at < max - px(0.5)
        }
    }

    /// The scroll handle of the list under the header (search results or the folder's list).
    fn header_list(&self) -> gpui::ScrollHandle {
        let handle = if self.search.mode {
            &self.search.scroll
        } else {
            &self.scroll
        };
        handle.0.borrow().base_handle.clone()
    }

    // ───────────────────────── Header ─────────────────────────

    #[expect(
        clippy::too_many_lines,
        reason = "one header row: every column's label, sort arrow and resize handle"
    )]
    pub(super) fn render_header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        // The columns, laid out like the rows below (same padding and gaps). What's right of them
        // is blank, like the list.
        let row = div()
            .flex()
            .flex_none()
            .h_full()
            .items_center()
            .pl(layout::row_pad_l())
            .pr(layout::row_pad_r())
            .gap(layout::col_gap())
            // Thin line between header and list to give the columns structure. It belongs to the
            // row, so it scrolls with the columns like the rows' own washes do; the minimum width
            // keeps it running to the pane's right edge while everything fits.
            .border_b_1()
            .border_color(theme::line())
            .min_w(self.measured.pane_width);
        let row = if self.search.mode {
            // Search results start in relevance order; a click on a header sorts them.
            row.child(
                self.name_header(
                    self.search_header_cell(SearchColumn::Name, t!("col.name").into_owned(), cx)
                        .flex_1()
                        .min_w_0()
                        .into_any_element(),
                    cx,
                ),
            )
            .child(
                self.resizable(
                    self.search_header_cell(
                        SearchColumn::Location,
                        t!("col.location").into_owned(),
                        cx,
                    )
                    .w(self.col_width(Col::Location))
                    .flex_none(),
                    Col::Location,
                    cx,
                ),
            )
            .child(
                self.resizable(
                    self.search_header_cell(
                        SearchColumn::Modified,
                        t!("col.modified").into_owned(),
                        cx,
                    )
                    .w(self.col_width(Col::Modified))
                    .flex_none(),
                    Col::Modified,
                    cx,
                ),
            )
            .child(
                self.resizable(
                    self.search_header_cell(SearchColumn::Size, t!("col.size").into_owned(), cx)
                        .w(self.col_width(Col::Size))
                        .flex_none()
                        .justify_end(),
                    Col::Size,
                    cx,
                ),
            )
        } else {
            let name = self.header_cell(Col::Name, cx);
            let cells: Vec<AnyElement> = self
                .detail_columns()
                .map(|col| self.header_cell(col, cx))
                .collect();
            row.child(self.name_header(name, cx)).children(cells)
        };
        let header = div()
            .id("details-header")
            .debug_selector(|| "details-header-box".to_owned())
            .flex()
            .flex_none()
            .h(theme::h_header())
            // Clipped where the rows are, at the list's left edge and 8 px short of its right one,
            // so the columns slide into the inset together with the rows; they start at the
            // inset when not scrolled.
            .pl(self.measured.row_inset())
            .mr(self.measured.cols.map_or_else(theme::s_8, |c| c.right))
            .overflow_hidden()
            .text_size(theme::fs_column())
            .text_color(theme::heading_ink())
            .when(theme::classic_sheets(), |d| d.bg(theme::list_paper(true)))
            // Moved with the list when it scrolls sideways (see `SideScroll`).
            .child(SideScroll {
                child: row.into_any_element(),
                handle: self.header_list(),
                seen: Rc::clone(&self.measured.header_x),
                content: None,
            })
            // Right-click anywhere on the header, the blank part too: which columns to show.
            .when(!self.search.mode, |d| {
                d.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_header_menu(e.position, window, cx);
                        window.prevent_default();
                    }),
                )
            })
            .into_any_element();
        // The offset is clamped before anything reads it (see `SideScroll`).
        SideScroll {
            child: header,
            handle: self.header_list(),
            seen: Rc::default(),
            content: self.measured.cols.map(|c| c.row + c.inset + c.gutter),
        }
        .into_any_element()
    }

    /// The Name column's header: the select-all checkbox, room for the icon (and the tree's
    /// chevron), then `label`, with the column's divider on its right edge.
    fn name_header(&self, label: AnyElement, cx: &mut Context<Self>) -> AnyElement {
        self.resizable(
            div()
                .w(self.column_width(Col::Name))
                .flex_none()
                .h_full()
                .flex()
                .items_center()
                .gap(layout::col_gap())
                .children(self.row_number(None))
                .when(self.display.show_checkboxes, |d| {
                    d.child(self.header_checkbox(cx))
                })
                .child(div().w(self.name_lead_width()).flex_none())
                .child(label),
            Col::Name,
            cx,
        )
        .into_any_element()
    }

    /// A header of the search results: the label, and the sort arrow when the results are ordered
    /// by it. Clicking sorts (see `click_search_header`). The caller sets the width.
    fn search_header_cell(
        &self,
        column: SearchColumn,
        label: String,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let active = self.search.sort.filter(|s| s.column == column);
        let label: SharedString = label.into();
        div()
            .id(("search-header", column as usize))
            .debug_selector(move || format!("search-header-{}", column.key()))
            .a11y_column_header(label.clone(), active.map(|s| s.ascending))
            .flex()
            .h_full()
            .items_center()
            .gap(theme::s_4())
            .when(active.is_some(), |d| {
                d.text_color(theme::text()).font_weight(theme::FW_STRONG)
            })
            .child(div().min_w_0().truncate().child(label))
            .children(active.map(|s| {
                // Same arrow as the Details headers: up for ascending.
                svg()
                    .path(Icon::ChevronRight.path())
                    .size(theme::icon_sm())
                    .flex_none()
                    .text_color(theme::text_muted())
                    .with_transformation(gpui::Transformation::rotate(gpui::radians(
                        if s.ascending {
                            -std::f32::consts::FRAC_PI_2
                        } else {
                            std::f32::consts::FRAC_PI_2
                        },
                    )))
            }))
            .cursor_pointer()
            .hover(|s| s.text_color(theme::text()))
            .tooltip_below(t!("col.sort_hint").into_owned())
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.click_search_header(column, cx);
            }))
    }

    fn header_cell(&self, col: Col, cx: &mut Context<Self>) -> AnyElement {
        // Not a place to sort by where the folder can't be (a server has no created time).
        let sort_column = col.sort_column().filter(|c| self.sort_offered(*c));
        let key = sort_column.and_then(|c| self.sort.key_of(c));
        let primary = key.is_some_and(|(ix, _)| ix == 0);
        let several = self.sort.key_count() > 1;
        // Sort direction: small arrow from the same icon set (up for ascending), and the key's
        // place when sorting by more than one column.
        let arrow = key.map(|(_, ascending)| {
            svg()
                .path(Icon::ChevronRight.path())
                .size(theme::icon_sm())
                .flex_none()
                .text_color(theme::text_muted())
                .with_transformation(gpui::Transformation::rotate(gpui::radians(if ascending {
                    -std::f32::consts::FRAC_PI_2
                } else {
                    std::f32::consts::FRAC_PI_2
                })))
        });
        let place = key.filter(|_| several).map(|(ix, _)| {
            div()
                .flex_none()
                .text_size(theme::fs_11())
                .text_color(theme::text_subtle())
                .child((ix + 1).to_string())
        });
        let label: SharedString = col.label().into_owned().into();
        let order = self.col_order();
        let cell = div()
            .id(("details-header", col as usize))
            .debug_selector(move || format!("details-header-{}", col.key()))
            .a11y_column_header(label.clone(), key.map(|(_, ascending)| ascending))
            .flex()
            .h_full()
            .items_center()
            .gap(theme::s_4())
            .when(key.is_some(), |d| d.text_color(theme::text()))
            .when(primary && !theme::classic(), |d| d.font_weight(theme::FW_STRONG))
            .child(div().min_w_0().truncate().child(label.clone()))
            .children(arrow)
            .children(place)
            .when_some(sort_column, |d, column| {
                d.cursor_pointer()
                    .hover(|s| s.text_color(theme::text()))
                    .tooltip_below(t!("col.sort_hint").into_owned())
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        let sort = if e.modifiers().shift {
                            this.sort.shift_toggled(column)
                        } else {
                            this.sort.toggled(column)
                        };
                        this.set_sort(sort, cx);
                    }))
            })
            // Reordering: drag any header but Name, and those of a zip, onto another.
            .when(Col::MOVABLE.contains(&col), |d| {
                d.on_drag(DraggedHeader(col), move |_, _, _, cx| {
                    cx.new(|_| HeaderGhost(label.clone()))
                })
            })
            .drag_over::<DraggedHeader>(move |style, dragged, _, _| {
                // A line where the column will land: before this one when moving left, after it
                // when moving right.
                match drop_side(dragged.0, col, &order) {
                    Some(true) => style.border_r_2().border_color(theme::signal()),
                    Some(false) => style.border_l_2().border_color(theme::signal()),
                    None => style,
                }
            })
            .on_drop(cx.listener(move |this, dragged: &DraggedHeader, _, cx| {
                this.move_column(dragged.0, col, cx);
            }));
        if col == Col::Name {
            // The label part of the Name header (see `name_header`).
            return cell.flex_1().min_w_0().into_any_element();
        }
        let cell = cell.w(self.col_width(col)).flex_none();
        let cell = if matches!(col, Col::Size | Col::Packed | Col::Ratio) {
            cell.justify_end()
        } else {
            cell
        };
        self.resizable(cell, col, cx).into_any_element()
    }

    /// A header was dropped on `target`: move `moved` there and save the order, for the folder
    /// shown while it remembers its view (#1020), otherwise app-wide.
    fn move_column(&mut self, moved: Col, target: Col, cx: &mut Context<Self>) {
        let current = self.col_order();
        let order = crate::prefs::reordered(current, moved, target);
        if order == current {
            return;
        }
        log::info!("column order: {order:?}");
        if let Some(columns) = self.own_columns_mut() {
            columns.set_order(order);
            self.remember_columns(cx);
            cx.notify();
            return;
        }
        crate::settings::SettingsStore::global(cx).update(cx, |store, cx| {
            store.update(|st| st.column_order = crate::prefs::order_keys(&order), cx);
        });
    }

    /// Sizes `col` (`None`: its default) while it is dragged or fitted: the folder's own column
    /// while it remembers its view (#732), otherwise the app-wide one every window draws.
    fn size_column(&mut self, col: Col, width: Option<Pixels>, cx: &mut Context<Self>) {
        self.details.manual[col as usize] = width.is_some();
        self.details.fitted[col as usize] = None;
        if width.is_none() {
            self.details.fit_stamp = None;
        }
        if let Some(columns) = self.own_columns_mut() {
            columns.set_width(col, width);
            cx.notify();
        } else {
            crate::prefs::set_width(col, width, cx);
        }
        self.details.resized = true;
    }

    /// After resizing: save the widths, for the folder shown while it remembers its view, or to
    /// settings (shared by all windows).
    pub(crate) fn save_column_widths(&mut self, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.details.resized) {
            return;
        }
        // The folder has columns of its own only while it remembers its view (`size_column`).
        if self.folder_columns().is_some() {
            log::info!("column widths for the folder shown");
            self.remember_columns(cx);
            return;
        }
        log::info!(
            "column widths: {:?}",
            Col::ALL.map(crate::prefs::stored_width)
        );
        crate::prefs::save_widths(cx);
    }

    /// A divider was double-clicked, or "Size column to fit" chosen on the header's menu (#1398):
    /// fit `col` to what the visible rows show in it (and its header), like Explorer; with nothing
    /// to measure, back to its default width.
    pub(crate) fn autofit_column(&mut self, col: Col, window: &Window, cx: &mut Context<Self>) {
        let width = self.content_width(col, window);
        log::info!("column fit: {col:?} {width:?}");
        self.size_column(col, width, cx);
        self.save_column_widths(cx);
    }

    /// Ctrl+numpad plus: fit every column of the Details view (or of the search results) to its
    /// content. Elsewhere the key passes on.
    pub(super) fn fit_columns(
        &mut self,
        _: &super::FitColumns,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.fit_all_columns(window, cx) {
            cx.propagate();
        }
    }

    /// Fits each shown column as a double-click on its divider does (the same measuring, so
    /// bounded to the rows on screen), saving the widths once. Returns false where there is no
    /// header to fit.
    pub(crate) fn fit_all_columns(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        if self.failed.is_some() || !(self.search.mode || self.view_mode == ViewMode::Details) {
            return false;
        }
        // Without rows nothing is measured: the columns stay as they are.
        let fitted: Vec<(Col, Pixels)> = std::iter::once(Col::Name)
            .chain(self.shown_columns())
            .filter_map(|col| Some((col, self.content_width(col, window)?)))
            .collect();
        log::info!("column fit all: {fitted:?}");
        for (col, width) in fitted {
            self.size_column(col, Some(width), cx);
        }
        self.save_column_widths(cx);
        true
    }

    /// The width `col` needs for its header and the rows on screen (`None` without rows).
    fn content_width(&self, col: Col, window: &Window) -> Option<Pixels> {
        let measure = |text: &str, size: Pixels, weight: gpui::FontWeight| {
            text_width(window, text, size, weight)
        };
        let text_w = |text: &str, size: Pixels| measure(text, size, gpui::FontWeight::NORMAL);
        let widths = if self.search.mode {
            self.search_cell_widths(col, &text_w)?
        } else {
            self.detail_cell_widths(col, &text_w)?
        };
        if widths.is_empty() {
            return None;
        }
        // The header: its label (semibold, as the primary sort key draws it) with room for the
        // sort arrow and the key's place.
        let mut header = if self.details.style.ignore_headers {
            theme::s_8()
        } else {
            measure(&col.label(), theme::fs_column(), theme::FW_STRONG)
                + (theme::s_4() + theme::icon_sm()) * 2.
        };
        if col == Col::Name {
            header += self.name_lead(self.tree_active().then_some(0));
        }
        // A little air so subpixel rounding never truncates the widest text.
        let widest = widths.into_iter().fold(header, Ord::max);
        let margin = if col == Col::Name {
            self.name_margin()
        } else {
            px(0.)
        };
        Some((widest + theme::s_4() + margin).ceil())
    }

    pub(super) fn name_margin(&self) -> Pixels {
        theme::scaled_px(self.details.style.margin as f32)
    }

    /// What comes before the name text in the Name column: the number, checkbox, tree's indent
    /// and chevron at `depth`, and icon. Used for both autofit and marquee hit testing.
    pub(super) fn name_lead(&self, depth: Option<u16>) -> Pixels {
        let mut w = theme::icon() + layout::col_gap();
        if let Some(width) = self.details.numbers {
            w += width + layout::col_gap();
        }
        if self.display.show_checkboxes {
            w += theme::icon() + layout::col_gap();
        }
        if let Some(depth) = depth {
            w += theme::tree_indent() * f32::from(depth) + theme::tree_chevron() + theme::s_4();
        }
        w
    }

    /// A date as its column shows it (full date-times, or short forms like "Today 07:49"),
    /// formatted once a minute at most (see [`DateTexts`]).
    pub(super) fn date_text(&self, time: Option<SystemTime>, full: bool) -> SharedString {
        let Some(time) = time else {
            return self.details.style.cell_date.clone();
        };
        self.details
            .dates
            .borrow_mut()
            .text(time, full, self.services.shell.as_ref())
    }

    fn column_date(&self, time: Option<SystemTime>, width: Pixels) -> SharedString {
        let full = crate::prefs::full_dates();
        if theme::classic()
            && full
            && width >= theme::scaled_px(150.)
            && let Some(time) = time
        {
            return self.details.dates.borrow_mut().formatted(
                time,
                DateStyle::Precise,
                self.services.shell.as_ref(),
            );
        }
        self.date_text(time, full)
    }

    fn type_text(&self, entry: &Entry) -> SharedString {
        let fallback = &self.details.style.cell_type;
        if !fallback.is_empty() && !entry.is_dir_like() && entry.extension().is_empty() {
            return fallback.clone();
        }
        arke_core::format::type_label(entry).into()
    }

    /// Widths of `col`'s cells in the Details rows on screen, measured with `text_w`.
    fn detail_cell_widths(
        &self,
        col: Col,
        text_w: &dyn Fn(&str, Pixels) -> Pixels,
    ) -> Option<Vec<Pixels>> {
        let view = self.view()?;
        let tree = self.tree_active();
        let mut widths = Vec::new();
        for row in self.rows_on_screen(&self.scroll) {
            let Some(ix) = self.item_at_row(row) else {
                continue;
            };
            let Some(entry) = view.get(ix) else {
                break;
            };
            widths.push(if col == Col::Name {
                let depth = tree.then(|| self.tree_row(ix).depth);
                // Room for a compare badge ("Only here", "Newer"…) after the name.
                let badge = self
                    .compare_mark(&entry.name)
                    .map_or(px(0.), |_| theme::s_12() + crate::theme::scaled_px(64.));
                self.name_lead(depth) + self.cell_text_width(col, entry, text_w) + badge
            } else {
                self.cell_text_width(col, entry, text_w)
            });
        }
        Some(widths)
    }

    /// Width of the text `entry`'s Details cell in `col` shows, measured with `text_w` in the
    /// cell's font size (the Name column's text alone, without what comes before it).
    pub(super) fn cell_text_width(
        &self,
        col: Col,
        entry: &Entry,
        text_w: &dyn Fn(&str, Pixels) -> Pixels,
    ) -> Pixels {
        match col {
            Col::Name => text_w(&self.shown_name_of(entry), theme::fs_list()),
            Col::Modified | Col::Created => {
                let time = if col == Col::Modified {
                    entry.modified
                } else {
                    entry.created
                };
                text_w(
                    &self.column_date(time, self.col_width(col)),
                    theme::fs_column(),
                )
            }
            Col::Size => {
                let text = super::view::cells::size_text(
                    entry,
                    self.folder_size(&entry.name),
                    &self.details.style.cell_size,
                )
                .0;
                text_w(&text, theme::fs_list())
            }
            Col::Type => text_w(&self.type_text(entry), theme::fs_column()),
            Col::Extension => text_w(&shown_extension(entry), theme::fs_column()),
            // Permissions are always nine letters, in the monospace font: the column's own width.
            Col::Attributes if entry.mode != 0 => theme::col_permissions(),
            Col::Attributes => text_w(entry.attributes_shown(), theme::fs_column()),
            Col::LinkTarget => match self.details.link_targets.targets.get(&entry.name) {
                Some(LinkState::Known(target)) => text_w(target, theme::fs_column()),
                _ => px(0.),
            },
            Col::Dimensions => text_w(&self.dimensions_text(entry), theme::fs_column()),
            Col::Length => text_w(&self.length_text(entry), theme::fs_column()),
            Col::Packed => text_w(&self.packed_text(entry), theme::fs_list()),
            Col::Ratio => text_w(&self.ratio_text(entry), theme::fs_list()),
            // Only search results have it.
            Col::Location => px(0.),
        }
    }

    /// Widths of `col`'s cells in the search results on screen, measured with `text_w`.
    fn search_cell_widths(
        &self,
        col: Col,
        text_w: &dyn Fn(&str, Pixels) -> Pixels,
    ) -> Option<Vec<Pixels>> {
        let results = self.search.results.as_ref()?;
        let mut widths = Vec::new();
        let base = self.search_in_name().map(std::path::PathBuf::from);
        // "Similar results" is a row of its own (`explorer/similar.rs`), not a hit.
        let similar = self.similar_row().map(|(at, _)| at);
        for row in self.rows_on_screen(&self.search.scroll) {
            let Some(ix) = super::similar::hit_at_row(row, similar) else {
                continue;
            };
            let Some(hit) = results.hits.get(ix) else {
                break;
            };
            let entry = &hit.entry;
            widths.push(match col {
                Col::Name => self.name_lead(None) + self.cell_text_width(col, entry, text_w),
                Col::Modified => text_w(&self.date_text(entry.modified, true), theme::fs_column()),
                Col::Location => text_w(
                    &super::view::cells::hit_location(base.as_deref(), hit),
                    theme::fs_column(),
                ),
                Col::Size => text_w(
                    &super::view::cells::size_text(
                        entry,
                        self.hit_size(hit),
                        &self.details.style.cell_size,
                    )
                    .0,
                    theme::fs_list(),
                ),
                _ => px(0.),
            });
        }
        Some(widths)
    }

    /// Indexes of the list rows (group headers included) that are on screen in the list
    /// scrolled by `handle`.
    pub(super) fn rows_on_screen(
        &self,
        handle: &gpui::UniformListScrollHandle,
    ) -> std::ops::Range<usize> {
        let row = self.laid_out_row_height();
        let top = -handle.0.borrow().base_handle.offset().y;
        let height = self.list_bounds.get().size.height;
        // Row counts on screen, never negative.
        let (first, last) = (
            (top / row).floor().max(0.) as usize,
            ((top + height) / row).ceil().max(0.) as usize,
        );
        first..last
    }

    // ───────────────────────── Cells ─────────────────────────

    /// A Details row's cells after Name, in the header's order.
    pub(super) fn detail_cells(
        &self,
        entry: &Entry,
        words: Option<&arke_core::name_words::NameWords>,
        ink: Option<gpui::Hsla>,
    ) -> Vec<AnyElement> {
        self.detail_columns()
            .map(|col| {
                let width = self.col_width(col);
                match col {
                    Col::Modified | Col::Created => {
                        let time = if col == Col::Modified {
                            entry.modified
                        } else {
                            entry.created
                        };
                        let text = self.column_date(time, width);
                        date_cell(text, width)
                            .when_some(ink, |d, c| d.text_color(c))
                            .into_any_element()
                    }
                    Col::Size => size_cell(
                        entry,
                        self.folder_size(&entry.name),
                        width,
                        &self.details.style.cell_size,
                    )
                    .when_some(ink, |d, c| d.text_color(c))
                    .into_any_element(),
                    Col::Type => text_cell(col, width, ink, self.type_text(entry)),
                    Col::Extension => text_div(col, width, ink)
                        .when(self.details.style.light_ext && words.is_none(), |d| {
                            d.opacity(0.65)
                        })
                        .child(super::view::decor::extension_text(
                            entry,
                            words,
                            self.details.style.mark,
                        ))
                        .into_any_element(),
                    // In the UI font a dash is narrow, and `rw-------` reads as a short smudge.
                    Col::Attributes if entry.mode != 0 => text_div(col, width, ink)
                        .child(entry.attributes_shown())
                        .font_family(theme::mono_font())
                        .into_any_element(),
                    Col::Attributes => text_cell(col, width, ink, entry.attributes_shown()),
                    Col::LinkTarget => self.link_target_cell(entry, width, ink),
                    Col::Dimensions => text_cell(col, width, ink, self.dimensions_text(entry)),
                    Col::Length => text_cell(col, width, ink, self.length_text(entry)),
                    Col::Packed => number_cell(col, width, ink, self.packed_text(entry)),
                    Col::Ratio => number_cell(col, width, ink, self.ratio_text(entry)),
                    // Never listed after Name (Location only exists in search results).
                    Col::Name | Col::Location => div().into_any_element(),
                }
            })
            .collect()
    }

    fn link_target_cell(
        &self,
        entry: &Entry,
        width: Pixels,
        ink: Option<gpui::Hsla>,
    ) -> AnyElement {
        let state = entry
            .is_link()
            .then(|| self.details.link_targets.targets.get(&entry.name))
            .flatten();
        match state {
            Some(LinkState::Known(target)) => {
                text_cell(Col::LinkTarget, width, ink, target.clone())
            }
            Some(LinkState::Reading) => div()
                .w(width)
                .flex_none()
                .text_size(theme::fs_column())
                .text_color(theme::text_subtle())
                .child("…")
                .into_any_element(),
            Some(LinkState::Unreadable) | None => text_cell(Col::LinkTarget, width, ink, ""),
        }
    }

    // ───────────────────────── Link targets ─────────────────────────

    /// Before each render: with the Link target column on, read the targets of links in a new or
    /// changed listing on a background thread.
    pub(super) fn sync_link_targets(&mut self) {
        if !self.col_shown(Col::LinkTarget)
            || self.view_mode != ViewMode::Details
            || self.search.mode
        {
            return;
        }
        let Some(model) = &self.model else { return };
        let seen = (model.generation, model.version, self.tree_revision());
        if self.details.link_targets.seen == Some(seen) {
            return;
        }
        let links = &mut self.details.link_targets;
        links.seen = Some(seen);
        if links.generation != Some(model.generation) {
            links.generation = Some(model.generation);
            links.targets.clear();
        }
        // The Details tree's nested rows too (named by relative path, so `dir.join` still works).
        let entries = self
            .tree_view()
            .unwrap_or_else(|| Arc::clone(&model.entries));
        let links = &mut self.details.link_targets;
        let missing: Vec<Arc<str>> = entries
            .iter()
            .filter(|e| e.is_link() && !links.targets.contains_key(&e.name))
            .map(|e| Arc::clone(&e.name))
            .collect();
        if missing.is_empty() {
            return;
        }
        for name in &missing {
            links.targets.insert(Arc::clone(name), LinkState::Reading);
        }
        let fs = Arc::clone(&self.services.fs);
        let tx = self.events_tx.clone();
        let dir = model.path.clone();
        let generation = model.generation;
        spawn_thread("link-targets", move || {
            let found = missing
                .into_iter()
                .map(|name| {
                    let target = fs.read_link(&dir.join(&*name)).ok();
                    (name, target)
                })
                .collect();
            let _ = tx.send(AppEvent::LinkTargets { generation, found });
        });
    }

    pub(super) fn handle_link_targets(
        &mut self,
        generation: Gen,
        found: Vec<(Arc<str>, Option<PathBuf>)>,
        cx: &mut Context<Self>,
    ) {
        if self.details.link_targets.generation != Some(generation) {
            return;
        }
        self.details.fit_stamp = None;
        for (name, target) in found {
            let state = target.map_or(LinkState::Unreadable, |t| {
                LinkState::Known(t.display().to_string().into())
            });
            self.details.link_targets.targets.insert(name, state);
        }
        cx.notify();
    }

    /// The Link target column's text for `entry`, which a screen reader reads with its row as it
    /// reads the other columns: the target once read.
    pub(super) fn link_target_text(&self, entry: &Entry) -> Option<SharedString> {
        match self.details.link_targets.targets.get(&entry.name) {
            Some(LinkState::Known(target)) if entry.is_link() => Some(target.clone()),
            _ => None,
        }
    }

    /// Tests: each header column's left edge and width, in window coordinates.
    #[cfg(test)]
    pub(crate) fn header_columns_for_test(&self) -> Vec<(Col, Pixels, Pixels)> {
        self.header_cells()
    }

    /// The column of the Details header under window x `x`, the gap after it included; `None`
    /// past the last one (#1398: what "Size column to fit" sizes).
    pub(crate) fn header_column_at(&self, x: Pixels) -> Option<Col> {
        self.header_cells()
            .into_iter()
            .find(|&(_, left, width)| x >= left && x < left + width + layout::col_gap())
            .map(|(col, ..)| col)
    }

    /// Each header column with its left edge (window x, scrolled sideways as drawn) and width.
    fn header_cells(&self) -> Vec<(Col, Pixels, Pixels)> {
        let mut left = self.list_bounds.get().left()
            + self.measured.row_inset()
            + layout::row_pad_l()
            + self.measured.header_x.get().unwrap_or_default();
        std::iter::once(Col::Name)
            .chain(self.shown_columns())
            .map(|col| {
                let width = self.column_width(col);
                let at = left;
                left += width + layout::col_gap();
                (col, at, width)
            })
            .collect()
    }

    /// Tests: the Details row's width (`None` where rows span the list).
    #[cfg(test)]
    pub(crate) fn row_width_for_test(&self) -> Option<Pixels> {
        self.measured.cols.map(|c| c.row)
    }
}

/// Which edge of `target` the drop line goes on for `moved` in the columns' `order`: `Some(true)`
/// right, `Some(false)` left, `None` when dropping it on itself.
fn drop_side(moved: Col, target: Col, order: &[Col]) -> Option<bool> {
    if moved == target {
        return None;
    }
    if target == Col::Name {
        return Some(true);
    }
    let at = |c: Col| order.iter().position(|o| *o == c);
    // Not beside a column that isn't in the order: a zip's own stay last.
    Some(at(moved)? < at(target)?)
}

#[derive(Clone, Copy, Eq, Hash, PartialEq)]
enum DateStyle {
    Short,
    Full,
    Precise,
}

/// Date texts as the date columns show them, kept for the minute they were made in. Drawing a
/// frame used to format every date on screen again: a few Win32 time conversions per cell (one
/// of them for the current time) and a translation.
#[derive(Default)]
pub(super) struct DateTexts {
    /// The minute (UTC, since 1970) and the language the texts were made in. A short form
    /// ("Today 07:49") changes when the local day does, and local midnight always falls on a
    /// minute boundary (time zone offsets are whole minutes), so it can't change within one.
    made: Option<(u64, String)>,
    texts: HashMap<(SystemTime, DateStyle), SharedString>,
}

impl DateTexts {
    /// Most texts kept: scrolling through a big folder within a minute starts over past this.
    const MAX: usize = 4096;

    pub(super) fn text(
        &mut self,
        time: SystemTime,
        full: bool,
        shell: &dyn crate::shell::Shell,
    ) -> SharedString {
        self.formatted(
            time,
            if full {
                DateStyle::Full
            } else {
                DateStyle::Short
            },
            shell,
        )
    }

    fn formatted(
        &mut self,
        time: SystemTime,
        style: DateStyle,
        shell: &dyn crate::shell::Shell,
    ) -> SharedString {
        let minute = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs() / 60);
        let fresh = {
            let locale = rust_i18n::locale();
            self.made
                .as_ref()
                .is_some_and(|(m, l)| *m == minute && **l == *locale)
        };
        if !fresh {
            self.texts.clear();
            self.made = Some((minute, rust_i18n::locale().to_string()));
        }
        if let Some(text) = self.texts.get(&(time, style)) {
            return text.clone();
        }
        if self.texts.len() >= Self::MAX {
            self.texts.clear();
        }
        let text = SharedString::from(match style {
            DateStyle::Short => shell.format_time_short(time),
            DateStyle::Full => shell.format_time(time),
            DateStyle::Precise => shell.format_time_precise(time),
        });
        self.texts.insert((time, style), text.clone());
        text
    }
}

/// Text in a column `width` wide.
fn text_cell(
    col: Col,
    width: Pixels,
    ink: Option<gpui::Hsla>,
    text: impl Into<SharedString>,
) -> AnyElement {
    text_div(col, width, ink)
        .child(text.into())
        .into_any_element()
}

/// A cell that reads like the Size column's: numbers, at its right edge.
fn number_cell(col: Col, width: Pixels, ink: Option<gpui::Hsla>, text: String) -> AnyElement {
    text_div(col, width, ink)
        .child(text)
        .text_size(theme::fs_list())
        .text_right()
        .into_any_element()
}

/// [`text_cell`] before it is drawn, for a cell styled further.
fn text_div(col: Col, width: Pixels, ink: Option<gpui::Hsla>) -> gpui::Div {
    div()
        .debug_selector(move || format!("cell-{}", col.key()))
        .w(width)
        .flex_none()
        .truncate()
        .text_size(theme::fs_column())
        .text_color(ink.unwrap_or_else(|| theme::column_ink().into()))
}

/// Width of `text` drawn in the UI font at `size` and `weight`.
pub(super) fn text_width(
    window: &Window,
    text: &str,
    size: Pixels,
    weight: gpui::FontWeight,
) -> Pixels {
    if text.is_empty() {
        return px(0.);
    }
    let run = gpui::TextRun {
        len: text.len(),
        font: theme::ui_font_at(weight),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(SharedString::from(text.to_owned()), size, &[run], None)
        .width
}

/// The extension as written in the name (".JPG", or "JPG" in Classic's separate column);
/// empty for folders and names without one.
pub(super) fn shown_extension(entry: &Entry) -> SharedString {
    if entry.extension().is_empty() {
        return SharedString::default();
    }
    entry.name.rfind('.').map_or_default(|dot| {
        SharedString::from(entry.name[dot + usize::from(theme::classic())..].to_owned())
    })
}

impl Explorer {
    /// `cell` with its column's divider on its right edge: dragging it sizes `col` (the columns
    /// to its right move along), double-clicking fits it to its content.
    fn resizable<E: ParentElement + Styled>(&self, cell: E, col: Col, cx: &mut Context<Self>) -> E {
        cell.relative().child(self.column_resize_handle(col, cx))
    }

    /// Divider on a column header's right edge, in the gap to the next column (or the row's
    /// padding after the last one): drag to resize, double-click to fit the content.
    fn column_resize_handle(&self, col: Col, cx: &mut Context<Self>) -> impl IntoElement {
        // Columns are 12 px apart: the divider sits in the middle, 8 px wide for an easy grab.
        let hit = div()
            .absolute()
            .top_0()
            .bottom_0()
            .right(if theme::classic() {
                -(layout::col_gap() + theme::s_8()) / 2.
            } else {
                px(-10.)
            })
            .w(theme::s_8())
            .flex()
            .justify_center();
        let line = div()
            .w(px(1.))
            .h(crate::theme::scaled_px(14.))
            .my_auto()
            .bg(theme::line());
        let dragging = self.details.drag.is_some_and(|d| d.0 == col);
        Splitter::new(("col-resize", col as usize), gpui::CursorStyle::ResizeLeftRight)
            .look(Look::Subtle)
            .dragging(dragging)
            .on_start(cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                log::info!("column resize start: {col:?}");
                this.activate_on_press(cx);
                this.details.drag = Some((col, e.position.x, this.column_width(col)));
            }))
            .on_double_click(cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                this.activate_on_press(cx);
                this.autofit_column(col, window, cx);
            }))
            // The column's left edge stays put; its right edge moves as far as the cursor did since
            // the press, so it neither jumps to the cursor nor lags behind it.
            .on_drag(cx.listener(move |this, e: &gpui::MouseMoveEvent, _, cx| {
                if let Some((c, from, start)) = this.details.drag
                    && c == col
                {
                    this.size_column(col, Some(start + e.position.x - from), cx);
                    cx.notify();
                }
            }))
            .on_end(cx.listener(|this, _: &DragEnd, _, cx| {
                if this.details.drag.take().is_some() {
                    this.save_column_widths(cx);
                    cx.notify();
                }
            }))
            .render(hit, line)
    }
}

/// The shortcut arrow where Arke draws it (symlinks, junctions, and a shortcut that shows its
/// target's thumbnail), over the icon's bottom-left corner, `icon` being the icon's size. It looks
/// like the shell's overlay, which the icons of `.lnk` files have in them: the same shape, colors,
/// corner and size, so the two don't differ side by side.
pub(crate) fn with_link_badge(visual: AnyElement, icon: Pixels) -> AnyElement {
    div()
        .relative()
        .flex_none()
        .child(visual)
        .child(link_arrow(icon))
        .into_any_element()
}

/// [`with_link_badge`]'s arrow, in the bottom-left corner of what it is put in.
pub(super) fn link_arrow(icon: Pixels) -> gpui::Div {
    let overlay = arke_core::thumbs::link_overlay_side(f32::from(icon));
    // Two fifths, as Windows' arrow has of its overlay, and the blank edge of these drawings.
    let size = px(overlay * 0.41 * 16. / 14.).max(crate::theme::scaled_px(9.));
    let layer = |path: Icon, color: gpui::Rgba| {
        svg()
            .absolute()
            .top_0()
            .left_0()
            .size(size)
            .path(path.path())
            .text_color(color)
    };
    div()
        .absolute()
        // Out by the drawings' blank edge: the plate sits in the corner, as the overlay's does.
        .left(-(size / 16.))
        .bottom(-(size / 16.))
        .size(size)
        .child(layer(Icon::LinkBadgeFill, theme::link_plate()))
        .child(layer(Icon::LinkBadgeFrame, theme::link_edge()))
        .child(layer(Icon::LinkBadgeArrow, theme::link_arrow()))
}

/// Sideways scrolling of the Details header, in two parts that share the list's `ScrollHandle`.
///
/// With `content` set it wraps the whole header and, before anything is laid out under it,
/// clamps the handle's offset to the range the list will have this frame: `content` (the row plus
/// the inset before it and the blank strip after it) less the header's own width, which is the
/// list's width less its right padding. Without `content` it wraps the row and moves it by the handle's
/// offset, which is therefore already the one the list will use: header and rows can never differ,
/// whatever a wheel overshot or however the columns and the pane just changed, and the element
/// tree keeps its order (the header stays before the rows for screen readers and focus).
struct SideScroll {
    child: AnyElement,
    handle: gpui::ScrollHandle,
    /// Receives the offset the row was drawn at (tests read it).
    seen: Rc<std::cell::Cell<Option<Pixels>>>,
    content: Option<Pixels>,
}

impl gpui::Element for SideScroll {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<gpui::ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) -> (gpui::LayoutId, ()) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<Pixels>,
        (): &mut (),
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        if let Some(content) = self.content {
            // Rounded like GPUI rounds a scroll range, so both clamp to the same value.
            let range = ((content - bounds.size.width).max(px(0.)) * 100.).round() / 100.;
            let at = self.handle.offset();
            if at.x < -range || at.x > px(0.) {
                self.handle
                    .set_offset(gpui::point(at.x.clamp(-range, px(0.)), at.y));
            }
            self.child.prepaint(window, cx);
            return;
        }
        let x = self.handle.offset().x.min(px(0.));
        self.seen.set(Some(x));
        window.with_element_offset(gpui::point(x, px(0.)), |window| {
            self.child.prepaint(window, cx);
        });
    }

    fn paint(
        &mut self,
        _: Option<&gpui::GlobalElementId>,
        _: Option<&gpui::InspectorElementId>,
        _: gpui::Bounds<Pixels>,
        (): &mut (),
        (): &mut (),
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.child.paint(window, cx);
    }
}
