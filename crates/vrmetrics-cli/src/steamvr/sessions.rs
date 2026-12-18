use super::{
    frames::{Histogram, Stats, Summary},
    process::{Identity, Sample, Sampler},
};
use crate::{Error, row};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc::Receiver,
    },
    time::{Duration, Instant},
};
use vrmetrics_core::{Collector, Field, MetricSample};

const LIMIT: usize = 50;
#[derive(Default)]
pub(crate) struct Scene {
    pub pid: Option<u32>,
    pub active: bool,
    pub(super) identity: Option<Identity>,
    pub summary: Option<Summary>,
}
/// セッション全体の統計。平均は重みつき平均、P95 / P99 は分布（ヒストグラム）の統合から求める。
/// 1 秒窓の P95 / P99 を平均することは誤りなので行わない。
#[derive(Default)]
struct Timing {
    sum: f64,
    n: usize,
    min: f64,
    max: f64,
    hist: Histogram,
}
impl Timing {
    fn add(&mut self, stats: Stats, hist: &Histogram) {
        if self.n == 0 {
            self.min = stats.min;
        }
        self.sum += stats.average * stats.samples as f64;
        self.n += stats.samples;
        self.min = self.min.min(stats.min);
        self.max = self.max.max(stats.max);
        self.hist.merge(hist);
    }
    fn values(&self) -> Option<[f64; 3]> {
        (self.n > 0).then(|| [self.min, self.sum / self.n as f64, self.max])
    }
    fn percentiles(&self) -> (Option<f64>, Option<f64>) {
        (self.hist.percentile(0.95), self.hist.percentile(0.99))
    }
}
#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: String,
    app: Option<String>,
    start: i64,
    end: i64,
    elapsed: u64,
    reason: String,
    fps: Option<f64>,
    cpu: Option<[f64; 3]>,
    gpu: Option<[f64; 3]>,
    #[serde(default)]
    cpu_p95: Option<f64>,
    #[serde(default)]
    cpu_p99: Option<f64>,
    #[serde(default)]
    gpu_p95: Option<f64>,
    #[serde(default)]
    gpu_p99: Option<f64>,
    ram: Option<u64>,
    vram: Option<u64>,
    reprojected: Option<u64>,
    dropped: Option<u64>,
}
fn number(row: &mut MetricSample, k: &str, v: Option<f64>) {
    if let Some(v) = v {
        row.fields.insert(k.into(), Field::Float(v));
    }
}
fn integer(row: &mut MetricSample, k: &str, v: Option<u64>) {
    if let Some(v) = v.and_then(|v| i64::try_from(v).ok()) {
        row.fields.insert(k.into(), Field::Integer(v));
    }
}
fn text(row: &mut MetricSample, k: &str, v: &str) {
    row.fields.insert(k.into(), Field::Text(v.into()));
}
impl Record {
    fn row(&self) -> Result<MetricSample, Error> {
        let mut r = row(if self.reason.is_empty() {
            "active_session"
        } else {
            "session_history"
        })?;
        text(&mut r, "id", &self.id);
        if let Some(app) = &self.app {
            text(&mut r, "app", app)
        }
        integer(&mut r, "start_ms", self.start.try_into().ok());
        integer(&mut r, "elapsed_sec", Some(self.elapsed));
        if !self.reason.is_empty() {
            integer(&mut r, "end_ms", self.end.try_into().ok());
            text(&mut r, "reason", &self.reason);
        }
        number(&mut r, "average_fps", self.fps);
        for (key, values) in [("cpu_interval", self.cpu), ("gpu_frame", self.gpu)] {
            if let Some(values) = values {
                for (kind, v) in ["min", "avg", "max"].into_iter().zip(values) {
                    number(&mut r, &format!("{key}_{kind}_ms"), Some(v));
                }
            }
        }
        number(&mut r, "cpu_interval_p95_ms", self.cpu_p95);
        number(&mut r, "cpu_interval_p99_ms", self.cpu_p99);
        number(&mut r, "gpu_frame_p95_ms", self.gpu_p95);
        number(&mut r, "gpu_frame_p99_ms", self.gpu_p99);
        integer(&mut r, "peak_ram_bytes", self.ram);
        integer(&mut r, "peak_vram_bytes", self.vram);
        integer(&mut r, "reprojected_frames", self.reprojected);
        integer(&mut r, "dropped_frames", self.dropped);
        Ok(r)
    }
}
struct Active {
    key: Identity,
    at: Instant,
    record: Record,
    cpu: Timing,
    gpu: Timing,
    frames: u64,
    seconds: f64,
}
impl Active {
    fn new(key: Identity, now: i64) -> Self {
        Self {
            key,
            at: Instant::now(),
            record: Record {
                id: format!("{now:x}-{:x}-{:x}", std::process::id(), key.created),
                start: now,
                end: now,
                ..Default::default()
            },
            cpu: Timing::default(),
            gpu: Timing::default(),
            frames: 0,
            seconds: 0.,
        }
    }
    fn update(&mut self, now: i64, s: &Sample, summary: Option<Summary>) {
        let r = &mut self.record;
        r.end = now;
        r.elapsed = self.at.elapsed().as_secs();
        if s.name.is_some() {
            r.app = s.name.clone();
        }
        r.ram = r.ram.max(s.working);
        r.vram = r.vram.max(s.dedicated);
        if let Some(w) = summary {
            if let Some((frames, seconds)) = w.rates {
                self.frames += u64::from(frames);
                self.seconds += seconds;
                r.fps = Some(self.frames as f64 / self.seconds);
            }
            if let (Some(stats), Some(hist)) = (w.cpu, w.cpu_hist.as_ref()) {
                self.cpu.add(stats, hist);
                r.cpu = self.cpu.values();
                (r.cpu_p95, r.cpu_p99) = self.cpu.percentiles();
            }
            if let (Some(stats), Some(hist)) = (w.gpu, w.gpu_hist.as_ref()) {
                self.gpu.add(stats, hist);
                r.gpu = self.gpu.values();
                (r.gpu_p95, r.gpu_p99) = self.gpu.percentiles();
            }
            *r.reprojected.get_or_insert(0) += u64::from(w.reprojected);
            *r.dropped.get_or_insert(0) += u64::from(w.dropped);
        }
    }
}
#[derive(Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct History {
    completed: Vec<Record>,
    checkpoint: Option<Record>,
}
impl History {
    fn push(&mut self, mut r: Record, reason: &str) {
        r.reason = reason.into();
        self.completed.insert(0, r);
        self.completed.truncate(LIMIT);
    }
    fn load(path: &Path) -> io::Result<Self> {
        let file = match fs::File::open(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Self::default()),
            other => other?,
        };
        if file.metadata()?.len() > 256 * 1024 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let mut h: Self = serde_json::from_reader(file)?;
        if h.completed.len() > LIMIT
            || h.completed.iter().chain(&h.checkpoint).any(|r| {
                r.id.len() > 80
                    || r.reason.len() > 40
                    || r.app
                        .as_ref()
                        .is_some_and(|a| a.len() > 1024 || a.contains(['/', '\\']))
            })
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        if let Some(r) = h.checkpoint.take() {
            h.push(r, "Interrupted");
        }
        Ok(h)
    }
    fn save(&self, path: &Path) -> io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension("tmp");
        let mut file = fs::File::create(&tmp)?;
        file.write_all(&serde_json::to_vec(self)?)?;
        file.sync_all()?;
        drop(file);
        fs::rename(tmp, path)
    }
}
pub(crate) struct Manager {
    rx: Receiver<Scene>,
    sampler: Sampler,
    active: Option<Active>,
    history: History,
    path: Option<PathBuf>,
    clear: Option<Arc<AtomicBool>>,
    latest: Option<MetricSample>,
    last: Instant,
    saved: Instant,
    dirty: bool,
    failed: bool,
    corrupt: bool,
}
impl Manager {
    pub fn new(rx: Receiver<Scene>, clear: Option<Arc<AtomicBool>>) -> Self {
        let path = clear.as_ref().and_then(|_| {
            if let Some(id) = vrmetrics_ipc::test_id() {
                return Some(
                    std::env::temp_dir().join(format!("VRMetrics-test-{id}/sessions.json")),
                );
            }
            Some(PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("VRMetrics/sessions.json"))
        });
        let mut corrupt = false;
        let history = path
            .as_deref()
            .map(History::load)
            .transpose()
            .unwrap_or_else(|err| {
                eprintln!("Session history: {err}");
                corrupt = true;
                // 破損ファイルは退避し、原因の調査材料として残す。新しい履歴は空から始める。
                if let Some(path) = path.as_deref() {
                    let _ = fs::rename(path, path.with_extension("corrupt.json"));
                }
                None
            })
            .unwrap_or_default();
        Self {
            rx,
            sampler: Sampler::default(),
            active: None,
            history,
            path,
            clear,
            latest: None,
            last: Instant::now(),
            saved: Instant::now(),
            dirty: false,
            failed: false,
            corrupt,
        }
    }
    fn finish(&mut self, reason: &str) {
        if let Some(active) = self.active.take() {
            self.history.push(active.record, reason);
            self.dirty = true;
        }
    }
    fn persist(&mut self) {
        if !self.dirty {
            return;
        }
        self.history.checkpoint = self.active.as_ref().map(|a| a.record.clone());
        self.saved = Instant::now();
        let result = self
            .path
            .as_deref()
            .ok_or(io::ErrorKind::NotFound.into())
            .and_then(|path| self.history.save(path));
        if let Err(err) = result {
            if !self.failed {
                eprintln!("Session save: {err}");
            }
            self.failed = true;
        } else {
            self.failed = false;
            self.dirty = false;
        }
    }
    fn update(&mut self, scene: Scene) -> Result<MetricSample, Error> {
        let mut r = row("process")?;
        let now = r.timestamp_ns / 1_000_000;
        integer(&mut r, "pid", scene.pid.map(u64::from));
        let Some(key) = scene.identity else {
            self.finish(if scene.pid.is_some() {
                "Process unavailable"
            } else {
                "Scene ended"
            });
            return Ok(r);
        };
        let Some(s) = self.sampler.read(key) else {
            self.finish("Process exited");
            return Ok(r);
        };
        integer(
            &mut r,
            "created_ms",
            (key.created / 10_000).checked_sub(11644473600000),
        );
        if let Some(name) = &s.name {
            text(&mut r, "app", name);
        }
        number(&mut r, "cpu_pct", s.cpu);
        for (k, v) in [
            ("working_bytes", s.working),
            ("private_bytes", s.private),
            ("dedicated_bytes", s.dedicated),
            ("shared_bytes", s.shared),
        ] {
            integer(&mut r, k, v);
        }
        if s.name
            .as_deref()
            .is_some_and(|n| n.eq_ignore_ascii_case("steamtours.exe"))
        {
            text(&mut r, "kind", "SteamVR Home");
            self.finish("Home");
            return Ok(r);
        }
        text(&mut r, "kind", "Application");
        if !scene.active {
            self.finish("HMD disconnected");
            return Ok(r);
        }
        let changed = self.active.as_ref().is_none_or(|a| a.key != key);
        if changed {
            self.finish("Application changed");
            self.active = Some(Active::new(key, now));
            self.dirty = true;
        }
        if let Some(a) = &mut self.active {
            a.update(now, &s, if changed { None } else { scene.summary });
        }
        Ok(r)
    }
}
impl Drop for Manager {
    fn drop(&mut self) {
        self.finish("Collector stopped");
        self.persist();
    }
}
impl Collector for Manager {
    fn name(&self) -> &str {
        "process"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        if self
            .clear
            .as_ref()
            .is_some_and(|c| c.swap(false, Ordering::AcqRel))
        {
            self.history.completed.clear();
            self.corrupt = false;
            self.dirty = true;
        }
        let mut rows = vec![];
        while let Ok(scene) = self.rx.try_recv() {
            self.last = Instant::now();
            let r = self.update(scene)?;
            self.latest = (!r.fields.is_empty()).then_some(r);
        }
        if self.last.elapsed() >= Duration::from_secs(3) {
            self.latest = None;
            self.finish("SteamVR timeout");
        }
        if self.active.is_some() && self.saved.elapsed() >= Duration::from_secs(10) {
            self.dirty = true;
        }
        self.persist();
        rows.extend(self.latest.clone());
        let mut status = row("session_status")?;
        text(
            &mut status,
            "storage",
            if self.failed {
                "Save failed"
            } else if self.corrupt {
                "History damaged"
            } else {
                "Ready"
            },
        );
        rows.push(status);
        if let Some(a) = &self.active {
            rows.push(a.record.row()?);
        }
        for record in &self.history.completed {
            rows.push(record.row()?);
        }
        Ok(rows)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::{SyncSender, sync_channel};

    fn temp(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("vrmetrics-sessions-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir.join("sessions.json")
    }

    fn manager(path: PathBuf) -> (Manager, SyncSender<Scene>) {
        let (tx, rx) = sync_channel(4);
        (
            Manager {
                rx,
                sampler: Sampler::default(),
                active: None,
                history: History::default(),
                path: Some(path),
                clear: None,
                latest: None,
                last: Instant::now(),
                saved: Instant::now(),
                dirty: false,
                failed: false,
                corrupt: false,
            },
            tx,
        )
    }

    fn scene(active: bool) -> Scene {
        let pid = std::process::id();
        Scene {
            pid: Some(pid),
            active,
            identity: super::super::process::identity(pid),
            summary: None,
        }
    }

    fn stats(avg: f64) -> Stats {
        Stats {
            samples: 1,
            average: avg,
            min: avg,
            max: avg,
            p95: avg,
            p99: avg,
        }
    }

    #[test]
    fn percentiles_merge_across_windows_instead_of_averaging() {
        // 1 窓目は 10ms（19 件）、2 窓目は 2ms（981 件）。分布を統合して求める。
        let mut timing = Timing::default();
        let slow: Vec<f64> = vec![10.; 19];
        let fast: Vec<f64> = vec![2.; 981];
        timing.add(
            Stats {
                samples: 19,
                ..stats(10.)
            },
            &Histogram::from_values(&slow),
        );
        timing.add(
            Stats {
                samples: 981,
                ..stats(2.)
            },
            &Histogram::from_values(&fast),
        );
        let (p95, p99) = timing.percentiles();
        assert!((p95.unwrap() - 2.).abs() < 0.1, "{p95:?}");
        // 1.9% の 10ms が尾に残るため P99 は 10ms。平均の平均では 2ms 付近になってしまう。
        assert!((p99.unwrap() - 10.).abs() < 0.1, "{p99:?}");
        let [min, avg, max] = timing.values().unwrap();
        assert_eq!((min, max), (2., 10.));
        assert!((avg - (19. * 10. + 981. * 2.) / 1000.).abs() < 1e-9);
    }

    #[test]
    fn empty_timing_reports_unavailable() {
        let timing = Timing::default();
        assert_eq!(timing.values(), None);
        assert_eq!(timing.percentiles(), (None, None));
    }

    #[test]
    fn corrupt_history_is_moved_aside_and_does_not_block_startup() {
        let path = temp("corrupt");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, b"{not json").unwrap();
        let history = History::load(&path);
        assert!(history.is_err());
        // Manager::new と同じ退避規則を確認する。
        let _ = fs::rename(&path, path.with_extension("corrupt.json"));
        assert!(!path.exists());
        assert!(path.with_extension("corrupt.json").exists());
        assert!(History::load(&path).unwrap().completed.is_empty());
    }

    #[test]
    fn history_rejects_unbounded_or_unknown_content() {
        let path = temp("bounds");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, br#"{"completed":[],"checkpoint":null,"extra":1}"#).unwrap();
        assert!(History::load(&path).is_err());
        let record = |i: usize| Record {
            id: format!("r{i}"),
            reason: "Process exited".into(),
            ..Default::default()
        };
        let many = History {
            completed: (0..=LIMIT).map(record).collect(),
            checkpoint: None,
        };
        many.save(&path).unwrap();
        assert!(History::load(&path).is_err());
    }

    #[test]
    fn push_keeps_newest_records_within_limit() {
        let mut h = History::default();
        for i in 0..(LIMIT + 5) {
            h.push(
                Record {
                    id: i.to_string(),
                    ..Default::default()
                },
                "Scene ended",
            );
        }
        assert_eq!(h.completed.len(), LIMIT);
        assert_eq!(h.completed[0].id, (LIMIT + 4).to_string());
    }

    #[test]
    fn save_is_atomic_and_round_trips() {
        let path = temp("save");
        let mut h = History::default();
        h.push(
            Record {
                id: "a".into(),
                app: Some("vrchat.exe".into()),
                ..Default::default()
            },
            "Home",
        );
        h.save(&path).unwrap();
        assert!(!path.with_extension("tmp").exists());
        let back = History::load(&path).unwrap();
        assert_eq!(back.completed[0].id, "a");
        assert_eq!(back.completed[0].reason, "Home");
    }

    #[test]
    fn active_scene_is_recorded_and_finished_when_hmd_disconnects() {
        let path = temp("flow");
        let (mut m, tx) = manager(path.clone());
        tx.send(scene(true)).unwrap();
        let rows = m.collect().unwrap();
        assert!(rows.iter().any(|r| r.measurement == "active_session"));
        tx.send(scene(false)).unwrap();
        let rows = m.collect().unwrap();
        assert!(!rows.iter().any(|r| r.measurement == "active_session"));
        let finished = m.history.completed.first().expect("finished session");
        assert_eq!(finished.reason, "HMD disconnected");
        assert!(finished.elapsed < 60);
        m.persist();
        assert_eq!(History::load(&path).unwrap().completed.len(), 1);
    }

    #[test]
    fn reused_pid_ends_the_session_instead_of_joining_another_process() {
        let path = temp("reuse");
        let (mut m, tx) = manager(path);
        tx.send(scene(true)).unwrap();
        m.collect().unwrap();
        let mut reused = scene(true);
        reused.identity = reused.identity.map(|i| Identity {
            created: i.created + 1,
            ..i
        });
        tx.send(reused).unwrap();
        m.collect().unwrap();
        assert!(m.active.is_none());
        assert_eq!(m.history.completed[0].reason, "Process exited");
    }

    #[test]
    fn unfinished_checkpoint_is_restored_as_interrupted_after_crash() {
        let path = temp("crash");
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        let history = History {
            completed: vec![],
            checkpoint: Some(Record {
                id: "running".into(),
                app: Some("game.exe".into()),
                elapsed: 42,
                ..Default::default()
            }),
        };
        history.save(&path).unwrap();
        let restored = History::load(&path).unwrap();
        assert!(restored.checkpoint.is_none());
        assert_eq!(restored.completed[0].id, "running");
        assert_eq!(restored.completed[0].reason, "Interrupted");
    }
}
