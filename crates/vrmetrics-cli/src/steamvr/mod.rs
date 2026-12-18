//! SteamVR / OpenVR の本番 Collector。
//!
//! SteamVR 未起動・HMD 未接続でも Collector は止まらず、状態を `steamvr_status` で報告する。
//! 1 回の `collect` は約 1 秒間、20ms 間隔で Compositor のフレーム履歴を読み、1 秒集約を返す。
//! OpenVR の Context はこのワーカースレッドだけが保持する。

mod frames;

use std::{
    thread,
    time::{Duration, Instant},
};

use openvr::{
    ApplicationType, InitError, TrackedDeviceClass, TrackedDeviceIndex, property,
    system::event::Event,
};
use vrmetrics_core::{Collector, Field, MetricSample};

use frames::{Aggregator, Frame, Stats, Summary};

type Error = Box<dyn std::error::Error + Send + Sync>;

const WINDOW: Duration = Duration::from_secs(1);
/// HMD は OpenVR の規約上デバイス番号 0 に割り当てられる（`k_unTrackedDeviceIndex_Hmd`）。
const HMD: TrackedDeviceIndex = TrackedDeviceIndex(0);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(20);
/// 1 回の取得で遡る履歴数。20ms 間隔で 120Hz 相当を十分に覆う。
const HISTORY_PROBE: u32 = 16;
const PROPERTY_REFRESH_WINDOWS: u32 = 10;
/// `VRCompositor_ReprojectionReason_Cpu | _Gpu`。実際に再投影が行われたことを示す。
const REPROJECTION_REASON: u32 = 0x01 | 0x02;
/// `VRCompositor_ReprojectionMotion`。モーションスムージングが発動したフレーム。
const REPROJECTION_MOTION: u32 = 0x08;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    NotRunning,
    NoHmd,
    Active,
}

impl State {
    fn label(self) -> &'static str {
        match self {
            Self::NotRunning => "not_running",
            Self::NoHmd => "no_hmd",
            Self::Active => "active",
        }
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
    cx: openvr::Context,
    aggregator: Aggregator,
    hmd: Hmd,
}

/// セッションを終わらせる理由。
enum Ended {
    /// SteamVR から終了要求を受けた。
    Quit,
    /// OpenVR インターフェースを取得できなくなった（SteamVR が異常終了した可能性）。
    Lost,
}

enum Connect {
    Session(Box<Session>),
    /// 接続できない。診断用の詳細（OpenVR のエラーコード）を伴う場合がある。
    Absent(State, Option<String>),
}

#[derive(Default)]
pub struct SteamVr {
    session: Option<Session>,
    state: Option<State>,
}

fn connect() -> Result<Connect, Error> {
    // SAFETY: 単一のワーカースレッドだけが Context を保持し、描画 API は呼ばない。
    // Context は Drop 時に VR_Shutdown を呼ぶため、セッション終了時は必ず破棄する。
    match unsafe { openvr::init(ApplicationType::Background) } {
        Ok(cx) => Ok(Connect::Session(Box::new(Session {
            cx,
            aggregator: Aggregator::default(),
            hmd: Hmd::default(),
        }))),
        Err(InitError::Init_HmdNotFound) | Err(InitError::Init_HmdNotFoundPresenceFailed) => {
            Ok(Connect::Absent(State::NoHmd, None))
        }
        // 既知の「未起動」以外の初期化失敗も、SteamVR に接続できない状態として扱う。
        // 他の Collector を巻き込まないよう Failed にはせず、詳細は診断ログに残す。
        Err(err) => Ok(Connect::Absent(State::NotRunning, Some(format!("{err:?}")))),
    }
}

impl Session {
    /// 1 秒間フレームを観測し、状態と 1 秒集約を返す。
    fn window(&mut self) -> Result<(State, Option<Summary>), Ended> {
        let start = Instant::now();
        while start.elapsed() < WINDOW {
            thread::sleep(SAMPLE_INTERVAL);
            self.pump_events()?;
            if self.hmd_connected()?
                && let Some(frames) = self.frames()?
            {
                self.aggregator.observe(&frames);
            }
        }
        if !self.hmd_connected()? {
            // HMD が無い間のフレームは欠損ではないので、次に接続したとき基準から数え直す。
            self.aggregator.restart();
            return Ok((State::NoHmd, None));
        }
        self.refresh_hmd()?;
        Ok((State::Active, self.aggregator.flush()))
    }

    fn pump_events(&self) -> Result<(), Ended> {
        let system = self.cx.system().map_err(|_| Ended::Lost)?;
        while let Some(info) = system.poll_next_event() {
            if matches!(info.event, Event::Quit(_) | Event::DriverRequestedQuit) {
                system.acknowledge_quit_exiting();
                return Err(Ended::Quit);
            }
        }
        Ok(())
    }

    fn hmd_connected(&self) -> Result<bool, Ended> {
        let system = self.cx.system().map_err(|_| Ended::Lost)?;
        Ok(system.is_tracked_device_connected(HMD)
            && matches!(system.tracked_device_class(HMD), TrackedDeviceClass::HMD))
    }

    /// 新しい順・重複なしのフレーム履歴。取得できなければ `None`。
    fn frames(&self) -> Result<Option<Vec<Frame>>, Ended> {
        let compositor = self.cx.compositor().map_err(|_| Ended::Lost)?;
        let mut frames: Vec<Frame> = (0..HISTORY_PROBE)
            .filter_map(|ago| compositor.get_frame_timing(ago))
            .map(|t| Frame {
                index: t.m_nFrameIndex,
                system_time_s: t.m_flSystemTimeInSeconds,
                cpu_ms: t.m_flClientFrameIntervalMs,
                gpu_ms: t.m_flTotalRenderGpuMs,
                compositor_ms: t.m_flCompositorRenderGpuMs,
                dropped: t.m_nNumDroppedFrames,
                reprojected: t.m_nReprojectionFlags & REPROJECTION_REASON != 0,
                motion_smoothing: t.m_nReprojectionFlags & REPROJECTION_MOTION != 0,
            })
            .collect();
        // 履歴より古い要求は最古のフレームを返すため、連続した同一番号を取り除く。
        frames.dedup_by_key(|f| f.index);
        Ok((!frames.is_empty()).then_some(frames))
    }

    fn refresh_hmd(&mut self) -> Result<(), Ended> {
        let due = match self.hmd.windows_since_refresh {
            None => true,
            Some(n) => n + 1 >= PROPERTY_REFRESH_WINDOWS,
        };
        if !due {
            self.hmd.windows_since_refresh = self.hmd.windows_since_refresh.map(|n| n + 1);
            return Ok(());
        }
        self.hmd.windows_since_refresh = Some(0);
        let system = self.cx.system().map_err(|_| Ended::Lost)?;
        let device = HMD;
        self.hmd.model = system
            .string_tracked_device_property(device, property::ModelNumber_String)
            .ok()
            .and_then(|s| s.into_string().ok())
            .filter(|s| !s.is_empty());
        self.hmd.refresh_hz = system
            .float_tracked_device_property(device, property::DisplayFrequency_Float)
            .ok()
            .filter(|hz| hz.is_finite() && *hz > 0.);
        let (width, height) = system.recommended_render_target_size();
        self.hmd.render = (width > 0 && height > 0).then_some((width, height));
        Ok(())
    }

    fn rows(&self, state: State, summary: Option<&Summary>) -> Vec<MetricSample> {
        let mut rows = Vec::with_capacity(2);
        if let Ok(mut status) = crate::row("steamvr_status") {
            status
                .fields
                .insert("state".into(), Field::Text(state.label().into()));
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
    fn transition(&mut self, state: State) {
        if self.state != Some(state) {
            eprintln!("SteamVR {}", state.label());
            self.state = Some(state);
        }
    }
}

impl Collector for SteamVr {
    fn name(&self) -> &str {
        "steamvr"
    }

    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        if self.session.is_none() {
            match connect()? {
                Connect::Session(session) => self.session = Some(*session),
                Connect::Absent(state, detail) => {
                    if let Some(detail) = detail
                        && self.state != Some(state)
                    {
                        eprintln!("OpenVR unavailable: {detail}");
                    }
                    self.transition(state);
                    return Ok(status_only(state));
                }
            }
        }
        let Some(session) = self.session.as_mut() else {
            return Ok(status_only(State::NotRunning));
        };
        match session.window() {
            Ok((state, summary)) => {
                let rows = session.rows(state, summary.as_ref());
                self.transition(state);
                Ok(rows)
            }
            Err(ended) => {
                eprintln!(
                    "SteamVR session ended: {}",
                    match ended {
                        Ended::Quit => "quit requested",
                        Ended::Lost => "interface lost",
                    }
                );
                self.session = None;
                self.transition(State::NotRunning);
                Ok(status_only(State::NotRunning))
            }
        }
    }
}

fn status_only(state: State) -> Vec<MetricSample> {
    crate::row("steamvr_status")
        .map(|mut row| {
            row.fields
                .insert("state".into(), Field::Text(state.label().into()));
            row.fields
                .insert("hmd_connected".into(), Field::Boolean(false));
            vec![row]
        })
        .unwrap_or_default()
}
