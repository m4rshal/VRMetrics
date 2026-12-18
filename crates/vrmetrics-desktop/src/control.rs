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
    "steamvr_diagnostics",
    "process",
    "sessions",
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
fn probe() -> io::Result<Option<vrmetrics_ipc::Snapshot>> {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        match vrmetrics_ipc::read_snapshot() {
            Ok(s) => {
                return compatibility(&s)
                    .map(|()| Some(s))
                    .map_err(io::Error::other);
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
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

    // 専用パイプでのみ実行。旧版・新版ともに通常の Debug バイナリを使う。
    #[cfg(debug_assertions)]
    #[test]
    #[ignore = "scripts/collector-upgrade.ps1 supplies two builds and a private pipe"]
    fn upgrade_from_previous_collector() {
        let id = std::env::var("VRMETRICS_TEST_ID")
            .unwrap()
            .parse::<u32>()
            .unwrap();
        assert!(id > 0);
        let old = std::path::PathBuf::from(std::env::var_os("VRMETRICS_OLD_CLI").unwrap());
        let new = std::path::PathBuf::from(std::env::var_os("VRMETRICS_NEW_CLI").unwrap());
        assert!(
            matches!(vrmetrics_ipc::read_collector(),Err(e) if e.kind()==io::ErrorKind::NotFound)
        );
        let mut legacy = command(&old).args(["--run-for", "25"]).spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(6);
        let snapshot = loop {
            if let Ok((pid, s)) = vrmetrics_ipc::read_collector() {
                assert_eq!(pid, legacy.id());
                break s;
            }
            assert!(Instant::now() < deadline);
            thread::sleep(Duration::from_millis(100));
        };
        assert!(
            compatibility(&snapshot)
                .unwrap_err()
                .contains("missing steamvr_present")
        );
        assert!(Action::Restart.run_at(&old).is_err());
        assert!(legacy.try_wait().unwrap().is_none());
        let result = Action::Restart.run_at(&new).unwrap();
        assert!(legacy.try_wait().unwrap().unwrap().success());
        assert!(compatibility(result.snapshot.as_ref().unwrap()).is_ok());
        let reused = Action::Start.run_at(&new).unwrap();
        assert_eq!(reused.message, "Collector already running");
        Action::Stop.run_at(&new).unwrap();
        assert!(
            matches!(vrmetrics_ipc::read_collector(),Err(e) if e.kind()==io::ErrorKind::NotFound)
        );
    }

    #[test]
    fn empty_capabilities_are_rejected() {
        assert!(compatibility(&with_collector(VERSION, &[])).is_err());
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Start,
    Stop,
    Restart,
}
pub fn collector_path() -> io::Result<std::path::PathBuf> {
    Ok(std::env::current_exe()?.with_file_name("vrmetrics-cli.exe"))
}

fn command(exe: &std::path::Path) -> Command {
    let mut cmd = Command::new(exe);
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::inherit());
    cmd
}

fn preflight(exe: &std::path::Path) -> io::Result<()> {
    let mut check = command(exe)
        .arg("--check-compatibility")
        .arg(VERSION)
        .args(REQUIRED)
        .spawn()?;
    let deadline = Instant::now() + Duration::from_secs(4);
    loop {
        if let Some(status) = check.try_wait()? {
            if status.success() {
                return Ok(());
            }
            return Err(io::Error::other(
                "Update vrmetrics-cli.exe alongside this dashboard before restarting",
            ));
        }
        if Instant::now() >= deadline {
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                "Collector compatibility check timed out",
            ));
        }
        thread::sleep(Duration::from_millis(40));
    }
}

pub struct Outcome {
    pub message: &'static str,
    pub snapshot: Option<vrmetrics_ipc::Snapshot>,
}

impl Action {
    pub fn run(self) -> io::Result<Outcome> {
        let exe = collector_path()?;
        self.run_at(&exe)
    }
    fn run_at(self, exe: &std::path::Path) -> io::Result<Outcome> {
        if matches!(self, Self::Start)
            && let Some(snapshot) = probe()?
        {
            return Ok(Outcome {
                message: "Collector already running",
                snapshot: Some(snapshot),
            });
        }
        eprintln!("Collector {self:?}: {}", exe.display());
        if matches!(self, Self::Restart) {
            preflight(exe)?;
        }
        if matches!(self, Self::Stop | Self::Restart) {
            vrmetrics_ipc::stop_collector().map_err(|e| {
                io::Error::new(e.kind(), format!("Cannot confirm Collector shutdown: {e}"))
            })?;
            if matches!(self, Self::Stop) {
                return Ok(Outcome {
                    message: "Collector stopped",
                    snapshot: None,
                });
            }
        }
        let mut child = command(exe).spawn()?;
        let pid = child.id();
        eprintln!("Started Collector PID {pid}: {}", exe.display());
        let deadline = Instant::now() + Duration::from_secs(6);
        loop {
            thread::sleep(Duration::from_millis(120));
            if let Some(status) = child.try_wait()? {
                return Err(io::Error::other(format!(
                    "Collector PID {pid} exited during startup ({status})"
                )));
            }
            let reason = match vrmetrics_ipc::read_collector() {
                Ok((owner, _)) if owner != pid => {
                    format!("Collector pipe owned by PID {owner}, expected {pid}")
                }
                Ok((_, snapshot)) => match compatibility(&snapshot) {
                    Ok(()) => {
                        return Ok(Outcome {
                            message: "Collector running",
                            snapshot: Some(snapshot),
                        });
                    }
                    Err(reason) => reason,
                },
                Err(err) => err.to_string(),
            };
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("Collector startup timed out: {reason}"),
                ));
            }
        }
    }
}
