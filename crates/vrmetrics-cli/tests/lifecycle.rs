#![cfg(windows)]
use std::{
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use vrmetrics_ipc::Source;
#[cfg(not(debug_assertions))]
use vrmetrics_ipc::read_snapshot;
#[cfg(debug_assertions)]
fn read_snapshot() -> std::io::Result<vrmetrics_ipc::Snapshot> {
    vrmetrics_ipc::read_test_snapshot(std::process::id())
}

fn command(seconds: &str) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_vrmetrics-cli"));
    #[cfg(debug_assertions)]
    cmd.env("VRMETRICS_TEST_ID", std::process::id().to_string());
    cmd.args(["--run-for", seconds]).stdout(Stdio::piped());
    cmd
}
struct OwnedChild(Child);
impl Drop for OwnedChild {
    fn drop(&mut self) {
        if self.0.try_wait().unwrap().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}
fn wait_ready(child: &mut Child) -> u64 {
    let end = Instant::now() + Duration::from_secs(5);
    loop {
        assert!(
            child.try_wait().unwrap().is_none(),
            "test host exited; is another collector running?"
        );
        let result = read_snapshot();
        if let Ok(ref snapshot) = result
            && let Some(Source::Ready(rows)) = snapshot.sources.get("memory")
            && rows.iter().any(|r| r.fields.contains_key("ram_used_bytes"))
            && let Some(Source::Ready(process)) = snapshot.sources.get("process")
            && process.iter().any(|r| r.measurement == "session_status")
            && let Some(steamvr) = snapshot.sources.get("steamvr")
        {
            let info = snapshot.collector.as_ref().expect("Collector metadata");
            assert_eq!(info.version, env!("CARGO_PKG_VERSION"));
            for key in ["gpu_model", "process", "sessions"] {
                assert!(info.capabilities.iter().any(|c| c == key));
            }
            assert!(info.capabilities.iter().any(|c| c == "steamvr"));
            assert!(info.capabilities.iter().any(|c| c == "steamvr_present"));
            // SteamVR の有無に関わらず、状態は必ず報告される。欠損を 0 の値として出さない。
            match steamvr {
                Source::Ready(rows) => assert!(rows.iter().any(|r| {
                    r.measurement == "steamvr_status" && r.fields.contains_key("runtime") && r.fields.contains_key("openvr_connected")
                        && matches!(
                            r.fields.get("state"),
                            Some(vrmetrics_core::Field::Text(s))
                                if matches!(s.as_str(), "not_running" | "no_hmd" | "active" | "connection_error" | "connecting")
                        )
                })),
                other => panic!("steamvr collector not ready: {other:?}"),
            }
            return snapshot.sequence;
        }
        assert!(Instant::now() < end, "no snapshot: {result:?}");
        sleep(Duration::from_millis(80));
    }
}

#[test]
fn preflight_checks_the_version_and_required_features_without_binding() {
    for (version, feature, expected) in [
        (env!("CARGO_PKG_VERSION"), "steamvr_present", true),
        (env!("CARGO_PKG_VERSION"), "not_supported", false),
        ("unexpected-version", "steamvr_present", false),
    ] {
        let output = Command::new(env!("CARGO_BIN_EXE_vrmetrics-cli"))
            .args(["--check-compatibility", version, feature])
            .output()
            .unwrap();
        assert_eq!(output.status.success(), expected);
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn normal_exit_crash_and_restart() {
    let mut host = OwnedChild(command("12").spawn().unwrap());
    let first = wait_ready(&mut host.0);
    let duplicate = command("1").output().unwrap();
    assert!(!duplicate.status.success());
    assert!(duplicate.stdout.is_empty());
    assert!(String::from_utf8_lossy(&duplicate.stderr).contains("Collector pipe"));
    sleep(Duration::from_millis(1100));
    assert!(wait_ready(&mut host.0) > first);
    host.0.kill().unwrap();
    assert!(!host.0.wait().unwrap().success());
    assert!(read_snapshot().is_err());
    let mut next = OwnedChild(command("2").spawn().unwrap());
    wait_ready(&mut next.0);
    assert!(next.0.wait().unwrap().success());
    assert!(read_snapshot().is_err());
    let final_run = command("1").output().unwrap();
    assert!(final_run.status.success());
    assert!(final_run.stdout.is_empty());
    #[cfg(debug_assertions)]
    for _ in 0..2 {
        let mut managed = OwnedChild(command("15").spawn().unwrap());
        wait_ready(&mut managed.0);
        vrmetrics_ipc::stop_test_collector(std::process::id()).unwrap();
        assert!(managed.0.wait().unwrap().success());
        assert!(read_snapshot().is_err());
    }
}
