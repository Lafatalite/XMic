//! The oscilloscope uses only engine samples. The idle illustration has no axes.
use super::*;
use std::{collections::VecDeque, time::Duration};

const VOICE: u32 = 0xb5a2ff;
const ECHO: u32 = 0x55e8d1;
const GATE: u32 = 0xffc27b;
const LABEL: u32 = 0xbabbd8;
const HISTORY: usize = 72;

type Sample = (f32, f32, bool);

#[derive(Default)]
pub(super) struct History {
    samples: VecDeque<Sample>,
    last_update: Option<Instant>,
}

impl History {
    pub(super) fn push(&mut self, sample: Sample) {
        // Keep the departing sample until the plot has finished sliding left.
        if self.samples.len() > HISTORY {
            self.samples.pop_front();
        }
        self.samples.push_back(sample);
        self.last_update = Some(Instant::now());
    }
}

impl FromIterator<Sample> for History {
    fn from_iter<T: IntoIterator<Item = Sample>>(iter: T) -> Self {
        Self {
            samples: iter.into_iter().collect(),
            last_update: None,
        }
    }
}

impl Workspace {
    pub(super) fn scope(&self, status: &EngineStatus) -> Div {
        let active = status.session_active();
        let m = &status.metrics;
        let peak = |v: Option<f32>| v.filter(|_| active).map(|v| format!("{v:.1}"));
        let voice = m
            .vad_probability
            .filter(|_| active)
            .map(|v| format!("{:.0}", v * 100.));
        let compact = self.layout.medium_content();
        let readings = [
            ("views.monitor.inputPeak", peak(m.input_peak_dbfs), "dBFS"),
            ("views.monitor.outputPeak", peak(m.output_peak_dbfs), "dBFS"),
            ("views.monitor.vadProbability", voice, "%"),
        ];
        let readouts = div()
            .grid()
            .grid_cols(3)
            .gap(px(10.))
            .children(readings.into_iter().map(|(label, value, unit)| {
                let available = value.is_some();
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(LABEL))
                            .child(fixture_evidence::text(self.tr(label))),
                    )
                    .child(
                        div()
                            .flex()
                            .items_baseline()
                            .gap(px(4.))
                            .child(
                                div()
                                    .text_size(px(if compact { 23. } else { 29. }))
                                    .line_height(px(35.))
                                    .font_weight(FontWeight(620.))
                                    .child(fixture_evidence::text(
                                        value.unwrap_or_else(|| "—".into()),
                                    )),
                            )
                            .when(available, |line| {
                                line.child(
                                    div().text_size(px(12.)).text_color(rgb(LABEL)).child(unit),
                                )
                            }),
                    )
            }));
        let header =
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(9.))
                        .child(self.icon("audio-waveform", 20., VOICE))
                        .child(
                            div()
                                .text_size(px(16.))
                                .font_weight(FontWeight(680.))
                                .child(fixture_evidence::text(
                                    self.tr("views.monitor.telemetryTitle"),
                                )),
                        ),
                )
                .child(div().text_size(px(11.)).text_color(rgb(LABEL)).child(
                    fixture_evidence::text(self.tr("views.monitor.telemetrySubtitle")),
                ));
        let legend = div()
            .flex()
            .items_center()
            .justify_center()
            .flex_wrap()
            .gap_x(px(if compact { 14. } else { 25. }))
            .gap_y(px(2.))
            .text_size(px(if compact { 11. } else { 12. }))
            .text_color(rgb(0xdadbf3))
            .children(
                [
                    ("views.monitor.vadLegend", VOICE),
                    ("views.monitor.attenuationLegend", ECHO),
                    ("views.monitor.gateWindow", GATE),
                ]
                .into_iter()
                .map(|(key, color)| {
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().w(px(12.)).h(px(3.)).rounded_full().bg(rgb(color)))
                        .child(fixture_evidence::text(self.tr(key)))
                }),
            );
        let mut panel = div()
            .min_w_0()
            .flex_1()
            .flex()
            .flex_col()
            .rounded(px(20.))
            .bg(linear_gradient(
                126.,
                linear_color_stop(rgb(0x29234f), 0.),
                linear_color_stop(rgb(0x121726), 1.),
            ))
            .text_color(rgb(0xffffff))
            .px(px(if compact { 18. } else { 24. }))
            .py(px(if self.layout.short { 15. } else { 20. }))
            .gap(px(if self.layout.short { 10. } else { 16. }))
            .child(header)
            .child(readouts);
        if active && !self.telemetry.samples.is_empty() {
            let samples = self.telemetry.samples.clone();
            let update = self.telemetry.last_update.filter(|_| self.animate);
            panel = panel
                .child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            fixture_evidence::chart(bounds, window);
                            let t = update
                                .map_or(1., |last| (last.elapsed().as_secs_f32() / 0.2).min(1.));
                            if t < 1. && samples.len() > 1 {
                                window.request_animation_frame();
                            }
                            paint_history(bounds, window, &samples, ease_in_out(t));
                        },
                    )
                    .flex_1()
                    .w_full()
                    .min_h(px(80.)),
                )
                .child(legend);
        } else {
            let idle = div().flex_1().w_full().min_h(px(80.));
            let render = |element: Div, t: f32| {
                element.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, window, _| {
                            fixture_evidence::chart(bounds, window);
                            paint_idle(bounds, window, t);
                        },
                    )
                    .size_full(),
                )
            };
            let wave = if self.animate {
                idle.with_animation(
                    "idle-wave",
                    Animation::new(Duration::from_millis(1250)).with_easing(ease_out_quint()),
                    render,
                )
                .into_any_element()
            } else {
                render(idle, 1.).into_any_element()
            };
            panel = panel.child(wave).child(
                div()
                    .text_center()
                    .text_size(px(12.))
                    .text_color(rgb(LABEL))
                    .child(fixture_evidence::text(self.tr("views.monitor.waiting"))),
            );
        }
        fixture_evidence::anchor("views.monitor.telemetryTitle", panel)
    }
}

fn paint_history(bounds: Bounds<Pixels>, window: &mut Window, samples: &VecDeque<Sample>, t: f32) {
    let width = f32::from(bounds.size.width) - 10.;
    let height = f32::from(bounds.size.height) - 18.;
    if width <= 0. || height <= 0. {
        return;
    }
    let origin = bounds.origin + point(px(5.), px(5.));
    let step = width / (HISTORY - 1) as f32;
    let full = samples.len() > HISTORY;
    let offset = if full { t } else { 0. };
    let last = samples.len().saturating_sub(1);
    let x_end = if full {
        width
    } else {
        ((last as f32 - 1. + t) * step).max(0.)
    };
    let base = origin.y + px(height);
    for row in 0..=4 {
        window.paint_quad(fill(
            Bounds::new(
                origin + point(px(0.), px(row as f32 * height / 4.)),
                size(px(width), px(1.)),
            ),
            rgba(0xc5ccff1c),
        ));
    }
    for col in 0..=12 {
        window.paint_quad(fill(
            Bounds::new(
                origin + point(px(col as f32 * width / 12.), px(0.)),
                size(px(1.), px(height)),
            ),
            rgba(0xc5ccff0e),
        ));
    }
    for (i, &(_, _, open)) in samples.iter().enumerate() {
        if open {
            let x = (i as f32 - offset) * step;
            let start = (x - step / 2.).max(0.);
            let end = (x + step / 2.).min(x_end);
            if end > start {
                window.paint_quad(fill(
                    Bounds::new(
                        point(origin.x + px(start), base + px(7.)),
                        size(px(end - start), px(3.)),
                    ),
                    rgb(GATE),
                ));
            }
        }
    }
    for (voice, color) in [(true, VOICE), (false, ECHO)] {
        let mut stroke = PathBuilder::stroke(px(2.));
        let mut area = PathBuilder::fill();
        let mut tip = origin;
        for (i, &(vad, db, _)) in samples.iter().enumerate() {
            let level = if voice { vad } else { db.abs() / 36. };
            let mut position = origin
                + point(
                    px((i as f32 - offset) * step),
                    px(height * (1. - level.clamp(0., 1.))),
                );
            if i == last && last > 0 {
                position = tip + (position - tip) * t;
            }
            if i == 0 {
                stroke.move_to(position);
                area.move_to(point(position.x, base));
            } else {
                stroke.line_to(position);
            }
            area.line_to(position);
            tip = position;
        }
        if last > 0 {
            area.line_to(point(tip.x, base));
            area.close();
            let mask = Bounds::new(
                point(origin.x, bounds.top()),
                size(px(width), bounds.size.height),
            );
            window.with_content_mask(Some(ContentMask { bounds: mask }), |window| {
                if let Ok(path) = area.build() {
                    window.paint_path(
                        path,
                        linear_gradient(
                            180.,
                            linear_color_stop(rgba((color << 8) | 0x50), 0.),
                            linear_color_stop(rgba((color << 8) | 0x02), 1.),
                        ),
                    );
                }
                if let Ok(path) = stroke.build() {
                    window.paint_path(path, rgb(color));
                }
            });
        }
        for (radius, ink) in [(5., rgba((color << 8) | 0x3a)), (2.5, rgb(color))] {
            window.paint_quad(
                fill(
                    Bounds::new(
                        tip - point(px(radius), px(radius)),
                        size(px(radius * 2.), px(radius * 2.)),
                    ),
                    ink,
                )
                .corner_radii(px(radius)),
            );
        }
    }
}

fn paint_idle(bounds: Bounds<Pixels>, window: &mut Window, t: f32) {
    // A braided ribbon marks standby, distinct from the two live data series.
    for i in 0..24 {
        let mix = i as f32 / 23.;
        let mut path = PathBuilder::stroke(px(1.));
        for column in 0..=96 {
            let u = column as f32 / 96.;
            let amplitude = (std::f32::consts::PI * u).sin() * (0.35 + 0.65 * t);
            let y = 0.5
                + amplitude
                    * (0.27 * (u * 10. - mix * 4. + (1. - t) * 3.).sin()
                        + 0.16 * (u * 18. + mix * 3.).cos());
            let point = bounds.origin + point(bounds.size.width * u, bounds.size.height * y);
            if column == 0 {
                path.move_to(point);
            } else {
                path.line_to(point);
            }
        }
        if let Ok(path) = path.build() {
            window.paint_path(
                path,
                linear_gradient(
                    90.,
                    linear_color_stop(rgba(0xb297ff9a), 0.),
                    linear_color_stop(rgba(0x55e8d16a), 1.),
                ),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{HISTORY, History};

    #[test]
    fn live_history_keeps_exactly_one_departing_sample_for_interpolation() {
        let mut history = History::default();
        for i in 0..HISTORY * 3 {
            history.push((0., i as f32, false));
        }
        assert_eq!(history.samples.len(), HISTORY + 1);
        assert_eq!(history.samples[0].1, (2 * HISTORY - 1) as f32);
        assert_eq!(history.samples[1].1, (2 * HISTORY) as f32);
        assert_eq!(history.samples[HISTORY].1, (3 * HISTORY - 1) as f32);
    }
}
