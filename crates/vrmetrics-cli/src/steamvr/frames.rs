//! OpenVR Frame Timing の重複排除・欠損検出・1秒集約。
//! OpenVR に依存しないため、全分岐を単体テストで検証する。

/// 1 フレーム分の観測値（OpenVR `Compositor_FrameTiming` の必要項目）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    pub index: u32,
    /// `m_flSystemTimeInSeconds`。SteamVR の起動時刻基準。
    pub system_time_s: f64,
    /// `m_flClientFrameIntervalMs`: WaitGetPoses 間隔（アプリ側のフレーム時間）。
    pub cpu_ms: f32,
    /// `m_flTotalRenderGpuMs`: 描画 GPU 時間。
    pub gpu_ms: f32,
    /// `m_flCompositorRenderGpuMs`: コンポジターの GPU 時間。
    pub compositor_ms: f32,
    /// `m_nNumDroppedFrames`: コンポジターが同じ絵を再走査した回数。
    pub dropped: u32,
    pub presents: u32,
    pub flags: u32,
}

/// 1 秒あたりに保持する最大フレーム数。超過時はパーセンタイルを欠損にする。
pub const CAPACITY: usize = 1024;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub samples: usize,
    pub average: f64,
    pub min: f64,
    pub max: f64,
    pub p95: f64,
    pub p99: f64,
}

/// 分布の表現幅。0.05ms 刻みで 0〜100ms を保持し、超過分は別に数える。
pub const BUCKET_MS: f64 = 0.05;
pub const BUCKETS: usize = 2000;

/// 固定幅ヒストグラム。加算で統合できるため、1 秒窓の値からセッション全体の P95 / P99 を求められる。
/// 精度は `BUCKET_MS` の範囲内（±0.025ms）。100ms を超える値は範囲外として別に数え、
/// 順位がその範囲に入る分位点は上限値に丸めず欠損にする（実際より小さい値を出さないため）。
#[derive(Clone, Debug, PartialEq)]
pub struct Histogram {
    counts: Vec<u64>,
    overflow: u64,
}

impl Default for Histogram {
    fn default() -> Self {
        Self {
            counts: vec![0; BUCKETS],
            overflow: 0,
        }
    }
}

impl Histogram {
    pub fn from_values(values: &[f64]) -> Self {
        let mut h = Self::default();
        for &v in values {
            h.add(v);
        }
        h
    }
    pub fn add(&mut self, value: f64) {
        if !value.is_finite() || value < 0. {
            return;
        }
        match (value / BUCKET_MS) as usize {
            i if i < BUCKETS => self.counts[i] += 1,
            _ => self.overflow += 1,
        }
    }
    pub fn merge(&mut self, other: &Self) {
        for (a, b) in self.counts.iter_mut().zip(&other.counts) {
            *a += b;
        }
        self.overflow += other.overflow;
    }
    pub fn total(&self) -> u64 {
        self.counts.iter().sum::<u64>() + self.overflow
    }
    /// nearest-rank。値が無い場合、または順位が範囲外（100ms 超）に入る場合は `None`（欠損）。
    pub fn percentile(&self, p: f64) -> Option<f64> {
        let total = self.total();
        if total == 0 {
            return None;
        }
        let rank = ((p * total as f64).ceil() as u64).clamp(1, total);
        let mut seen = 0;
        for (i, &count) in self.counts.iter().enumerate() {
            seen += count;
            if seen >= rank {
                return Some((i as f64 + 0.5) * BUCKET_MS);
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Summary {
    pub rates: Option<(u32, f64)>,
    pub cpu_hist: Option<Histogram>,
    pub gpu_hist: Option<Histogram>,
    /// 前回集約からのフレーム番号の増分 / 観測時刻の増分。前回が無い、または時刻が進まない場合は欠損。
    pub app_fps: Option<f64>,
    pub compositor_fps: Option<f64>,
    pub frames: u32,
    /// 観測できなかったフレーム番号の数（履歴範囲外や取得間隔の欠落）。
    pub missing: u32,
    pub dropped: u32,
    pub reprojected: u32,
    pub motion_smoothing: u32,
    pub cpu: Option<Stats>,
    pub gpu: Option<Stats>,
    pub compositor: Option<Stats>,
}

#[derive(Default)]
struct Window {
    presents: u64,
    frames: u32,
    missing: u32,
    dropped: u32,
    reprojected: u32,
    motion_smoothing: u32,
    cpu: Vec<f64>,
    gpu: Vec<f64>,
    compositor: Vec<f64>,
}

#[derive(Default)]
pub struct Aggregator {
    last: Option<Frame>,
    window_start: Option<Frame>,
    window: Window,
    resets: u32,
}

impl Aggregator {
    /// SteamVR セッション内でフレーム番号が戻った回数。
    pub fn resets(&self) -> u32 {
        self.resets
    }

    /// 新しい順（`frames_ago` 昇順）の履歴を受け取り、未観測のフレームだけを取り込む。
    /// 最新のフレーム番号が直前の観測より小さい場合は、コンポジターのカウンターリセットとみなす。
    pub fn observe(&mut self, newest_first: &[Frame]) {
        let Some(newest) = newest_first.first() else {
            return;
        };
        if self.last.is_some_and(|last| newest.index < last.index) {
            self.restart();
            self.resets += 1;
        }
        let last_index = self.last.map(|f| f.index);
        let fresh: Vec<Frame> = newest_first
            .iter()
            .take_while(|f| last_index.is_none_or(|last| f.index > last))
            .copied()
            .collect();
        for frame in fresh.into_iter().rev() {
            self.accept(frame);
        }
    }

    fn accept(&mut self, frame: Frame) {
        if self.last.is_some_and(|last| frame.index <= last.index) {
            return;
        }
        if let Some(last) = self.last {
            self.window.missing = self
                .window
                .missing
                .saturating_add(frame.index.saturating_sub(last.index).saturating_sub(1));
        }
        let w = &mut self.window;
        w.frames = w.frames.saturating_add(1);
        w.dropped = w.dropped.saturating_add(frame.dropped);
        w.presents += u64::from(frame.presents);
        // Async (0x04) はモード。CPU/GPU 理由と複数提示が重なっても1回だけ数える。
        w.reprojected += u32::from(frame.flags & 0x03 != 0 || frame.presents > 1);
        w.motion_smoothing += u32::from(frame.flags & 0x08 != 0);
        if (w.frames as usize) <= CAPACITY {
            if frame.cpu_ms > 0. {
                push_finite(&mut w.cpu, frame.cpu_ms);
            }
            push_finite(&mut w.gpu, frame.gpu_ms);
            push_finite(&mut w.compositor, frame.compositor_ms);
        }
        self.last = Some(frame);
    }

    /// 観測基準を捨てる。SteamVR の切断や HMD 未接続の間に使い、欠損として数えないようにする。
    pub fn restart(&mut self) {
        self.last = None;
        self.window_start = None;
        self.window = Window::default();
    }

    /// 1 秒分の集約を返し、次の区間を開始する。
    pub fn flush(&mut self) -> Option<Summary> {
        let last = self.last?;
        let w = std::mem::take(&mut self.window);
        if w.frames == 0 {
            return None;
        }
        let rates = self.window_start.and_then(|start| {
            let seconds = last.system_time_s - start.system_time_s;
            (seconds.is_finite() && seconds > 0.)
                .then_some((last.index.checked_sub(start.index)?, seconds))
        });
        let app_fps = rates.map(|(count, seconds)| f64::from(count) / seconds);
        let compositor_fps = rates
            .filter(|_| w.missing == 0)
            .map(|(_, seconds)| w.presents as f64 / seconds);
        self.window_start = Some(last);
        let retained = w.frames as usize <= CAPACITY;
        let cpu_hist = retained.then(|| Histogram::from_values(&w.cpu));
        let gpu_hist = retained.then(|| Histogram::from_values(&w.gpu));
        Some(Summary {
            rates,
            cpu_hist,
            gpu_hist,
            app_fps,
            compositor_fps,
            frames: w.frames,
            missing: w.missing,
            dropped: w.dropped,
            reprojected: w.reprojected,
            motion_smoothing: w.motion_smoothing,
            cpu: stats(w.cpu, retained),
            gpu: stats(w.gpu, retained),
            compositor: stats(w.compositor, retained),
        })
    }
}

fn push_finite(values: &mut Vec<f64>, value: f32) {
    if value.is_finite() && value >= 0. {
        values.push(f64::from(value));
    }
}

fn stats(mut values: Vec<f64>, retained: bool) -> Option<Stats> {
    if !retained || values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    let n = values.len();
    let rank = |p: f64| values[((p * n as f64).ceil() as usize).clamp(1, n) - 1];
    Some(Stats {
        samples: n,
        average: values.iter().sum::<f64>() / n as f64,
        min: values[0],
        max: values[n - 1],
        p95: rank(0.95),
        p99: rank(0.99),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(index: u32, time_s: f64) -> Frame {
        Frame {
            index,
            system_time_s: time_s,
            cpu_ms: 11.,
            gpu_ms: 5.,
            compositor_ms: 1.,
            dropped: 0,
            presents: 1,
            flags: 0,
        }
    }

    /// 新しい順の履歴を作る。
    fn history(range: std::ops::RangeInclusive<u32>) -> Vec<Frame> {
        range.rev().map(|i| frame(i, f64::from(i) / 90.)).collect()
    }

    #[test]
    fn duplicate_indices_are_counted_once() {
        let mut a = Aggregator::default();
        a.observe(&history(1..=5));
        a.observe(&history(1..=5));
        let s = a.flush().unwrap();
        assert_eq!(s.frames, 5);
        assert_eq!(s.missing, 0);
    }

    #[test]
    fn gap_between_observations_is_missing() {
        let mut a = Aggregator::default();
        a.observe(&[frame(1, 0.1)]);
        a.observe(&[frame(4, 0.4)]);
        let s = a.flush().unwrap();
        assert_eq!(s.frames, 2);
        assert_eq!(s.missing, 2);
    }

    #[test]
    fn gap_inside_one_history_is_missing() {
        let mut a = Aggregator::default();
        a.observe(&[frame(10, 0.1), frame(7, 0.07)]);
        assert_eq!(a.flush().unwrap().missing, 2);
    }

    #[test]
    fn counter_reset_restarts_baseline() {
        let mut a = Aggregator::default();
        a.observe(&history(500..=505));
        a.flush();
        a.observe(&history(1..=3));
        assert_eq!(a.resets(), 1);
        let s = a.flush().unwrap();
        assert_eq!(s.frames, 3);
        assert_eq!(s.missing, 0);
        assert_eq!(s.app_fps, None);
    }

    #[test]
    fn app_fps_uses_index_delta_over_system_time() {
        let mut a = Aggregator::default();
        a.observe(&[frame(0, 0.0)]);
        a.flush();
        a.observe(&history(1..=90));
        let s = a.flush().unwrap();
        let fps = s.app_fps.unwrap();
        assert!((fps - 90.).abs() < 1e-9, "{fps}");
    }

    #[test]
    fn app_fps_counts_unobserved_frames() {
        let mut a = Aggregator::default();
        a.observe(&[frame(0, 0.0)]);
        a.flush();
        a.observe(&[frame(60, 60. / 90.)]);
        let fps = a.flush().unwrap().app_fps.unwrap();
        assert!((fps - 90.).abs() < 1e-9, "{fps}");
    }

    #[test]
    fn no_fps_without_elapsed_time() {
        let mut a = Aggregator::default();
        a.observe(&[frame(0, 1.)]);
        a.flush();
        assert!(a.flush().is_none());
    }

    #[test]
    fn percentiles_use_nearest_rank() {
        let mut a = Aggregator::default();
        let frames: Vec<Frame> = (1..=100)
            .rev()
            .map(|i| Frame {
                cpu_ms: i as f32,
                ..frame(i, f64::from(i))
            })
            .collect();
        a.observe(&frames);
        let cpu = a.flush().unwrap().cpu.unwrap();
        assert_eq!(cpu.min, 1.);
        assert_eq!(cpu.max, 100.);
        assert!((cpu.average - 50.5).abs() < 1e-9);
        assert_eq!(cpu.p95, 95.);
        assert_eq!(cpu.p99, 99.);
    }

    #[test]
    fn reprojection_and_drops_are_counted_separately() {
        let mut a = Aggregator::default();
        let frames = [
            Frame {
                dropped: 2,
                flags: 3,
                ..frame(2, 0.2)
            },
            Frame {
                flags: 8,
                ..frame(1, 0.1)
            },
            frame(0, 0.),
        ];
        a.observe(&frames);
        let s = a.flush().unwrap();
        assert_eq!((s.dropped, s.reprojected, s.motion_smoothing), (2, 1, 1));
    }

    #[test]
    fn presentation_rate_and_event_counts() {
        let mut a = Aggregator::default();
        a.observe(&[frame(0, 0.)]);
        a.flush();
        let batch = [
            Frame {
                presents: 2,
                flags: 3,
                dropped: 2,
                ..frame(3, 1.)
            },
            Frame {
                presents: 3,
                ..frame(2, 0.7)
            },
            Frame {
                flags: 4,
                ..frame(1, 0.3)
            },
        ];
        a.observe(&batch);
        a.observe(&batch);
        let s = a.flush().unwrap();
        assert_eq!((s.app_fps, s.compositor_fps), (Some(3.), Some(6.)));
        assert_eq!((s.reprojected, s.dropped), (2, 2));
        assert!(a.flush().is_none());
        a.observe(&[frame(5, 2.)]);
        assert_eq!(a.flush().unwrap().compositor_fps, None);
    }

    #[test]
    fn zero_interval_is_missing_but_zero_gpu_time_is_valid() {
        let mut a = Aggregator::default();
        a.observe(&[Frame {
            cpu_ms: 0.,
            gpu_ms: 0.,
            ..frame(1, 0.)
        }]);
        let s = a.flush().unwrap();
        assert!(s.cpu.is_none());
        assert_eq!(s.gpu.unwrap().average, 0.);
        a.observe(&[
            frame(3, 1.),
            Frame {
                cpu_ms: 0.,
                ..frame(2, 0.5)
            },
        ]);
        assert_eq!(a.flush().unwrap().cpu.unwrap().average, 11.);
    }

    #[test]
    fn histogram_percentiles_within_range_and_unavailable_beyond_it() {
        let mut h = Histogram::from_values(&[2.; 90]);
        h.add(150.);
        h.add(f64::NAN);
        assert_eq!(h.total(), 91);
        assert_eq!(h.overflow, 1);
        assert!((h.percentile(0.5).unwrap() - 2.).abs() < BUCKET_MS);
        // 順位 92 以上（P99 など）は範囲外。100ms に丸めず欠損にする。
        assert_eq!(h.percentile(0.99), None);
        assert_eq!(Histogram::default().percentile(0.5), None);
    }

    #[test]
    fn non_finite_values_are_unavailable_not_zero() {
        let mut a = Aggregator::default();
        a.observe(&[Frame {
            gpu_ms: f32::NAN,
            ..frame(1, 0.1)
        }]);
        let s = a.flush().unwrap();
        assert_eq!(s.gpu, None);
        assert!(s.cpu.is_some());
    }

    #[test]
    fn overflow_makes_stats_unavailable_but_keeps_counts() {
        let mut a = Aggregator::default();
        let frames: Vec<Frame> = (0..=CAPACITY as u32)
            .rev()
            .map(|i| frame(i, f64::from(i)))
            .collect();
        a.observe(&frames);
        let s = a.flush().unwrap();
        assert_eq!(s.frames as usize, CAPACITY + 1);
        assert_eq!(s.cpu, None);
    }

    #[test]
    fn empty_window_reports_nothing() {
        let mut a = Aggregator::default();
        assert_eq!(a.flush(), None);
        a.observe(&[]);
        assert_eq!(a.flush(), None);
    }
}
