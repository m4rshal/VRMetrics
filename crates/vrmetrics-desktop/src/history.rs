use crate::metrics::format_value;
use gpui_kit::{PathBuilder, canvas, div, point, prelude::*, px, rgb};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

#[cfg(debug_assertions)]
pub static PAINTED: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

const LIMIT: usize = 300;
const WINDOW: Duration = Duration::from_secs(LIMIT as u64);
type Values = [Option<f64>; 6];
#[derive(Default)]
pub struct History(VecDeque<(Instant, Values)>);
impl History {
    #[cfg(debug_assertions)]
    pub fn points(&self) -> usize {
        self.0.iter().filter(|(_, v)| v[0].is_some()).count()
    }
    pub fn record(&mut self, now: Instant, values: Values) {
        while self.0.len() >= LIMIT
            || self
                .0
                .front()
                .is_some_and(|(t, _)| now.duration_since(*t) >= WINDOW)
        {
            self.0.pop_front();
        }
        self.0.push_back((now, values));
    }
    pub fn reset_disk(&mut self) {
        for (_, v) in &mut self.0 {
            v[3] = None;
        }
    }
    pub fn charts(&self, secondary: Option<char>) -> impl IntoElement {
        self.draw([
            ("Utilization", "CPU", "RAM".into(), "usage_pct"),
            (
                "Disk activity",
                "C:",
                secondary.map(|c| format!("{c}:")).unwrap_or_default(),
                "active_pct",
            ),
            ("Busiest NIC", "RX", "TX".into(), "rx_bytes_sec"),
        ])
    }
    pub fn gpu_charts(&self) -> impl IntoElement {
        self.draw([
            (
                "Utilization",
                "GPU",
                "Memory controller".into(),
                "utilization_pct",
            ),
            (
                "Memory",
                "Dedicated",
                "Shared".into(),
                "dedicated_used_bytes",
            ),
            ("Clocks", "GPU", "Memory".into(), "graphics_mhz"),
        ])
    }
    fn draw(
        &self,
        specs: [(&'static str, &'static str, String, &'static str); 3],
    ) -> impl IntoElement {
        let last = self.0.back().map(|(_, v)| *v).unwrap_or_default();
        let mut group = div().flex().gap_2().mb_3();
        for (index, (title, a, b, key)) in specs.into_iter().enumerate() {
            let offset = index * 2;
            let auto = !key.ends_with("_pct");
            let lines = if b.is_empty() { 1 } else { 2 };
            let ceiling = if auto {
                self.0
                    .iter()
                    .flat_map(|(_, v)| v[offset..offset + 2].iter().flatten().copied())
                    .fold(1., f64::max)
            } else {
                100.
            };
            let samples = self
                .0
                .iter()
                .map(|(t, v)| {
                    let age = self.0.back().unwrap().0.duration_since(*t).as_secs_f32();
                    (age, [v[offset], v[offset + 1]])
                })
                .collect::<Vec<_>>();
            let colors = [0x66e2cf, 0x9eb8ff];
            let mut card = div()
                .flex_1()
                .min_w_0()
                .rounded_md()
                .bg(rgb(0x151e2d))
                .p_3()
                .text_sm()
                .child(div().flex().justify_between().child(title).child(
                    div().text_xs().text_color(rgb(0xa1b1c7)).child(if auto {
                        format_value(key, Some(ceiling))
                    } else {
                        "100%".to_string()
                    }),
                ));
            for (i, label) in [a, &b].into_iter().enumerate() {
                card = card.child(
                    div()
                        .text_color(rgb(colors[i]))
                        .text_xs()
                        .child(if i < lines {
                            format!("{label}   {}", format_value(key, last[offset + i]))
                        } else {
                            String::from(" ")
                        }),
                );
            }
            group = group.child(
                card.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, win, _| {
                            let pos = |x: f32, y: f32| {
                                point(
                                    bounds.origin.x + bounds.size.width * x,
                                    bounds.origin.y + px(2.) + (bounds.size.height - px(4.)) * y,
                                )
                            };
                            let mut grid = PathBuilder::stroke(px(1.));
                            for i in 0..=4 {
                                let y = i as f32 / 4.;
                                grid.move_to(pos(0., y));
                                grid.line_to(pos(1., y));
                            }
                            if let Ok(p) = grid.build() {
                                win.paint_path(p, rgb(0x28354a));
                            }
                            for i in 0..lines {
                                let mut path = PathBuilder::stroke(px(1.7));
                                let mut prev = None;
                                let mut drawn = false;
                                for &(age, values) in &samples {
                                    if let Some(n) = values[i] {
                                        let p = pos(
                                            1. - age / LIMIT as f32,
                                            1. - (n / ceiling).clamp(0., 1.) as f32,
                                        );
                                        if prev.is_some_and(|t: f32| t - age < 2.) {
                                            path.line_to(p);
                                            drawn = true;
                                        } else {
                                            path.move_to(p);
                                        }
                                        prev = Some(age);
                                    } else {
                                        prev = None;
                                    }
                                }
                                if drawn && let Ok(p) = path.build() {
                                    win.paint_path(p, rgb(colors[i]));
                                    #[cfg(debug_assertions)]
                                    PAINTED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                                }
                            }
                        },
                    )
                    .w_full()
                    .h(px(76.)),
                )
                .child(
                    div()
                        .flex()
                        .justify_between()
                        .text_xs()
                        .text_color(rgb(0xa1b1c7))
                        .child("−5 min")
                        .child("Now"),
                ),
            );
        }
        group
    }
}
#[test]
fn expiry_capacity_and_gaps() {
    let mut h = History::default();
    let start = Instant::now();
    for i in 0..=350 {
        h.record(start + Duration::from_secs(i), [Some(i as f64); 6]);
    }
    assert_eq!(h.0.len(), 300);
    assert_eq!(h.0[0].1[0], Some(51.));
    h.reset_disk();
    assert!(h.0.iter().all(|(_, v)| v[3].is_none()));
    h.record(start + Duration::from_secs(650), [None; 6]);
    assert_eq!(h.0.len(), 1);
    assert_eq!(h.0[0].1, [None; 6]);
}
