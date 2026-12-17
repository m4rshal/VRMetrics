#[cfg(any(windows, test))]
mod host;
#[cfg(windows)]
mod memory;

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
    let invalid = || {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: vrmetrics-cli [--run-for SECONDS]",
        )
    };
    let limit = match args.as_slice() {
        [] => None,
        [flag, n] if flag == "--run-for" => {
            Some(Duration::from_secs(n.parse().map_err(|_| invalid())?))
        }
        _ => return Err(invalid()),
    };
    let mut server = Server::bind()?;
    // SAFETY: コールバックはプロセス終了まで有効で、静的な atomic だけを更新する。
    unsafe { SetConsoleCtrlHandler(Some(signal), true) }?;
    let mut host = host::Host::start(vec![Box::new(memory::Memory)], 16);
    let start = Instant::now();
    while !STOP.load(Ordering::Acquire) && limit.is_none_or(|d| start.elapsed() < d) {
        server.poll(host.snapshot())?;
        std::thread::sleep(Duration::from_millis(50));
    }
    Ok(())
}
