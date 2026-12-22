//! Classic's passive hover card and temporary left-button image enlargement. They share a
//! cancellable timer, reply receiver, key interceptor and window-wide dismissal listeners.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arke_core::Entry;
use arke_core::filetype::{FileKind, file_kind};
use arke_core::format::format_size;
use arke_core::wildcard::Wildcard;
use gpui::{
    AnyElement, App, Context, DispatchPhase, Div, MouseButton, MouseDownEvent, MouseExitEvent,
    MouseMoveEvent, MouseUpEvent, ObjectFit, Pixels, Point, RenderImage, ScrollEvent, ScrollHandle,
    SharedString, Stateful, Subscription, Task, Window, anchored, canvas, deferred, div, img,
    point, prelude::*, px,
};

use super::{Explorer, Services, preview, spawn_thread};
use crate::{theme, xy_style};

// XY's drag-friendly interval: ordinary clicks and the start of a drag do no image I/O.
const HOLD_DELAY: Duration = Duration::from_millis(150);
const TEXT_HEAD: u64 = 64 * 1024;
const MAX_PICTURE: u64 = 32 << 20;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Target {
    Hover(usize),
    Icon(usize),
    Preview { look: bool },
}

impl Target {
    fn is_hold(self) -> bool {
        !matches!(self, Self::Hover(_))
    }
}

pub(super) struct Hover {
    target: Target,
    path: PathBuf,
    entry: Entry,
    anchor: Point<Pixels>,
    list_offset: Point<Pixels>,
    _load: Task<()>,
    _keys: Subscription,
    content: Option<Content>,
    scroll: ScrollHandle,
    bar: crate::scrollbar::ScrollbarDrag,
}

struct Content {
    body: Body,
    details: SharedString,
}

enum Body {
    Text(SharedString),
    Picture(Arc<RenderImage>, (u32, u32)),
}

pub(super) fn blowup_enabled() -> bool {
    theme::classic() && xy_style::current().flag("mouse_blowup", false)
}

pub(super) fn plain_press(event: &MouseDownEvent) -> bool {
    event.click_count == 1
        && !event.modifiers.modified()
        && !crate::platform::sys::pointer_is_touch_or_pen()
}

fn hover_delay(style: &xy_style::Style) -> Duration {
    Duration::from_millis(style.number("hover_delay_ms", 500).clamp(0, 5000) as u64)
}

/// Patterns with a separator or drive match the whole path. A final separator alone
/// addresses just that directory's immediate children; a trailing `\*` includes descendants.
fn excluded(path: &Path, patterns: &str) -> bool {
    if patterns.is_empty() {
        return false;
    }
    let full = path.to_string_lossy().replace('/', "\\");
    let (parent, name) = full.split_at(full.rfind('\\').map_or(0, |i| i + 1));
    patterns
        .split(';')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .any(|s| {
            let pattern = s.replace('/', "\\");
            let candidate = if pattern.ends_with('\\') {
                parent
            } else if pattern.contains(['\\', ':']) {
                &full
            } else {
                name
            };
            Wildcard::new(&pattern).is_match(candidate)
        })
}

fn eligible(entry: &Entry) -> bool {
    if entry.is_dir_like()
        || entry.is_link()
        || entry.is_cloud_placeholder()
        || entry.attributes & 0x400 != 0
        || entry.size == 0
    {
        return false;
    }
    match file_kind(entry) {
        FileKind::Code | FileKind::Text => true,
        FileKind::Image => entry.size <= MAX_PICTURE && arke_core::filetype::can_thumbnail(entry),
        FileKind::Pdf => entry.size <= MAX_PICTURE,
        _ => false,
    }
}

fn read(
    services: &Services,
    path: &Path,
    entry: &Entry,
    svg: &gpui::SvgRenderer,
    blowup: bool,
) -> Option<Content> {
    let shell = &services.shell;
    let mut details = vec![format_size(entry.size)];
    if let Some(stamp) = entry.modified {
        details.push(shell.format_time_precise(stamp));
    }
    let body = match file_kind(entry) {
        FileKind::Code | FileKind::Text => {
            let bytes = services.fs.read_head(path, TEXT_HEAD).ok()?;
            let (mut text, encoding) =
                arke_core::text::decode_text(&bytes, &|b| shell.decode_ansi(b))?;
            details.push(encoding.label().to_owned());
            if text.contains("\r\n") {
                details.push("CRLF".into());
                text = text.replace("\r\n", "\n");
            } else if text.contains('\n') {
                details.push("LF".into());
            } else if text.contains('\r') {
                details.push("CR".into());
            }
            if entry.size > TEXT_HEAD {
                text.push_str("\n…");
                details.push(format!("{}…", format_size(TEXT_HEAD)));
            }
            Body::Text(text.replace('\r', "\n").replace('\t', "    ").into())
        }
        FileKind::Image if entry.extension() == "svg" => {
            let preview::PreviewData::Image {
                image,
                width,
                height,
                ..
            } = preview::load_svg(&*services.fs, svg, path, entry.size)
            else {
                return None;
            };
            Body::Picture(image, (width, height))
        }
        FileKind::Image => {
            let bytes = services.fs.read(path, MAX_PICTURE).ok()?;
            let side = if blowup { preview::ZOOM_SIDE } else { 1024 };
            let photo = arke_core::thumbs::decode_photo(&bytes, side).ok()?;
            details.push(format!("{} × {}", photo.width, photo.height));
            Body::Picture(
                crate::media::to_render_image(photo.image)?,
                (photo.width, photo.height),
            )
        }
        FileKind::Pdf => {
            let page = shell.render_pdf(path, 0, (900, 900)).ok()?;
            details.push(format!("1 / {}", page.pages));
            let size = (page.image.width, page.image.height);
            Body::Picture(crate::media::to_render_image(page.image)?, size)
        }
        _ => return None,
    };
    Some(Content {
        body,
        details: details.join("   ·   ").into(),
    })
}

impl Explorer {
    pub(super) fn can_hover(&self, entry: &Entry) -> bool {
        if !theme::classic()
            || !self.display.classic_hover
            || crate::prefs::point_to_select()
            || !eligible(entry)
        {
            return false;
        }
        let style = xy_style::current();
        match file_kind(entry) {
            FileKind::Code | FileKind::Text => style.flag("hover_text", true),
            FileKind::Image => style.flag("hover_images", true),
            FileKind::Pdf => style.flag("hover_pdf", true),
            _ => false,
        }
    }

    /// Only the visual, not the caption, gets the hold gesture. Leave the row's normal
    /// mouse-down and drag handlers in place, including when passive hover is off.
    pub(super) fn blowup_icon(
        visual: AnyElement,
        ix: usize,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !Self::can_blowup_icon(entry) {
            return visual;
        }
        let icon = div()
            .flex_none()
            .child(visual)
            .debug_selector(move || format!("blowup-icon-{ix}"));
        Self::on_icon_press(icon, ix, cx).into_any_element()
    }

    pub(super) fn can_blowup_icon(entry: &Entry) -> bool {
        theme::classic()
            && file_kind(entry) == FileKind::Image
            && blowup_enabled()
            && eligible(entry)
    }

    pub(super) fn on_icon_press<E: gpui::InteractiveElement>(
        icon: E,
        ix: usize,
        cx: &Context<Self>,
    ) -> E {
        icon.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                if plain_press(e) && this.hover_allowed(false, window, cx) {
                    this.start_hover(Target::Icon(ix), e.position, window, cx);
                }
            }),
        )
    }

    pub(super) fn blowup_preview(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let look = self.quick_look.open;
        if blowup_enabled() && self.hover_allowed(look, window, cx) {
            self.start_hover(Target::Preview { look }, at, window, cx);
        }
    }

    pub(super) fn hover_zone(
        &self,
        d: Div,
        ix: usize,
        entry: &Entry,
        cx: &Context<Self>,
    ) -> AnyElement {
        if !self.can_hover(entry) {
            return d.into_any_element();
        }
        Self::hover_events(d.id(("hover-name", ix)), ix, cx)
            .debug_selector(move || format!("hover-name-{ix}"))
            .on_hover(cx.listener(move |this, over: &bool, window, cx| {
                if !over && !window.last_input_was_keyboard() {
                    this.leave_hover(ix, cx);
                }
            }))
            .into_any_element()
    }

    pub(super) fn hover_events(d: Stateful<Div>, ix: usize, cx: &Context<Self>) -> Stateful<Div> {
        d.on_mouse_move(
            cx.listener(move |this, event: &MouseMoveEvent, window, cx| {
                if this
                    .hover_preview
                    .as_ref()
                    .is_some_and(|h| h.target.is_hold())
                {
                    return; // The window-wide hold listeners handle movement, even outside this row.
                }
                if event.pressed_button.is_some()
                    || event.modifiers.modified()
                    || crate::platform::sys::pointer_is_touch_or_pen()
                    || window.last_input_was_keyboard()
                    || !this.hover_allowed(false, window, cx)
                {
                    this.dismiss_hover(cx);
                    return;
                }
                if let Some(current) = &this.hover_preview
                    && current.target == Target::Hover(ix)
                {
                    let moved = event.position - current.anchor;
                    if current.content.is_some() || moved.x.abs().max(moved.y.abs()) < theme::s_4()
                    {
                        return;
                    }
                }
                this.start_hover(Target::Hover(ix), event.position, window, cx);
            }),
        )
    }

    fn hover_allowed(&self, look: bool, window: &Window, cx: &App) -> bool {
        // GPUI redraws in keyboard modality before dispatching the Escape interceptor.
        // Keep the visible preview and its subscription alive until that dispatch.
        window.is_window_active()
            && !cx.has_active_drag()
            && self.quick_look.open == look
            && self.context_menu.open.is_none()
            && !self.confirm_dialog.is_open()
            && self.renaming.is_none()
            && self.marquee.as_ref().is_none_or(|m| {
                // A held Classic icon can become a marquee, but only after movement.
                matches!(self.hover_preview.as_ref().map(|h| h.target), Some(Target::Icon(ix)) if m.pending_on(ix))
            })
            && !self.path_bar.editing
    }

    fn hover_item(&self, ix: usize) -> Option<Entry> {
        if self.search.mode {
            Some(self.search_hit(Some(ix))?.entry.clone())
        } else {
            self.view()?.get(ix).cloned()
        }
    }

    fn hover_offset(&self) -> Point<Pixels> {
        let list = if self.search.mode {
            &self.search.scroll
        } else {
            &self.scroll
        };
        list.0.borrow().base_handle.offset()
    }

    fn hover_target(&self, target: Target, cx: &App) -> Option<(PathBuf, Entry)> {
        if target.is_hold() && !blowup_enabled() {
            return None;
        }
        let ix = match target {
            Target::Hover(ix) | Target::Icon(ix) => ix,
            Target::Preview { look } => {
                if !look && !(self.preview_shown() || self.hosts_shared_preview()) {
                    return None;
                }
                let p = self.preview.read(cx).preview.as_ref()?;
                return matches!(p.body, preview::PreviewBody::Image { .. })
                    .then(|| (p.path.clone(), p.entry.clone()));
            }
        };
        let entry = self.hover_item(ix)?;
        let (path, false) = self.path_at(ix)? else {
            return None;
        };
        if matches!(target, Target::Hover(_)) {
            if !self.can_hover(&entry)
                || excluded(&path, xy_style::current().text("hover_blacklist", ""))
            {
                return None;
            }
        } else if !eligible(&entry) || file_kind(&entry) != FileKind::Image {
            return None;
        }
        Some((path, entry))
    }

    fn hover_current(&self, window: &Window, cx: &App) -> bool {
        let Some(h) = &self.hover_preview else {
            return false;
        };
        self.hover_allowed(
            matches!(h.target, Target::Preview { look: true }),
            window,
            cx,
        ) && (matches!(h.target, Target::Preview { .. }) || self.hover_offset() == h.list_offset)
            && self
                .hover_target(h.target, cx)
                .is_some_and(|(path, entry)| {
                    path == h.path
                        && entry.modified == h.entry.modified
                        && entry.size == h.entry.size
                })
    }

    fn start_hover(
        &mut self,
        target: Target,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_hover(cx);
        let Some((path, entry)) = self.hover_target(target, cx) else {
            return;
        };
        if !matches!(target, Target::Preview { .. })
            && !path
                .parent()
                .is_some_and(|dir| self.media_is_local(dir, cx))
        {
            return;
        }
        let hold = target.is_hold();
        let delay = if hold {
            HOLD_DELAY
        } else {
            hover_delay(&xy_style::current())
        };
        let handle = window.window_handle();
        let weak = cx.weak_entity();
        let keys = cx.intercept_keystrokes(move |event, window, cx| {
            if window.window_handle() == handle && !event.keystroke.is_modifier_key() {
                let closed = weak.update(cx, Self::dismiss_hover).unwrap_or(false);
                if closed && event.keystroke.key == "escape" {
                    cx.stop_propagation();
                }
            }
        });
        let load = cx.spawn_in(window, async move |this, cx| {
            if !delay.is_zero() {
                cx.background_executor().timer(delay).await;
            }
            let Ok(Some((services, path, entry, svg))) = this.update_in(cx, |this, window, cx| {
                if !this.hover_current(window, cx) {
                    return None;
                }
                // Reuse the picture already on screen, even for an archive or remote file.
                if matches!(target, Target::Preview { .. }) {
                    let (image, size) = this.preview.update(cx, |p, _| p.blowup_picture())?;
                    this.hover_preview.as_mut()?.content = Some(Content {
                        body: Body::Picture(image, size),
                        details: SharedString::default(),
                    });
                    cx.notify();
                    return None;
                }
                let h = this.hover_preview.as_ref()?;
                Some((
                    this.services.clone(),
                    h.path.clone(),
                    h.entry.clone(),
                    cx.svg_renderer(),
                ))
            }) else {
                return;
            };
            let (tx, rx) = flume::bounded(1);
            spawn_thread("hover-preview", move || {
                if !tx.is_disconnected() {
                    let _ = tx.send(read(&services, &path, &entry, &svg, hold));
                }
            });
            let Ok(Some(content)) = rx.recv_async().await else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                if this.hover_current(window, cx)
                    && let Some(h) = &mut this.hover_preview
                {
                    h.content = Some(content);
                    cx.notify();
                }
            });
        });
        self.hover_preview = Some(Hover {
            target,
            path,
            entry,
            anchor,
            list_offset: self.hover_offset(),
            _load: load,
            _keys: keys,
            content: None,
            scroll: ScrollHandle::new(),
            bar: Default::default(),
        });
        cx.notify();
    }

    pub(super) fn leave_hover(&mut self, ix: usize, cx: &mut Context<Self>) {
        if self
            .hover_preview
            .as_ref()
            .is_some_and(|h| h.target == Target::Hover(ix))
        {
            self.dismiss_hover(cx);
        }
    }

    pub(super) fn dismiss_hover(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(hover) = self.hover_preview.take() else {
            return false;
        };
        let visible = hover.content.is_some();
        hover.release(cx);
        cx.notify();
        visible
    }

    fn hold_moved(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(h) = &self.hover_preview else { return };
        if matches!(h.target, Target::Hover(_)) {
            return;
        }
        let moved = event.position - h.anchor;
        let threshold = cx.drag_threshold();
        if event.pressed_button != Some(MouseButton::Left)
            || moved.x.abs() > threshold.width
            || moved.y.abs() > threshold.height
            || cx.has_active_drag()
            || event.modifiers.modified()
        {
            // Don't consume the move: the row may start a drag on this very event.
            self.dismiss_hover(cx);
        }
    }

    pub(super) fn render_hover(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        if self.hover_preview.is_some()
            && !self.hover_current(window, cx)
            && let Some(h) = self.hover_preview.take()
        {
            h.release(cx);
        }
        // Register before the press, not on its first repaint: even a down/up pair within
        // the same frame must cancel the pending read. Capture sees releases outside the item.
        let holds = blowup_enabled();
        if self.hover_preview.is_none() && !holds {
            return None;
        }
        let this = cx.weak_entity();
        let listeners = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                if holds {
                    let up = this.clone();
                    window.on_mouse_event(move |e: &MouseUpEvent, phase, _, cx| {
                        if phase.capture() && e.button == MouseButton::Left {
                            let _ = up.update(cx, |this, cx| {
                                if this
                                    .hover_preview
                                    .as_ref()
                                    .is_some_and(|h| h.target.is_hold())
                                {
                                    this.dismiss_hover(cx);
                                }
                            });
                        }
                    });
                    let moved = this.clone();
                    window.on_mouse_event(move |e: &MouseMoveEvent, phase, _, cx| {
                        if phase.capture() {
                            let _ = moved.update(cx, |this, cx| this.hold_moved(e, cx));
                        }
                    });
                }
                let press = this.clone();
                window.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = press.update(cx, Self::dismiss_hover);
                    }
                });
                let leave = this.clone();
                window.on_mouse_event(move |_: &MouseExitEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = leave.update(cx, Self::dismiss_hover);
                    }
                });
                window.on_mouse_event(move |event: &ScrollEvent, phase, _, cx| {
                    if phase != DispatchPhase::Capture {
                        return;
                    }
                    let _ = this.update(cx, |this, cx| {
                        let Some(h) = &this.hover_preview else { return };
                        if event.modifiers.modified()
                            || !matches!(h.content.as_ref().map(|c| &c.body), Some(Body::Text(_)))
                        {
                            this.dismiss_hover(cx);
                            return;
                        }
                        let y =
                            h.scroll.offset().y + event.delta.pixel_delta(theme::scaled_px(18.)).y;
                        h.scroll
                            .set_offset(point(px(0.), y.clamp(-h.scroll.max_offset().y, px(0.))));
                        cx.stop_propagation();
                        cx.notify();
                    });
                });
            },
        )
        .absolute()
        .top_0()
        .left_0();
        let card = self
            .hover_preview
            .as_ref()
            .and_then(|h| h.card(h.content.as_ref()?, window));
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .child(listeners)
                .children(card)
                .into_any_element(),
        )
    }
}

impl Hover {
    pub(super) fn release(self, cx: &mut App) {
        // A pane image is borrowed: its preview/zoom cache owns its GPU lifetime.
        if !matches!(self.target, Target::Preview { .. })
            && let Some(Content {
                body: Body::Picture(image, _),
                ..
            }) = self.content
        {
            crate::media::drop_image_later(image, cx);
        }
    }

    fn blowup(content: &Content, window: &Window) -> Option<AnyElement> {
        let viewport = window.viewport_size();
        let Body::Picture(image, size) = &content.body else {
            return None;
        };
        let rect = preview::blowup_rect(
            viewport,
            *size,
            window.scale_factor(),
            xy_style::current().flag("blowup_fit", true),
        );
        let picture = img(Arc::clone(image))
            .absolute()
            .left(rect.origin.x)
            .top(rect.origin.y)
            .w(rect.size.width)
            .h(rect.size.height);
        let veil = div()
            .id("classic-blowup")
            .debug_selector(|| "classic-blowup".into())
            .occlude()
            .relative()
            .overflow_hidden()
            .w(viewport.width)
            .h(viewport.height)
            .bg(theme::scrim_strong())
            .child(picture);
        Some(
            deferred(anchored().position(Point::default()).child(veil))
                .with_priority(3)
                .into_any_element(),
        )
    }

    fn card(&self, content: &Content, window: &Window) -> Option<AnyElement> {
        if self.target.is_hold() {
            return Self::blowup(content, window);
        }
        let viewport = window.viewport_size();
        let gap = theme::s_16();
        let right = viewport.width - self.anchor.x;
        let footer_height = theme::scaled_px(31.);
        let mut width = theme::scaled_px(540.).min(right.max(self.anchor.x) - gap * 2.);
        let available = viewport.height - gap * 2.;
        let height = match &content.body {
            Body::Text(_) => theme::scaled_px(342.).min(available),
            Body::Picture(image, _) => {
                let size = image.size(0);
                let ratio = size.width.0 as f32 / size.height.0 as f32;
                let height = (width / ratio + footer_height)
                    .clamp(theme::scaled_px(160.), theme::scaled_px(580.))
                    .min(available);
                width = width.min(((height - footer_height) * ratio).max(theme::scaled_px(420.)));
                height
            }
        };
        if width < theme::scaled_px(160.) || height < theme::scaled_px(100.) {
            return None;
        }
        let left = if right >= width + gap * 2. {
            self.anchor.x + gap
        } else {
            self.anchor.x - gap - width
        };
        let top = (self.anchor.y - height * 0.35).clamp(gap, viewport.height - gap - height);
        let body = match &content.body {
            Body::Picture(image, _) => img(Arc::clone(image))
                .size_full()
                .aspect_ratio((width - px(2.)) / (height - footer_height - px(2.)))
                .object_fit(ObjectFit::Contain)
                .into_any_element(),
            Body::Text(text) => div()
                .size_full()
                .relative()
                .child(
                    div()
                        .id("classic-hover-text")
                        .debug_selector(|| "classic-hover-text".into())
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll)
                        .p(theme::s_12())
                        .pr(theme::s_20())
                        .font_family(theme::mono_font())
                        .text_size(theme::fs_code(theme::fs_13()))
                        .line_height(theme::fs_code(theme::fs_13()) * (18. / 13.))
                        .child(
                            div()
                                .debug_selector(|| "hover-document".into())
                                .w_full()
                                .child(text.clone()),
                        ),
                )
                .child(crate::scrollbar::scrollbar(
                    self.scroll.clone(),
                    self.bar.clone(),
                ))
                .into_any_element(),
        };
        let compact = width < theme::scaled_px(420.);
        let footer = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(theme::s_8())
            .h(footer_height)
            .px(theme::s_12())
            .bg(theme::hover_caption())
            .text_color(theme::CLASSIC_HIGHLIGHT_INK)
            .text_size(theme::fs_12())
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_weight(theme::FW_STRONG)
                    .child(self.path.file_name()?.to_string_lossy().into_owned()),
            )
            .child(div().max_w(width * 0.67).truncate().child(if compact {
                SharedString::from(format_size(self.entry.size))
            } else {
                content.details.clone()
            }));
        let card = div()
            .debug_selector(|| "classic-hover-preview".into())
            .w(width)
            .h(height)
            .flex()
            .flex_col()
            .overflow_hidden()
            .border_1()
            .border_color(theme::hover_edge())
            .shadow(theme::elev_float())
            .bg(theme::overlay())
            .text_color(theme::text())
            .child(div().flex_1().min_h_0().overflow_hidden().child(body))
            .child(footer);
        Some(
            deferred(anchored().position(point(left, top)).child(card))
                .with_priority(1)
                .into_any_element(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blacklist_distinguishes_names_paths_and_direct_children() {
        let file = Path::new(r"C:\Work\backup\One.TxT");
        assert!(excluded(file, " ; *.bak ; one.??t "));
        assert!(excluded(file, "*/BACKUP/*"));
        assert!(excluded(file, r"C:\Work\*"));
        assert!(excluded(file, r"c:\work\back?p\"));
        assert!(!excluded(file, r"c:\work\;*.log; ;"));
        assert!(!excluded(file, r"d:\*.txt;One"));
    }

    #[test]
    fn hover_delay_is_bounded_even_for_imported_styles() {
        let mut style = xy_style::Style::default();
        assert_eq!(hover_delay(&style), Duration::from_millis(500));
        for (raw, ms) in [("-5", 0), ("0", 0), ("51", 51), ("5100", 5000), ("?", 500)] {
            style.values.insert("hover_delay_ms".into(), raw.into());
            assert_eq!(hover_delay(&style), Duration::from_millis(ms));
        }
    }
}
