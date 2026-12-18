#[cfg(windows)]
mod control;
#[cfg(windows)]
mod drives;
#[cfg(windows)]
mod history;
#[cfg(windows)]
mod metrics;
#[cfg(windows)]
mod settings;
#[cfg(windows)]
mod tray;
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
            rows: &[],
        },
        Page {
            title: "SteamVR",
            rows: &[],
        },
        Page {
            title: "Sessions",
            rows: &["Current session", "Session history"],
        },
        Page {
            title: "Integrations",
            rows: &["VRChat (optional)", "HTTP Exporter (Phase 8)"],
        },
        Page {
            title: "Settings",
            rows: &[],
        },
    ];

    use crate::metrics::DisplayState;
    use crate::{control::Action, drives::Drives, history::History, settings, tray::Tray};
    use std::time::{Duration, Instant};
    #[cfg(debug_assertions)]
    mod smoke;
    struct Dashboard {
        page: Page,
        state: DisplayState,
        drives: Drives,
        secondary: Option<char>,
        login: bool,
        tray: Option<Tray>,
        history: History,
        gpu_history: History,
        steamvr_history: History,
        gpu_choice: Option<String>,
        last_gpu: Option<String>,
        message: String,
        selected_session: Option<String>,
        confirm_clear: bool,
        busy: bool,
        last_action: Option<Instant>,
        #[cfg(debug_assertions)]
        renders: u64,
    }
    impl Dashboard {
        fn new(window: &Window, cx: &mut Context<Self>) -> Self {
            let mut view = Self {
                page: PAGES[0],
                state: DisplayState::default(),
                drives: Drives::default(),
                secondary: None,
                login: false,
                tray: Tray::attach(window),
                history: History::default(),
                gpu_history: History::default(),
                steamvr_history: History::default(),
                gpu_choice: None,
                last_gpu: None,
                message: String::new(),
                selected_session: None,
                confirm_clear: false,
                busy: false,
                last_action: None,
                #[cfg(debug_assertions)]
                renders: 0,
            };
            match (settings::secondary(), settings::login(), settings::gpu()) {
                (Ok(d), Ok(l), Ok(g)) => {
                    view.gpu_choice = g;
                    view.secondary = d;
                    view.login = l;
                }
                _ => view.message = "Cannot read preferences".into(),
            }
            #[cfg(debug_assertions)]
            if super::smoke_enabled() {
                smoke::start(cx);
            }
            if std::env::args_os().any(|a| a == "--login") {
                view.manage(Action::Start, cx);
            }
            cx.spawn(async move |this, cx| {
                loop {
                    let map = cx
                        .background_executor()
                        .spawn(async { Drives::scan() })
                        .await;
                    if this.update(cx, |v, _| v.drives = map).is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_secs(3)).await;
                }
            })
            .detach();
            cx.spawn(async move |this, cx| {
                loop {
                    let start = Instant::now();
                    let next = cx
                        .background_executor()
                        .spawn(async { DisplayState(vrmetrics_ipc::read_snapshot().ok()) })
                        .await;
                    if this
                        .update(cx, |view, cx| {
                            if view.busy || view.last_action.is_some_and(|t| t >= start) {
                                return;
                            }
                            if next.0.is_some()
                                && next.warning().is_none()
                                && view.message.starts_with("Collector: ")
                                && (view.state.warning().is_some()
                                    || view.state.0.is_none()
                                    || view.message.contains("Restart collector"))
                            {
                                view.message.clear();
                            }
                            if view.state.0.is_some() != next.0.is_some()
                                || view.state.warning() != next.warning()
                            {
                                eprintln!("{}", next.status());
                            }
                            let now = Instant::now();
                            view.history
                                .record(now, next.trends(&view.drives, view.secondary));
                            if let Some(id) = next.gpu_id(view.gpu_choice.as_deref())
                                && view.last_gpu.as_deref() != Some(id)
                            {
                                view.gpu_history = History::default();
                                view.last_gpu = Some(id.into());
                            }
                            view.gpu_history
                                .record(now, next.gpu_trends(view.gpu_choice.as_deref()));
                            view.steamvr_history
                                .record_sample(now, next.steamvr_trends());
                            view.state = next;
                            if view.tray.as_ref().is_none_or(Tray::visible) {
                                cx.notify();
                            }
                        })
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_secs(1).saturating_sub(start.elapsed()))
                        .await;
                }
            })
            .detach();
            view
        }
        fn gpu_options(&self, cx: &mut Context<Self>) -> impl IntoElement {
            let mut choices = vec![(None, "Auto".to_owned())];
            for (id, label) in self.state.gpu_choices() {
                choices.push((Some(id.to_string()), label));
            }
            if let Some(id) = &self.gpu_choice
                && !choices.iter().any(|(c, _)| c.as_ref() == Some(id))
            {
                choices.push((Some(id.clone()), format!("{id}  ·  Unavailable")));
            }
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .items_center()
                .mb_3()
                .text_sm()
                .child(div().text_color(rgb(MUTED)).mr_2().child("Adapter"))
                .children(choices.into_iter().enumerate().map(|(i, (id, label))| {
                    button(("gpu", i), label, self.gpu_choice == id).on_click(cx.listener(
                        move |v, _, _, cx| {
                            match settings::select_gpu(id.as_deref()) {
                                Ok(()) => {
                                    if v.gpu_choice != id {
                                        v.gpu_history = History::default();
                                        v.last_gpu = None;
                                    }
                                    v.gpu_choice = id.clone();
                                    v.message.clear();
                                }
                                Err(e) => v.message = format!("Cannot save GPU: {e}"),
                            }
                            cx.notify();
                        },
                    ))
                }))
        }
        fn manage(&mut self, action: Action, cx: &mut Context<Self>) {
            if self.busy {
                return;
            }
            self.busy = true;
            self.message = "Working…".into();
            cx.notify();
            cx.spawn(async move |this, cx| {
                let result = cx
                    .background_executor()
                    .spawn(async move { action.run() })
                    .await;
                let _ = this.update(cx, |v, cx| {
                    v.busy = false;
                    v.last_action = Some(Instant::now());
                    v.message = match result {
                        Ok(outcome) => {
                            v.state = DisplayState(outcome.snapshot);
                            outcome.message.into()
                        }
                        Err(e)
                            if e.to_string().contains("Use Restart collector")
                                && v.state.warning().is_some() =>
                        {
                            String::new()
                        }
                        Err(e) => format!("Collector: {e}"),
                    };
                    cx.notify();
                });
            })
            .detach();
        }
        fn options(&self, cx: &mut Context<Self>) -> impl IntoElement {
            let mut choices = vec![None];
            choices.extend(self.drives.choices().map(Some));
            if !choices.contains(&self.secondary) {
                choices.push(self.secondary);
            }
            div()
                .flex()
                .flex_wrap()
                .gap_1()
                .items_center()
                .mb_3()
                .text_sm()
                .child(div().text_color(rgb(MUTED)).mr_2().child("Secondary disk"))
                .children(choices.into_iter().enumerate().map(|(i, c)| {
                    let chosen = self.secondary == c;
                    button(
                        ("drive", i),
                        c.map(|d| format!("{d}:"))
                            .unwrap_or_else(|| "None".to_string()),
                        chosen,
                    )
                    .on_click(cx.listener(move |v, _, _, cx| {
                        match settings::select(c) {
                            Ok(()) => {
                                if c != v.secondary {
                                    v.history.reset_disk();
                                }
                                v.secondary = c;
                                v.message.clear();
                            }
                            Err(e) => v.message = format!("Cannot save drive: {e}"),
                        }
                        cx.notify();
                    }))
                }))
        }
    }
    fn button(
        id: impl Into<gpui_kit::ElementId>,
        label: impl Into<String>,
        selected: bool,
    ) -> gpui_kit::Stateful<gpui_kit::Div> {
        div()
            .id(id)
            .rounded_md()
            .px_3()
            .py_1()
            .text_sm()
            .cursor_pointer()
            .bg(rgb(if selected { SELECTED } else { 0x202d42 }))
            .text_color(rgb(if selected { ACCENT } else { 0xd8e3f2 }))
            .hover(|s| s.bg(rgb(0x304259)))
            .child(label.into())
    }
    impl Render for Dashboard {
        fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
            #[cfg(debug_assertions)]
            {
                self.renders += 1;
            }
            let nav = div()
                .w(px(160.))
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
                            view.confirm_clear = false;
                            cx.notify();
                        }))
                        .child(page.title)
                }))
                .child(div().flex_1())
                .when(self.tray.as_ref().is_some_and(Tray::ready), |nav| {
                    nav.child(button("hide", "Hide to tray", false).on_click(cx.listener(
                        |v, _, _, _| {
                            if let Some(t) = &v.tray {
                                t.hide();
                            }
                        },
                    )))
                });
            let mut sections = match self.page.title {
                "Overview" | "System" => {
                    self.state
                        .sections(self.page.title == "System", &self.drives, self.secondary)
                }
                "GPU" => self.state.gpu_sections(self.gpu_choice.as_deref(), true),
                "SteamVR" => self.state.steamvr_sections(true),
                "Sessions" => self
                    .state
                    .session_sections(true, self.selected_session.as_deref()),
                "Settings" => vec![],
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
            if self.page.title == "Overview" {
                sections.splice(
                    2..2,
                    self.state.gpu_sections(self.gpu_choice.as_deref(), false),
                );
                sections.splice(0..0, self.state.session_sections(false, None));
                sections.splice(0..0, self.state.steamvr_sections(false));
            }
            let body = div()
                .id(gpui_kit::SharedString::from(format!(
                    "content-{}",
                    self.page.title
                )))
                .overflow_y_scroll()
                .flex_1()
                .h_full()
                .p_4()
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .mb_1()
                        .child(div().text_2xl().child(self.page.title))
                        .child(
                            div().flex().gap_2().items_center().children(
                                [
                                    ("Start", Action::Start),
                                    ("Stop", Action::Stop),
                                    ("Restart", Action::Restart),
                                ]
                                .into_iter()
                                .filter(|(_, a)| {
                                    !self.busy
                                        && matches!(a, Action::Start) == self.state.0.is_none()
                                })
                                .map(|(label, a)| {
                                    button(label, format!("{label} collector"), false)
                                        .on_click(cx.listener(move |v, _, _, cx| v.manage(a, cx)))
                                }),
                            ),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(rgb(if self.state.warning().is_some() {
                            0xffcd8b
                        } else {
                            MUTED
                        }))
                        .mb_3()
                        .child(if self.busy {
                            "Updating Collector…".into()
                        } else {
                            self.state.status()
                        }),
                )
                .when(
                    self.page.title == "Settings"
                        || self.state.warning().is_some()
                        || self.message.starts_with("Collector: "),
                    |b| {
                        let path = crate::control::collector_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|e| e.to_string());
                        b.child(
                            div()
                                .text_xs()
                                .text_color(rgb(MUTED))
                                .mb_2()
                                .child(format!("Launch target: {path}")),
                        )
                    },
                )
                .when(
                    !self.busy
                        && !self.message.is_empty()
                        && self
                            .state
                            .warning()
                            .is_none_or(|w| !self.message.contains(&w)),
                    |b| {
                        b.child(
                            div()
                                .text_sm()
                                .mb_2()
                                .text_color(rgb(match self.message.as_str() {
                                    "Collector running"
                                    | "Collector already running"
                                    | "Collector stopped" => ACCENT,
                                    "Working…" => MUTED,
                                    _ => 0xffcd8b,
                                }))
                                .child(self.message.clone()),
                        )
                    },
                )
                .when(matches!(self.page.title, "Overview" | "Settings"), |b| {
                    b.child(self.options(cx))
                })
                .when(self.page.title == "Settings", |b| {
                    b.child(
                        div()
                            .bg(rgb(PANEL))
                            .rounded_md()
                            .p_4()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child("Start dashboard and collector at Windows sign-in")
                                    .child(
                                        button(
                                            "login",
                                            if self.login { "On" } else { "Off" },
                                            self.login,
                                        )
                                        .on_click(
                                            cx.listener(|v, _, _, cx| {
                                                match settings::set_login(!v.login) {
                                                    Ok(()) => {
                                                        v.login = !v.login;
                                                        v.message.clear();
                                                    }
                                                    Err(e) => {
                                                        v.message = format!(
                                                            "Cannot save login preference: {e}"
                                                        )
                                                    }
                                                }
                                                cx.notify();
                                            }),
                                        ),
                                    ),
                            )
                            .child(
                                div()
                                    .mt_3()
                                    .text_sm()
                                    .text_color(rgb(MUTED))
                                    .child("Closing this window leaves the collector running."),
                            ),
                    )
                })
                .when(matches!(self.page.title, "Overview" | "System"), |b| {
                    b.child(
                        self.history
                            .charts(self.secondary.filter(|c| !self.drives.shared(*c))),
                    )
                })
                .when(self.page.title == "SteamVR", |b| {
                    b.child(self.steamvr_history.steamvr_charts())
                })
                .when(self.page.title == "GPU", |b| {
                    b.child(self.gpu_options(cx))
                        .child(self.gpu_history.gpu_charts())
                })
                .when(self.page.title == "Sessions", |body| {
                    let choices = self.state.session_choices();
                    let chosen = self
                        .selected_session
                        .as_deref()
                        .filter(|id| choices.iter().any(|(k, _)| k == id))
                        .or_else(|| choices.first().map(|(k, _)| k.as_str()))
                        .map(String::from);
                    body.child(
                        div()
                            .mb_2()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(format!("History   ·   {} / 50", choices.len()))
                            .when(!choices.is_empty() && !self.busy, |b| {
                                b.child(
                                    button(
                                        "clear-history",
                                        if self.confirm_clear {
                                            "Confirm delete all history"
                                        } else {
                                            "Clear history"
                                        },
                                        self.confirm_clear,
                                    )
                                    .on_click(cx.listener(
                                        |v, _, _, cx| {
                                            if !v.confirm_clear {
                                                v.confirm_clear = true;
                                                cx.notify();
                                                return;
                                            }
                                            v.confirm_clear = false;
                                            v.busy = true;
                                            cx.notify();
                                            cx.spawn(async move |this, cx| {
                                                let result = cx
                                                    .background_executor()
                                                    .spawn(async { vrmetrics_ipc::clear_history() })
                                                    .await;
                                                let _ = this.update(cx, |v, cx| {
                                                    v.busy = false;
                                                    v.selected_session = None;
                                                    v.message = match result {
                                                        Ok(()) => String::new(),
                                                        Err(e) => format!("History: {e}"),
                                                    };
                                                    cx.notify();
                                                });
                                            })
                                            .detach();
                                        },
                                    )),
                                )
                            })
                            .when(self.confirm_clear, |b| {
                                b.child(button("cancel-history", "Cancel", false).on_click(
                                    cx.listener(|v, _, _, cx| {
                                        v.confirm_clear = false;
                                        cx.notify();
                                    }),
                                ))
                            }),
                    )
                    .when(!choices.is_empty(), |b| {
                        b.child(
                            div()
                                .id("session-list")
                                .max_h(gpui_kit::px(172.))
                                .overflow_y_scroll()
                                .mb_2()
                                .children(choices.into_iter().enumerate().map(
                                    |(i, (id, label))| {
                                        button(("session", i), label, chosen.as_ref() == Some(&id))
                                            .on_click(cx.listener(move |v, _, _, cx| {
                                                v.selected_session = Some(id.clone());
                                                v.confirm_clear = false;
                                                cx.notify();
                                            }))
                                    },
                                )),
                        )
                    })
                })
                .children(sections.chunks(2).map(|pair| {
                    div()
                        .flex()
                        .gap_2()
                        .mb_2()
                        .children(pair.iter().map(|section| {
                            let cores = section.title == "Logical processors";
                            div()
                                .flex_1()
                                .min_w_0()
                                .rounded_md()
                                .bg(rgb(PANEL))
                                .p_3()
                                .child(
                                    div()
                                        .text_sm()
                                        .text_color(rgb(ACCENT))
                                        .mb_2()
                                        .child(section.title.clone()),
                                )
                                .child(div().flex().flex_wrap().children(section.rows.iter().map(
                                    |(label, value)| {
                                        div()
                                            .when(
                                                matches!(label.as_str(), "Symbol" | "Details")
                                                    && section.title == "OpenVR diagnostics",
                                                |r| r.flex_col(),
                                            )
                                            .when(cores, |r| r.w_1_2().pr_3())
                                            .when(!cores, |r| r.w_full())
                                            .py_1()
                                            .text_sm()
                                            .flex()
                                            .gap_1()
                                            .items_center()
                                            .justify_between()
                                            .child(
                                                div().text_color(rgb(MUTED)).child(label.clone()),
                                            )
                                            .child(value.clone())
                                    },
                                )))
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
            assert!(
                !page.rows.is_empty()
                    || matches!(
                        page.title,
                        "Overview" | "System" | "Settings" | "GPU" | "SteamVR"
                    )
            );
            assert!(PAGES[..i].iter().all(|other| other.title != page.title));
        }
    }
    pub fn run() {
        gpui_kit::application()
            .with_quit_mode(QuitMode::LastWindowClosed)
            .run(|cx: &mut App| {
                gpui_kit::init(cx);
                let bounds = Bounds::centered(None, size(px(1040.0), px(720.0)), cx);
                gpui_kit::open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_min_size: Some(size(px(840.), px(520.))),
                        ..Default::default()
                    },
                    cx,
                    |window, cx| {
                        window.set_window_title("VRMetrics");
                        cx.new(|cx| Dashboard::new(window, cx))
                    },
                )
                .detach_and_log_err(cx);
                cx.activate(true);
            });
    }
}

#[cfg(all(windows, debug_assertions))]
fn smoke_enabled() -> bool {
    std::env::var("VRMETRICS_TEST_ID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
        .is_some()
        && std::env::args_os().any(|a| a == "--phase4-smoke")
}
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    let _guard = vrmetrics_ipc::desktop_guard()?;
    desktop::run();
    #[cfg(debug_assertions)]
    if smoke_enabled() {
        std::thread::sleep(std::time::Duration::from_secs(1));
        let first = vrmetrics_ipc::read_snapshot()?;
        std::thread::sleep(std::time::Duration::from_millis(1200));
        let second = vrmetrics_ipc::read_snapshot()?;
        vrmetrics_ipc::stop_collector()?;
        assert!(second.sequence > first.sequence);
        eprintln!("Collector survived dashboard exit");
    }
    Ok(())
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VRMetrics desktop currently supports Windows only.");
    std::process::exit(1);
}
