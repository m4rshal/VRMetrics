#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}

#[cfg(windows)]
fn main() {
    use openvr::system::event::Event;
    let rounds = if std::env::args().any(|arg| arg == "--watch") {
        90
    } else {
        3
    };
    let mut context = None;
    let mut last = None;

    for i in 0..rounds {
        if i != 0 {
            std::thread::sleep(std::time::Duration::from_secs(1));
        }
        if context.is_none() {
            // SAFETY: 単一スレッドの専用プロセス。描画 API なし。
            // 各 interface はこの反復中だけ借用し、Context 解放後は使用しない。
            match unsafe { openvr::init(openvr::ApplicationType::Background) } {
                Ok(cx) => {
                    context = Some(cx);
                    eprintln!("SteamVR attached");
                }
                Err(err) => {
                    if i % 10 == 0 {
                        eprintln!("SteamVR unavailable: {err:?}");
                    }
                    continue;
                }
            }
        }
        let cx = context.as_ref().expect("initialized above");
        let mut quit = false;
        if let Ok(system) = cx.system() {
            while let Some(info) = system.poll_next_event() {
                if matches!(info.event, Event::Quit(_) | Event::DriverRequestedQuit) {
                    system.acknowledge_quit_exiting();
                    quit = true;
                    break;
                }
            }
        }
        let frame = if quit {
            None
        } else {
            cx.compositor().ok().and_then(|c| c.get_frame_timing(0))
        };
        if let Some(f) = frame {
            if fresh(&mut last, f.m_nFrameIndex, f.m_flSystemTimeInSeconds) {
                eprintln!(
                    "frame={} dropped={}",
                    f.m_nFrameIndex, f.m_nNumDroppedFrames
                );
                let ms = f.m_flTotalRenderGpuMs;
                if ms.is_finite() && ms >= 0. {
                    eprintln!("gpu_ms={ms}");
                }
            }
        } else {
            eprintln!("SteamVR detached or timing unavailable");
            context = None;
            last = None;
        }
    }
}
#[cfg(any(windows, test))]
fn fresh(last: &mut Option<u32>, index: u32, timestamp: f64) -> bool {
    timestamp.is_finite() && timestamp > 0. && last.replace(index) != Some(index)
}
#[test]
fn skip_initial_and_duplicate_frames() {
    let mut last = None;
    assert!(!fresh(&mut last, 0, 0.));
    assert!(fresh(&mut last, 1, 1.));
    assert!(!fresh(&mut last, 1, 1.));
    assert!(fresh(&mut last, 2, 2.));
}
