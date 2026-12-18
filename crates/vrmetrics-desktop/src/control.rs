use std::{
    io,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
#[derive(Clone, Copy)]
pub enum Action {
    Start,
    Stop,
    Restart,
}
impl Action {
    pub fn run(self) -> io::Result<&'static str> {
        let exe = std::env::current_exe()?.with_file_name("vrmetrics-cli.exe");
        if !matches!(self, Self::Stop) && !exe.is_file() {
            return Err(io::Error::other(
                "Place vrmetrics-cli.exe next to the dashboard",
            ));
        }
        if matches!(self, Self::Stop | Self::Restart) {
            vrmetrics_ipc::stop_collector()?;
            if matches!(self, Self::Stop) {
                return Ok("Collector stopped");
            }
        }

        let mut child = Command::new(exe)
            .creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::inherit())
            .spawn()?;
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(5) {
            thread::sleep(Duration::from_millis(150));
            if child.try_wait()?.is_some() {
                return Err(io::Error::other("Collector exited during startup"));
            }
            if vrmetrics_ipc::read_snapshot().is_ok() {
                return Ok("Collector running");
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}
