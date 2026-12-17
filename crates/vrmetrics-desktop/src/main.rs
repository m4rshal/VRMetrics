#[cfg(windows)]
mod desktop {
    use gpui::{
        App, AppContext, Bounds, Context, IntoElement, ParentElement, QuitMode, Render, Styled,
        TaskExt, Window, WindowBounds, WindowOptions, div, px, rgb, size,
    };

    struct Overview;

    impl Render for Overview {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .flex()
                .flex_col()
                .gap_4()
                .p_6()
                .bg(rgb(0x101827))
                .text_color(rgb(0xe2e8f0))
                .child(div().text_3xl().child("VRMetrics"))
                .child(
                    div()
                        .text_color(rgb(0x94a3b8))
                        .child("VR Performance & Telemetry"),
                )
                .child(
                    div()
                        .bg(rgb(0x1e293b))
                        .rounded_md()
                        .p_4()
                        .flex()
                        .flex_col()
                        .gap_2()
                        .child("Overview")
                        .child("GPUI proof of concept")
                        .child("System / GPU / SteamVR: not connected"),
                )
        }
    }

    pub fn run() {
        gpui_platform::application()
            .with_quit_mode(QuitMode::LastWindowClosed)
            .run(|cx: &mut App| {
                let bounds = Bounds::centered(None, size(px(900.0), px(560.0)), cx);
                cx.open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        ..Default::default()
                    },
                    |_, cx| cx.new(|_| Overview),
                )
                .detach_and_log_err(cx);
                cx.activate(true);
            });
    }
}

#[cfg(windows)]
fn main() {
    desktop::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("VRMetrics desktop currently supports Windows only.");
    std::process::exit(1);
}
