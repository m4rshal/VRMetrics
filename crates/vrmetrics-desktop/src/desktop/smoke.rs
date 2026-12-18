//! Debug 版の隔離されたパイプでだけ実行する GPUI 結合試験。
use super::*;
pub(super) fn start(cx: &mut Context<Dashboard>) {
    cx.spawn(async move |this, cx| {
        for (wait, step) in [
            (5, 0),
            (7, 9),
            (10, 1),
            (2, 2),
            (17, 3),
            (2, 4),
            (2, 5),
            (3, 6),
            (3, 7),
            (3, 8),
        ] {
            cx.background_executor()
                .timer(Duration::from_secs(wait))
                .await;
            if this
                .update(cx, |v, cx| {
                    let Some(tray) = v.tray.as_ref() else {
                        eprintln!("Tray unavailable");
                        cx.quit();
                        return;
                    };
                    eprintln!(
                        "step={step} tray={} visible={} renders={} cpu_points={} paths={} connected={} {}",
                        tray.ready(),
                        tray.visible(),
                        v.renders,
                        v.history.points(),
                        crate::history::PAINTED.load(std::sync::atomic::Ordering::Relaxed),
                        v.state.0.is_some(),
                        v.message
                    );
                    match step {
                        0 if v.state.gpu_id(None).is_some() => {
                            eprintln!("GPU charts active");
                            v.page=PAGES[2];
                            cx.notify();
                        }
                        9 => {
                            v.page=PAGES[3];
                            cx.notify();
                        }
                        1 => {
                            eprintln!("SteamVR chart samples={} latest={:?}",v.steamvr_history.points(),v.state.steamvr_trends());
                            tray.hide();
                        },
                        3 => tray.test_restore(),
                        4 => {
                            v.page = PAGES[1];
                            cx.notify();
                        }
                        5 => v.manage(Action::Restart, cx),
                        6 => v.manage(Action::Stop, cx),
                        7 => v.manage(Action::Start, cx),
                        8 => cx.quit(),
                        _ => {}
                    }
                })
                .is_err()
            {
                break;
            }
        }
    })
    .detach();
}
