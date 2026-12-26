//! Each series has its own unit and scale. The cursor reads the same sample across all rows.
use super::{Manager, Metrics, theme, tr};
use arke_core::format::format_size;
use gpui::{
    AnyElement, Bounds, Context, PathBuilder, canvas, div, fill, point, prelude::*, px, relative,
    rgb, size,
};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Metric {
    Cpu,
    Memory,
    Gpu,
    Read,
    Write,
    Down,
    Up,
}
impl Metric {
    const ALL: [Self; 7] = [
        Self::Cpu,
        Self::Memory,
        Self::Gpu,
        Self::Read,
        Self::Write,
        Self::Down,
        Self::Up,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => tr("内存", "RAM"),
            Self::Gpu => "GPU",
            Self::Read => tr("磁盘读取", "Disk read"),
            Self::Write => tr("磁盘写入", "Disk write"),
            Self::Down => tr("网络接收", "Received"),
            Self::Up => tr("网络发送", "Sent"),
        }
    }
    fn value(self, m: Metrics) -> Option<f64> {
        Some(match self {
            Self::Cpu => m.cpu,
            Self::Memory => m.memory,
            Self::Gpu => m.gpu?,
            Self::Read => m.read,
            Self::Write => m.write,
            Self::Down => m.download,
            Self::Up => m.upload,
        })
    }
    fn percent(self) -> bool {
        matches!(self, Self::Cpu | Self::Memory | Self::Gpu)
    }
    fn text(self, n: Option<f64>) -> String {
        match n {
            None => "—".into(),
            Some(x) if self.percent() => format!("{x:.1}%"),
            Some(x) => format!("{}/s", format_size(x.round() as u64)),
        }
    }
}

impl Manager {
    pub(super) fn performance(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(&(now, _)) = self.history.back() else {
            return div()
                .flex_1()
                .p(theme::s_12())
                .child(tr("正在采样…", "Sampling…"))
                .into_any_element();
        };
        let elapsed = |stamp: i64| format!("−{:.1} s", (now - stamp).max(0) as f64 / 1000.);
        if self.history_table {
            return self.history_rows(elapsed);
        }
        let at = self
            .hover_sample
            .unwrap_or(self.history.len() - 1)
            .min(self.history.len() - 1);
        let (stamp, selected) = self.history[at];
        let stats = &self.snapshot.system;
        let summary = format!(
            "{} / {}    ·    {} {}    ·    {} {}    ·    {} {}",
            format_size(stats.mem_used),
            format_size(stats.mem_total),
            tr("逻辑处理器", "Logical CPUs"),
            stats.logical_cpus,
            tr("线程", "Threads"),
            stats.thread_count,
            tr("句柄", "Handles"),
            stats.handle_count
        );
        let mut main = div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .gap(theme::s_6())
            .p(theme::s_12())
            .child(div().flex().justify_between().child(summary).child(
                if self.hover_sample.is_some() {
                    elapsed(stamp)
                } else {
                    tr("最新采样", "Latest").into()
                },
            ));
        for (index, metric) in Metric::ALL.into_iter().enumerate() {
            let (chart, top) = self.chart(index, metric, at, elapsed, cx);
            main = main.child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .items_center()
                    .gap(theme::s_12())
                    .child(
                        div()
                            .w(theme::scaled_px(98.))
                            .child(div().text_color(theme::text_muted()).child(metric.label()))
                            .child(
                                div()
                                    .font_weight(theme::FW_STRONG)
                                    .child(metric.text(metric.value(selected))),
                            ),
                    )
                    .child(chart)
                    .child(
                        div()
                            .w(theme::scaled_px(88.))
                            .text_color(theme::text_muted())
                            .child(metric.text(Some(top))),
                    ),
            );
        }
        main.into_any_element()
    }
}

impl Manager {
    fn history_rows(&self, elapsed: impl Fn(i64) -> String) -> AnyElement {
        let row = |head: String, values: Option<Metrics>| {
            let mut line = div()
                .flex()
                .flex_none()
                .h(theme::scaled_px(26.))
                .items_center()
                .border_b_1()
                .border_color(theme::line())
                .child(div().w(relative(0.09)).child(head));
            for metric in Metric::ALL {
                line = line.child(div().w(relative(0.13)).truncate().child(
                    values.map_or_else(|| metric.label().into(), |m| metric.text(metric.value(m))),
                ));
            }
            line
        };
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .px(theme::s_12())
            .child(row(tr("时间", "Time").into(), None))
            .child(
                self.scroll_body(
                    div()
                        .id("task-history")
                        .size_full()
                        .overflow_y_scroll()
                        .track_scroll(&self.scroll.0.borrow().base_handle)
                        .children(
                            self.history
                                .iter()
                                .rev()
                                .map(|&(t, m)| row(elapsed(t), Some(m))),
                        ),
                ),
            )
            .into_any_element()
    }
    fn chart(
        &self,
        index: usize,
        metric: Metric,
        at: usize,
        elapsed: impl Fn(i64) -> String,
        cx: &mut Context<Self>,
    ) -> (AnyElement, f64) {
        let points: Vec<_> = self.history.iter().map(|&(_, m)| metric.value(m)).collect();
        let top = if metric.percent() {
            100.
        } else {
            points.iter().flatten().copied().fold(1024., f64::max)
        };
        let n = points.len();
        let cursor = self.hover_sample.map(|_| at);
        let plot = plot(points, top, cursor);
        let mut chart = div()
            .id(("task-plot", index))
            .flex_1()
            .relative()
            .h_full()
            .border_1()
            .border_color(theme::line())
            .child(plot)
            .on_hover(cx.listener(|this, over: &bool, _, cx| {
                if !over {
                    this.hover_sample = None;
                    cx.notify();
                }
            }));
        for (i, &(time, m)) in self.history.iter().enumerate() {
            let offset = (60 - n + i) as f32;
            let tip = format!(
                "{}  ·  {}  {}",
                elapsed(time),
                metric.label(),
                metric.text(metric.value(m))
            );
            chart = chart.child(
                div()
                    .id(("task-point", i))
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(relative(((offset - 0.5) / 59.).max(0.)))
                    .w(relative(1. / 59.))
                    .tooltip(super::super::tooltip(tip))
                    .on_hover(cx.listener(move |this, over: &bool, _, cx| {
                        if *over {
                            this.hover_sample = Some(i);
                            cx.notify();
                        }
                    })),
            );
        }
        (chart.into_any_element(), top)
    }
}
fn plot(points: Vec<Option<f64>>, top: f64, cursor: Option<usize>) -> impl IntoElement {
    let n = points.len();
    canvas(
        |_, _, _| (),
        move |b, (), window, _| {
            let color = if theme::is_dark() {
                rgb(0x529ce9)
            } else {
                rgb(0x2368ac)
            };
            for k in 1..4 {
                let y = b.top() + b.size.height * (k as f32 / 4.);
                window.paint_quad(fill(
                    Bounds::new(point(b.left(), y), size(b.size.width, px(1.))),
                    theme::line(),
                ));
            }
            let x = |i: usize| b.right() - b.size.width * ((n - 1 - i) as f32 / 59.);
            let y = |v: f64| {
                b.bottom() - px(2.) - (b.size.height - px(4.)) * ((v / top).clamp(0., 1.) as f32)
            };
            let mut path = PathBuilder::stroke(px(2.));
            let mut prev = false;
            for (i, value) in points.iter().enumerate() {
                if let Some(v) = value {
                    let p = point(x(i), y(*v));
                    if prev {
                        path.line_to(p);
                    } else {
                        path.move_to(p);
                    }
                }
                prev = value.is_some();
            }
            if let Ok(line) = path.build() {
                window.paint_path(line, color);
            }
            if let Some(i) = cursor {
                window.paint_quad(fill(
                    Bounds::new(point(x(i), b.top()), size(px(1.), b.size.height)),
                    theme::text_muted(),
                ));
            }
            let i = cursor.unwrap_or(n - 1);
            if let Some(v) = points[i] {
                window.paint_quad(
                    fill(
                        Bounds::new(point(x(i) - px(4.), y(v) - px(4.)), size(px(8.), px(8.))),
                        color,
                    )
                    .corner_radii(px(4.)),
                );
            }
        },
    )
    .size_full()
}
