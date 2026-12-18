#[cfg(any(windows, test))]
mod host;

#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
#[cfg(windows)]
fn main() -> std::io::Result<()> {
    use std::{
        io,
        sync::atomic::{AtomicBool, Ordering},
        time::{Duration, Instant},
    };
    use vrmetrics_ipc::Server;
    use windows::Win32::System::Console::{CTRL_BREAK_EVENT, CTRL_C_EVENT, SetConsoleCtrlHandler};
    static STOP: AtomicBool = AtomicBool::new(false);
    unsafe extern "system" fn signal(code: u32) -> windows::core::BOOL {
        if matches!(code, CTRL_C_EVENT | CTRL_BREAK_EVENT) {
            STOP.store(true, Ordering::Release);
            true.into()
        } else {
            false.into()
        }
    }
    let args: Vec<_> = std::env::args().skip(1).collect();
    if args.as_slice() == ["--third-party-notices"] {
        eprintln!("{}", include_str!("../PCI-IDS-LICENSE.txt"));
        return Ok(());
    }
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: vrmetrics-cli [--run-for SECONDS | --third-party-notices]",
        )
    };
    let limit = match args.as_slice() {
        [] => None,
        [flag, n] if flag == "--run-for" => {
            Some(Duration::from_secs(n.parse().map_err(|_| invalid())?))
        }
        _ => return Err(invalid()),
    };
    let mut server = Server::bind().map_err(|err| {
        io::Error::new(err.kind(), format!("Cannot claim Collector pipe ({err}). Another Collector may already be running. Check the dashboard and use Restart collector if needed."))
    })?;
    let mut control = vrmetrics_ipc::StopListener::bind()
        .map_err(|e| eprintln!("Collector control unavailable: {e}"))
        .ok();
    // SAFETY: コールバックはプロセス終了まで有効で、静的な atomic だけを更新する。
    unsafe { SetConsoleCtrlHandler(Some(signal), true) }?;
    let mut host = host::Host::start(vrmetrics_cli::system_collectors(), 16);
    let start = Instant::now();
    while !STOP.load(Ordering::Acquire) && limit.is_none_or(|d| start.elapsed() < d) {
        if control.as_mut().is_some_and(|c| c.requested()) {
            break;
        }
        server.poll(host.snapshot())?;
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
