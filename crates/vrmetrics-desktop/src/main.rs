#[cfg(windows)]
mod metrics;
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
            rows: &[],
        },
        Page {
            title: "System",
            rows: &[],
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

    use crate::metrics::DisplayState;
    use std::time::Duration;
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
                                .map(|s| DisplayState(Some(s)))
                                .unwrap_or_default()
                        })
                        .await;
                    if this
                        .update(cx, |view, cx| {
                            if view.state != next {
                                if view.state.0.is_some() != next.0.is_some() {
                                    eprintln!(
                                        "Collector {}",
                                        if next.0.is_some() {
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
            let sections = match self.page.title {
                "Overview" => self.state.sections(false),
                "System" => self.state.sections(true),
                _ => vec![crate::metrics::Section {
                    title: "Unavailable".into(),
                    rows: self
                        .page
                        .rows
                        .iter()
                        .map(|label| (label.to_string(), "Unavailable".into()))
                        .collect(),
                }],
            };
            let body = div()
                .id(gpui_kit::SharedString::from(format!(
                    "content-{}",
                    self.page.title
                )))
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
                .children(sections.into_iter().map(|section| {
                    div()
                        .rounded_md()
                        .bg(rgb(PANEL))
                        .mb_3()
                        .p_4()
                        .child(
                            div()
                                .text_sm()
                                .text_color(rgb(ACCENT))
                                .mb_2()
                                .child(section.title),
                        )
                        .children(section.rows.into_iter().map(|(label, value)| {
                            div()
                                .py_1()
                                .flex()
                                .gap_2()
                                .items_center()
                                .justify_between()
                                .child(label)
                                .child(div().text_sm().text_color(rgb(MUTED)).child(value))
                        }))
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
            assert!(!page.rows.is_empty() || matches!(page.title, "Overview" | "System"));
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
