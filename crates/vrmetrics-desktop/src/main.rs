#[cfg(windows)]
mod desktop {
    use gpui_kit::{
        App, AppContext, Bounds, Context, QuitMode, TaskExt, Window, WindowBounds, WindowOptions,
        div, prelude::*, px, rgb, size,
    };

    const CANVAS: u32 = 0x0c111b;
    const PANEL: u32 = 0x151e2d;
    const ACCENT: u32 = 0x66e2cf;
    const MUTED: u32 = 0xa1b1c7;
    const SELECTED: u32 = 0x1a373e;

    #[derive(Clone, Copy)]
    struct Page {
        title: &'static str,
        rows: &'static [&'static str],
    }
    const PAGES: &[Page] = &[
        Page {
            title: "Overview",
            rows: &[
                "CPU usage",
                "RAM used",
                "GPU utilization",
                "SteamVR frame rate",
            ],
        },
        Page {
            title: "System",
            rows: &[
                "CPU usage",
                "RAM used",
                "Commit",
                "Pagefile",
                "Disk throughput",
                "Network throughput",
            ],
        },
        Page {
            title: "GPU",
            rows: &["Utilization", "Dedicated memory", "Temperature", "Power"],
        },
        Page {
            title: "SteamVR",
            rows: &[
                "Runtime",
                "Frame rate",
                "GPU frame time (p95)",
                "Dropped frames",
                "Reprojected frames",
            ],
        },
        Page {
            title: "Sessions",
            rows: &["Current session", "Session history"],
        },
        Page {
            title: "Integrations",
            rows: &["VRChat (optional)", "Telegraf (optional)"],
        },
        Page {
            title: "Settings",
            rows: &["Sampling interval", "Output destination"],
        },
    ];

    use std::time::Duration;
    use vrmetrics_core::Field;
    use vrmetrics_ipc::{Snapshot, Source};

    #[derive(Default, PartialEq)]
    struct DisplayState {
        sequence: Option<u64>,
        dropped: u64,
        ram: Option<i64>,
        commit: Option<i64>,
    }
    impl DisplayState {
        fn from_snapshot(s: Snapshot) -> Self {
            let bytes = |key: &str| -> Option<i64> {
                let Source::Ready(rows) = s.sources.get("memory")? else {
                    return None;
                };
                let row = rows.iter().find(|r| r.measurement == "system")?;
                match row.fields.get(key)? {
                    Field::Integer(n) if *n >= 0 => Some(*n),
                    _ => None,
                }
            };
            Self {
                sequence: Some(s.sequence),
                dropped: s.dropped,
                ram: bytes("ram_used_bytes"),
                commit: bytes("commit_used_bytes"),
            }
        }
        fn status(&self) -> String {
            match self.sequence {
                Some(seq) => format!("Connected  /  Snapshot {seq}  /  Dropped {}", self.dropped),
                None => "Collector offline  /  Retrying…".into(),
            }
        }
        fn value(&self, label: &str) -> String {
            let bytes = match label {
                "RAM used" => self.ram,
                "Commit" => self.commit,
                _ => None,
            };
            bytes
                .map(|n| format!("{:.2} GiB", n as f64 / 1073741824.))
                .unwrap_or_else(|| "Unavailable".into())
        }
    }

    struct Dashboard {
        page: Page,
        state: DisplayState,
    }
    impl Dashboard {
        fn new(cx: &mut Context<Self>) -> Self {
            cx.spawn(async move |this, cx| {
                loop {
                    let next = cx
                        .background_executor()
                        .spawn(async {
                            vrmetrics_ipc::read_snapshot()
                                .map(DisplayState::from_snapshot)
                                .unwrap_or_default()
                        })
                        .await;
                    if this
                        .update(cx, |view, cx| {
                            if view.state != next {
                                if view.state.sequence.is_some() != next.sequence.is_some() {
                                    eprintln!(
                                        "Collector {}",
                                        if next.sequence.is_some() {
                                            "connected"
                                        } else {
                                            "disconnected"
                                        }
                                    );
                                }
                                view.state = next;
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(1)).await;
                }
            })
            .detach();
            Self {
                page: PAGES[0],
                state: DisplayState::default(),
            }
        }
    }
    #[test]
    fn missing_is_distinct_from_observed_zero() {
        let mut s = Snapshot::default();
        s.sources.insert(
            "memory".into(),
            Source::Ready(vec![vrmetrics_core::MetricSample {
                measurement: "system".into(),
                tags: Default::default(),
                fields: [("ram_used_bytes".into(), Field::Integer(0))].into(),
                timestamp_ns: 1,
            }]),
        );
        let display = DisplayState::from_snapshot(s.clone());
        assert_eq!(display.value("RAM used"), "0.00 GiB");
        assert_eq!(display.value("Commit"), "Unavailable");
        s.sources.insert("memory".into(), Source::Stale);
        assert_eq!(
            DisplayState::from_snapshot(s).value("RAM used"),
            "Unavailable"
        );
        assert_eq!(DisplayState::default().value("RAM used"), "Unavailable");
    }
    impl Render for Dashboard {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            let nav = div()
                .w(px(190.))
                .h_full()
                .flex_none()
                .bg(rgb(PANEL))
                .flex()
                .flex_col()
                .gap_1()
                .p_3()
                .child(
                    div()
                        .p_3()
                        .mb_4()
                        .text_xl()
                        .text_color(rgb(ACCENT))
                        .child("VRMetrics"),
                )
                .children(PAGES.iter().copied().map(|page| {
                    let active = self.page.title == page.title;
                    div()
                        .id(page.title)
                        .rounded_md()
                        .px_3()
                        .py_2()
                        .cursor_pointer()
                        .text_color(rgb(if active { ACCENT } else { MUTED }))
                        .bg(rgb(if active { SELECTED } else { PANEL }))
                        .hover(|s| s.bg(rgb(SELECTED)))
                        .on_click(cx.listener(move |view, _, _, cx| {
                            view.page = page;
                            cx.notify();
                        }))
                        .child(page.title)
                }));
            let body = div()
                .id("content")
                .overflow_y_scroll()
                .flex_1()
                .h_full()
                .p_6()
                .child(div().text_2xl().mb_2().child(self.page.title))
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(MUTED))
                        .mb_6()
                        .child(self.state.status()),
                )
                .children(self.page.rows.iter().map(|&label| {
                    div()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .mb_2()
                        .px_4()
                        .py_3()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(label)
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(MUTED))
                                .child(self.state.value(label)),
                        )
                }));
            div()
                .size_full()
                .flex()
                .bg(rgb(CANVAS))
                .text_color(rgb(0xedf3fa))
                .child(nav)
                .child(body)
        }
    }
    #[test]
    fn navigation_has_unique_destinations() {
        assert_eq!(PAGES[0].title, "Overview");
        assert_eq!(PAGES.len(), 7);
        for (i, page) in PAGES.iter().enumerate() {
            assert!(!page.rows.is_empty());
            assert!(PAGES[..i].iter().all(|other| other.title != page.title));
        }
    }
    pub fn run() {
        gpui_kit::application()
            .with_quit_mode(QuitMode::LastWindowClosed)
            .run(|cx: &mut App| {
                gpui_kit::init(cx);
                let bounds = Bounds::centered(None, size(px(900.0), px(560.0)), cx);
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(650.), px(490.))),
                        ..Default::default()
                    },
                    cx,
                    |_, cx| cx.new(Dashboard::new),
                )
                .detach_and_log_err(cx);
                cx.activate(true);
            });
    }
}

#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let _guard = vrmetrics_ipc::desktop_guard()?;
    desktop::run();
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VRMetrics desktop currently supports Windows only.");
    std::process::exit(1);
}
