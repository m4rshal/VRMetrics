use std::{
    io,
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
const VERSION: &str = env!("CARGO_PKG_VERSION");
const REQUIRED: &[&str] = &[
    "cpu",
    "memory",
    "disk",
    "network",
    "gpu",
    "gpu_model",
    "steamvr",
    "steamvr_present",
];

pub fn compatibility(s: &vrmetrics_ipc::Snapshot) -> Result<(), String> {
    let Some(info) = &s.collector else {
        return Err(format!(
            "Legacy Collector (version unknown) / GUI {VERSION} / Use Restart collector"
        ));
    };
    if info.version != VERSION {
        return Err(format!(
            "Version mismatch: Collector {} / GUI {VERSION} / Use Restart collector",
            info.version
        ));
    }
    let missing: Vec<_> = REQUIRED
        .iter()
        .copied()
        .filter(|key| !info.capabilities.iter().any(|c| c == key))
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "Collector {VERSION} missing {} / Use Restart collector",
            missing.join(", ")
        ));
    }
    Ok(())
}

// 同時に GUI が読み取り中の場合、単一インスタンスのパイプが一時的に使用中になる。
fn probe() -> io::Result<bool> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match vrmetrics_ipc::read_snapshot() {
            Ok(s) => return compatibility(&s).map(|()| true).map_err(io::Error::other),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            Err(e) if e.raw_os_error() == Some(231) && Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(60))
            }
            // 未知の版番号のフレームは、旧版や別版の Collector が占有している可能性が高い。
            Err(e) if e.kind() == io::ErrorKind::InvalidData => {
                return Err(io::Error::other(format!(
                    "Collector protocol not recognized / GUI {VERSION} / Use Restart collector"
                )));
            }
            Err(e) => return Err(e),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vrmetrics_ipc::{CollectorInfo, Snapshot};

    fn with_collector(version: &str, capabilities: &[&str]) -> Snapshot {
        Snapshot {
            collector: Some(CollectorInfo {
                version: version.into(),
                capabilities: capabilities.iter().map(|c| c.to_string()).collect(),
            }),
            ..Default::default()
        }
    }

    #[test]
    fn same_version_with_required_capabilities_is_reusable() {
        assert!(compatibility(&with_collector(VERSION, REQUIRED)).is_ok());
    }

    #[test]
    fn extra_capabilities_do_not_block_reuse() {
        let mut caps = REQUIRED.to_vec();
        caps.push("future_feature");
        assert!(compatibility(&with_collector(VERSION, &caps)).is_ok());
    }

    #[test]
    fn legacy_collector_without_metadata_is_rejected() {
        let err = compatibility(&Snapshot::default()).unwrap_err();
        assert!(err.contains("Legacy Collector"), "{err}");
        assert!(err.contains("Restart collector"), "{err}");
    }

    #[test]
    fn version_mismatch_names_both_versions() {
        let err = compatibility(&with_collector("0.0.0", REQUIRED)).unwrap_err();
        assert!(err.contains("Version mismatch"), "{err}");
        assert!(err.contains("0.0.0") && err.contains(VERSION), "{err}");
    }

    #[test]
    fn missing_capabilities_are_listed_individually() {
        let err = compatibility(&with_collector(
            VERSION,
            &["cpu", "memory", "disk", "network"],
        ))
        .unwrap_err();
        assert!(err.contains("gpu, gpu_model"), "{err}");
        assert!(!err.contains("cpu"), "{err}");
    }

    #[test]
    fn empty_capabilities_are_rejected() {
        assert!(compatibility(&with_collector(VERSION, &[])).is_err());
    }
}

#[derive(Clone, Copy)]
pub enum Action {
    Start,
    Stop,
    Restart,
}
impl Action {
    pub fn run(self) -> io::Result<&'static str> {
        if matches!(self, Self::Start) && probe()? {
            return Ok("Collector already running");
        }
        let exe = std::env::current_exe()?.with_file_name("vrmetrics-cli.exe");
        if !matches!(self, Self::Stop) && !exe.is_file() {
            return Err(io::Error::other(
                "Place vrmetrics-cli.exe next to the dashboard",
            ));
        }
        if matches!(self, Self::Stop | Self::Restart) {
            vrmetrics_ipc::stop_collector().map_err(|e| {
                io::Error::other(format!(
                    "Cannot stop Collector ({e}). Stop it manually, then use Start collector."
                ))
            })?;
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
            let exited = child.try_wait()?.is_some();
            if probe()? {
                return Ok("Collector running");
            }
            if exited {
                return Err(io::Error::other("Collector exited during startup"));
            }
        }
        Err(io::ErrorKind::TimedOut.into())
    }
}
