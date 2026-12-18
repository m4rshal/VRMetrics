//! SteamVR / OpenVR の本番 Collector。
//!
//! SteamVR 未起動・HMD 未接続でも Collector は止まらず、状態を `steamvr_status` で報告する。
//! 1 回の `collect` は約 1 秒間、20ms 間隔で Compositor のフレーム履歴を読み、1 秒集約を返す。
//! OpenVR の Context はこのワーカースレッドだけが保持する。

mod frames;
mod process;
pub(crate) mod sessions;

use std::{
    thread,
    time::{Duration, Instant},
};

mod api;
mod runtime;
use api::{Context, Failure};
use frames::{Aggregator, Frame, Stats, Summary};
use runtime::Runtime;
use vrmetrics_core::{Collector, Field, MetricSample};

type Error = Box<dyn std::error::Error + Send + Sync>;
const WINDOW: Duration = Duration::from_secs(1);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(20);
const HISTORY_PROBE: u32 = 16;
const PROPERTY_REFRESH_WINDOWS: u32 = 10;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum State {
    #[default]
    NotRunning,
    Connecting,
    NoHmd,
    Active,
    ConnectionError,
}
impl State {
    fn label(self) -> &'static str {
        match self {
            Self::NotRunning => "not_running",
            Self::Connecting => "connecting",
            Self::NoHmd => "no_hmd",
            Self::Active => "active",
            Self::ConnectionError => "connection_error",
        }
    }
}
#[derive(Default)]
struct Link {
    runtime: Runtime,
    state: State,
    failure: Option<Failure>,
    last_logged: Option<Failure>,
    attempts: u32,
    retry: Option<Instant>,
}
impl Link {
    fn observe(&mut self, runtime: Runtime) -> bool {
        if runtime == Runtime::Unknown && self.runtime != Runtime::Stopped {
            return false;
        }
        if self.runtime == runtime {
            return false;
        }
        *self = Self {
            runtime,
            last_logged: self.last_logged.take(),
            state: if runtime == Runtime::Stopped {
                State::NotRunning
            } else {
                State::Connecting
            },
            ..Default::default()
        };
        true
    }
    fn due(&self, now: Instant) -> bool {
        self.runtime != Runtime::Stopped && self.retry.is_none_or(|at| now >= at)
    }
    fn failed(&mut self, err: Failure, now: Instant) {
        use openvr_sys as vr;
        self.attempts = self.attempts.saturating_add(1);
        self.state = match err.code {
            Some(
                vr::EVRInitError_VRInitError_Init_HmdNotFound
                | vr::EVRInitError_VRInitError_Init_HmdNotFoundPresenceFailed,
            ) => State::NoHmd,
            Some(
                vr::EVRInitError_VRInitError_Init_Retry
                | vr::EVRInitError_VRInitError_Init_ShuttingDown,
            ) if self.attempts < 3 => State::Connecting,
            _ => State::ConnectionError,
        };
        if self.last_logged.as_ref() != Some(&err) {
            self.last_logged = Some(err.clone());
            eprintln!(
                "SteamVR {}: {} {} {}",
                err.stage,
                err.code.map_or_else(|| "n/a".into(), |c| c.to_string()),
                err.symbol,
                err.description
            );
        }
        self.failure = Some(err);
        self.retry = Some(now + Duration::from_secs(1 << (self.attempts - 1).min(3)));
    }
    fn ready(&mut self, state: State) {
        self.state = state;
        self.attempts = 0;
        self.retry = None;
        self.failure = None;
        self.last_logged = None;
    }
}

#[derive(Default)]
struct Hmd {
    model: Option<String>,
    refresh_hz: Option<f32>,
    render: Option<(u32, u32)>,
    windows_since_refresh: Option<u32>,
}

/// 1 回の OpenVR 接続。Drop で VR_Shutdown が呼ばれる。
struct Session {
    cx: Context,
    aggregator: Aggregator,
    hmd: Hmd,
}

/// セッションを終わらせる理由。
enum Ended {
    /// SteamVR から終了要求を受けた。
    Quit,
    /// OpenVR インターフェースを取得できなくなった（SteamVR が異常終了した可能性）。
    Lost(Failure),
}
impl From<Failure> for Ended {
    fn from(err: Failure) -> Self {
        Self::Lost(err)
    }
}
#[derive(Default)]
pub struct SteamVr {
    pub(crate) output: Option<std::sync::mpsc::SyncSender<sessions::Scene>>,
    session: Option<Session>,
    link: Link,
}
impl Session {
    /// 1 秒間フレームを観測し、状態と 1 秒集約を返す。
    fn window(&mut self) -> Result<(State, Option<Summary>), Ended> {
        let start = Instant::now();
        while start.elapsed() < WINDOW {
            thread::sleep(SAMPLE_INTERVAL);
            self.pump_events()?;
            if self.hmd_connected()? {
                if let Some(frames) = self.frames()? {
                    self.aggregator.observe(&frames);
                }
            } else {
                self.aggregator.restart();
                self.hmd = Hmd::default();
            }
        }
        if !self.hmd_connected()? {
            // HMD が無い間のフレームは欠損ではないので、次に接続したとき基準から数え直す。
            self.aggregator.restart();
            return Ok((State::NoHmd, None));
        }
        self.refresh_hmd();
        Ok((State::Active, self.aggregator.flush()))
    }

    fn pump_events(&self) -> Result<(), Ended> {
        if self.cx.quitting()? {
            return Err(Ended::Quit);
        }
        Ok(())
    }
    fn hmd_connected(&self) -> Result<bool, Ended> {
        Ok(self.cx.connected()?)
    }

    /// 新しい順・重複なしのフレーム履歴。取得できなければ `None`。
    fn frames(&self) -> Result<Option<Vec<Frame>>, Ended> {
        // 最新の提示回数は変わり得るため、次のフレームを確認してから集計する。
        let mut frames = Vec::with_capacity(HISTORY_PROBE as usize);
        for ago in 1..HISTORY_PROBE {
            let Some(t) = self.cx.timing(ago)? else {
                continue;
            };
            frames.push(Frame {
                index: t.m_nFrameIndex,
                system_time_s: t.m_flSystemTimeInSeconds,
                cpu_ms: t.m_flClientFrameIntervalMs,
                gpu_ms: t.m_flTotalRenderGpuMs,
                compositor_ms: t.m_flCompositorRenderGpuMs,
                dropped: t.m_nNumDroppedFrames,
                presents: t.m_nNumFramePresents,
                flags: t.m_nReprojectionFlags,
            });
        }
        // 履歴より古い要求は最古のフレームを返すため、連続した同一番号を取り除く。
        frames.dedup_by_key(|f| f.index);
        Ok((!frames.is_empty()).then_some(frames))
    }

    fn refresh_hmd(&mut self) {
        let due = match self.hmd.windows_since_refresh {
            None => true,
            Some(n) => n + 1 >= PROPERTY_REFRESH_WINDOWS,
        };
        if !due {
            self.hmd.windows_since_refresh = self.hmd.windows_since_refresh.map(|n| n + 1);
            return;
        }
        self.hmd.windows_since_refresh = Some(0);
        self.cx.refresh(&mut self.hmd);
    }

    fn rows(&self, state: State, summary: Option<&Summary>) -> Vec<MetricSample> {
        let mut rows = Vec::with_capacity(2);
        if let Ok(mut status) = crate::row("steamvr_status") {
            status.fields.insert(
                "hmd_connected".into(),
                Field::Boolean(state == State::Active),
            );
            if let Some(model) = &self.hmd.model {
                status
                    .fields
                    .insert("hmd_model".into(), Field::Text(model.clone()));
            }
            if let Some(hz) = self.hmd.refresh_hz {
                put_float(&mut status, "hmd_refresh_hz", f64::from(hz));
                put_float(&mut status, "frame_budget_ms", 1000. / f64::from(hz));
            }
            if let Some((width, height)) = self.hmd.render {
                put_int(&mut status, "recommended_render_width", width);
                put_int(&mut status, "recommended_render_height", height);
            }
            put_int(&mut status, "session_resets", self.aggregator.resets());
            rows.push(status);
        }
        if let Some(summary) = summary
            && let Ok(mut frame) = crate::row("steamvr_frame")
        {
            put_summary(&mut frame, summary);
            rows.push(frame);
        }
        rows
    }
}

fn put_summary(row: &mut MetricSample, s: &Summary) {
    put_float_opt(row, "app_fps", s.app_fps);
    put_float_opt(row, "compositor_fps", s.compositor_fps);
    put_int(row, "frames", s.frames);
    put_int(row, "missing_frames", s.missing);
    put_int(row, "dropped_frames", s.dropped);
    put_int(row, "reprojected_frames", s.reprojected);
    put_int(row, "motion_smoothing_frames", s.motion_smoothing);
    if s.frames > 0 {
        put_float(
            row,
            "reprojection_rate_pct",
            f64::from(s.reprojected) * 100. / f64::from(s.frames),
        );
    }
    put_stats(row, "cpu_frame", s.cpu);
    put_stats(row, "gpu_frame", s.gpu);
    put_stats(row, "compositor_frame", s.compositor);
}

fn put_stats(row: &mut MetricSample, prefix: &str, stats: Option<Stats>) {
    let Some(stats) = stats else { return };
    put_float(row, &format!("{prefix}_avg_ms"), stats.average);
    put_float(row, &format!("{prefix}_min_ms"), stats.min);
    put_float(row, &format!("{prefix}_max_ms"), stats.max);
    put_float(row, &format!("{prefix}_p95_ms"), stats.p95);
    put_float(row, &format!("{prefix}_p99_ms"), stats.p99);
}

/// 欠損は項目を省く。0 で代用しない。
fn put_float_opt(row: &mut MetricSample, key: &str, value: Option<f64>) {
    if let Some(value) = value {
        put_float(row, key, value);
    }
}

fn put_float(row: &mut MetricSample, key: &str, value: f64) {
    if value.is_finite() {
        row.fields.insert(key.into(), Field::Float(value));
    }
}

fn put_int(row: &mut MetricSample, key: &str, value: u32) {
    row.fields
        .insert(key.into(), Field::Integer(i64::from(value)));
}

impl SteamVr {
    fn observe_runtime(&mut self, runtime: Runtime) -> bool {
        let changed = self.link.observe(runtime);
        if changed {
            // PID 変化や終了を検出した周期で古い関数表とフレーム基準を破棄する。
            self.session = None;
        }
        changed
    }
}

impl Collector for SteamVr {
    fn name(&self) -> &str {
        "steamvr"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        let detected = Runtime::detect();
        let changed = self.observe_runtime(detected);
        if !changed && self.session.is_none() && self.link.due(Instant::now()) {
            match Context::connect() {
                Ok(cx) => {
                    self.session = Some(Session {
                        cx,
                        aggregator: Aggregator::default(),
                        hmd: Hmd::default(),
                    })
                }
                Err(err) => self.link.failed(err, Instant::now()),
            }
        }
        let mut rows = Vec::new();
        let mut scene = sessions::Scene::default();
        if let Some(session) = self.session.as_mut() {
            let before = session.cx.scene().and_then(process::identity);
            match session.window() {
                Ok((state, summary)) => {
                    self.link.ready(state);
                    rows = session.rows(state, summary.as_ref());
                    scene.pid = session.cx.scene();
                    scene.identity = scene.pid.and_then(process::identity);
                    scene.active = state == State::Active;
                    // 窓の前後で同じプロセスの場合だけ集約を渡す（PID 再利用対策）。
                    if scene.active && before.is_some() && before == scene.identity {
                        scene.summary = summary;
                    }
                }
                Err(Ended::Quit) => {
                    self.session = None;
                    self.link.ready(State::Connecting);
                    self.link.retry = Some(Instant::now() + Duration::from_secs(2));
                }
                Err(Ended::Lost(err)) => {
                    self.session = None;
                    self.link.failed(err, Instant::now());
                }
            }
        }
        if let Some(output) = &self.output {
            let _ = output.try_send(scene);
        }
        if rows.is_empty() {
            rows.push(crate::row("steamvr_status")?);
        }
        let status = &mut rows[0];
        let fields = &mut status.fields;
        fields.insert("state".into(), Field::Text(self.link.state.label().into()));
        fields.insert("runtime".into(), Field::Text(detected.label().into()));
        fields.insert(
            "openvr_connected".into(),
            Field::Boolean(self.session.is_some()),
        );
        if let Runtime::Server(pid) = detected {
            put_int(status, "vrserver_pid", pid);
        }
        put_int(status, "attempts", self.link.attempts);
        if let Some(at) = self.link.retry {
            put_float(
                status,
                "retry_sec",
                at.saturating_duration_since(Instant::now()).as_secs_f64(),
            );
        }
        if let Some(err) = &self.link.failure {
            if let Some(code) = err.code {
                status
                    .fields
                    .insert("error_code".into(), Field::Integer(code.into()));
            }
            for (key, value) in [
                ("error_stage", err.stage),
                ("error_symbol", &err.symbol),
                ("error_description", &err.description),
            ] {
                status.fields.insert(key.into(), Field::Text(value.into()));
            }
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "起動中の SteamVR と接続済み HMD が必要"]
    fn reconnect_after_context_drop() {
        let mut collector = SteamVr::default();
        for _ in 0..2 {
            collector.collect().unwrap();
            collector.collect().unwrap();
            assert_eq!(
                collector.link.state,
                State::Active,
                "{:?}",
                collector.link.failure
            );
            assert!(collector.observe_runtime(Runtime::Stopped));
            assert!(collector.session.is_none());
        }
    }

    fn failure(code: i32) -> Failure {
        Failure {
            code: Some(code),
            ..Failure::local("VR_InitInternal")
        }
    }
    #[test]
    fn collector_first_runtime_restart_and_hmd_recovery() {
        let mut link = Link::default();
        let now = Instant::now();
        assert!(link.observe(Runtime::Stopped));
        assert!(!link.due(now));
        assert_eq!(link.state, State::NotRunning);
        assert!(link.observe(Runtime::Starting));
        assert_eq!(link.state, State::Connecting);
        assert!(link.observe(Runtime::Server(10)));
        assert!(link.due(now));
        link.failed(failure(108), now);
        assert_eq!(link.state, State::NoHmd);
        link.ready(State::Active);
        assert!(link.failure.is_none());
        assert!(!link.observe(Runtime::Server(10)));
        assert!(link.observe(Runtime::Server(20)));
        assert_eq!(link.state, State::Connecting);
        assert!(link.observe(Runtime::Stopped));
        assert_eq!(link.state, State::NotRunning);
    }

    #[test]
    fn running_server_with_background_error_retries_and_recovers() {
        let mut link = Link::default();
        let now = Instant::now();
        link.observe(Runtime::Server(10));
        for seconds in [1, 2, 4, 8, 8] {
            link.failed(failure(121), now);
            assert_eq!(link.state, State::ConnectionError);
            assert_eq!(link.failure, link.last_logged);
            assert_eq!(link.failure.as_ref().unwrap().code, Some(121));
            assert!(!link.due(now));
            assert!(link.due(now + Duration::from_secs(seconds)));
        }
        link.ready(State::Active);
        assert_eq!(link.attempts, 0);
        assert!(link.failure.is_none() && link.retry.is_none() && link.last_logged.is_none());
    }

    #[test]
    fn unknown_codes_and_unknown_process_state_are_not_stopped() {
        let mut link = Link::default();
        link.observe(Runtime::Stopped);
        link.observe(Runtime::Unknown);
        assert!(link.due(Instant::now()));
        link.failed(failure(123456), Instant::now());
        assert_eq!(link.state, State::ConnectionError);
        assert_eq!(link.failure.unwrap().code, Some(123456));
    }
}
