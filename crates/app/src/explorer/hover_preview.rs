//! A passive preview for Classic. Its target is the pointed row, never the selection or the
//! Quick Look cursor. Each hover owns its timer, reply receiver and temporary key listener.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use arke_core::Entry;
use arke_core::filetype::{FileKind, file_kind};
use arke_core::format::format_size;
use gpui::{
    AnyElement, App, Context, DispatchPhase, Div, MouseDownEvent, MouseExitEvent, MouseMoveEvent,
    ObjectFit, Pixels, Point, RenderImage, ScrollEvent, ScrollHandle, SharedString, Stateful,
    Subscription, Task, Window, anchored, canvas, deferred, div, img, point, prelude::*, px,
};

use super::{Explorer, Services, spawn_thread};
use crate::theme;

const DELAY: Duration = Duration::from_millis(500);
const TEXT_HEAD: u64 = 64 * 1024;
const MAX_PICTURE: u64 = 32 << 20;

pub(super) struct Hover {
    ix: usize,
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
    Picture(Arc<RenderImage>),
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

fn read(services: &Services, path: &Path, entry: &Entry) -> Option<Content> {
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
        FileKind::Image => {
            let bytes = services.fs.read(path, MAX_PICTURE).ok()?;
            let photo = arke_core::thumbs::decode_photo(&bytes, 1024).ok()?;
            details.push(format!("{} × {}", photo.width, photo.height));
            Body::Picture(crate::media::to_render_image(photo.image)?)
        }
        FileKind::Pdf => {
            let page = shell.render_pdf(path, 0, (900, 900)).ok()?;
            details.push(format!("1 / {}", page.pages));
            Body::Picture(crate::media::to_render_image(page.image)?)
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
        theme::classic()
            && self.display.classic_hover
            && !crate::prefs::point_to_select()
            && eligible(entry)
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
                if event.pressed_button.is_some()
                    || event.modifiers.modified()
                    || crate::platform::sys::pointer_is_touch_or_pen()
                    || window.last_input_was_keyboard()
                    || !this.hover_allowed(window, cx)
                {
                    this.dismiss_hover(cx);
                    return;
                }
                if let Some(current) = &this.hover_preview
                    && current.ix == ix
                {
                    let moved = event.position - current.anchor;
                    if current.content.is_some() || moved.x.abs().max(moved.y.abs()) < theme::s_4()
                    {
                        return;
                    }
                }
                this.start_hover(ix, event.position, window, cx);
            }),
        )
    }

    fn hover_allowed(&self, window: &Window, cx: &App) -> bool {
        // GPUI redraws in keyboard modality before dispatching the Escape interceptor.
        // Keep the visible preview and its subscription alive until that dispatch.
        window.is_window_active()
            && !cx.has_active_drag()
            && !self.quick_look.open
            && self.context_menu.open.is_none()
            && !self.confirm_dialog.is_open()
            && self.renaming.is_none()
            && self.marquee.is_none()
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

    fn hover_current(&self, window: &Window, cx: &App) -> bool {
        let Some(h) = &self.hover_preview else {
            return false;
        };
        self.hover_allowed(window, cx)
            && self.hover_offset() == h.list_offset
            && self.path_at(h.ix).is_some_and(|(path, _)| path == h.path)
            && self.hover_item(h.ix).is_some_and(|entry| {
                self.can_hover(&entry)
                    && entry.modified == h.entry.modified
                    && entry.size == h.entry.size
            })
    }

    fn start_hover(
        &mut self,
        ix: usize,
        anchor: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.dismiss_hover(cx);
        let Some(entry) = self.hover_item(ix).filter(|entry| self.can_hover(entry)) else {
            return;
        };
        let Some((path, false)) = self.path_at(ix) else {
            return;
        };
        let Some(dir) = path.parent() else { return };
        if !self.media_is_local(dir, cx) {
            return;
        }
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
            cx.background_executor().timer(DELAY).await;
            let Ok(Some((services, path, entry))) = this.update_in(cx, |this, window, cx| {
                if !this.hover_current(window, cx) {
                    return None;
                }
                let h = this.hover_preview.as_ref()?;
                Some((this.services.clone(), h.path.clone(), h.entry.clone()))
            }) else {
                return;
            };
            let (tx, rx) = flume::bounded(1);
            spawn_thread("hover-preview", move || {
                if !tx.is_disconnected() {
                    let _ = tx.send(read(&services, &path, &entry));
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
            ix,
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
        if self.hover_preview.as_ref().is_some_and(|h| h.ix == ix) {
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

    pub(super) fn render_hover(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.hover_preview.as_ref()?;
        if !self.hover_current(window, cx) {
            if let Some(h) = self.hover_preview.take() {
                h.release(cx);
            }
            return None;
        }
        let h = self.hover_preview.as_ref()?;
        let this = cx.weak_entity();
        let listeners = canvas(
            |_, _, _| (),
            move |_, _, window, _| {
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
        let card = h
            .content
            .as_ref()
            .and_then(|content| h.card(content, window));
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
        if let Some(Content {
            body: Body::Picture(image),
            ..
        }) = self.content
        {
            crate::media::drop_image_later(image, cx);
        }
    }

    fn card(&self, content: &Content, window: &Window) -> Option<AnyElement> {
        let viewport = window.viewport_size();
        let gap = theme::s_16();
        let right = viewport.width - self.anchor.x;
        let footer_height = theme::scaled_px(31.);
        let mut width = theme::scaled_px(540.).min(right.max(self.anchor.x) - gap * 2.);
        let available = viewport.height - gap * 2.;
        let height = match &content.body {
            Body::Text(_) => theme::scaled_px(342.).min(available),
            Body::Picture(image) => {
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
            Body::Picture(image) => img(Arc::clone(image))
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
