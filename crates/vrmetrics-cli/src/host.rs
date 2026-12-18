use std::{
    collections::BTreeMap,
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
        mpsc::{self, Receiver, TrySendError},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};
use vrmetrics_core::{Collector, Field};
use vrmetrics_ipc::{Snapshot, Source};

const PERIOD: Duration = Duration::from_secs(1);
const TTL: Duration = Duration::from_secs(3);
#[cfg(windows)]
use vrmetrics_cli::Factory as Worker;
#[cfg(not(windows))]
type Worker = Box<dyn FnOnce() -> Box<dyn Collector> + Send>;
struct Update {
    name: String,
    sampled: Instant,
    source: Source,
}

#[derive(Default)]
struct Store {
    current: Snapshot,
    updated: BTreeMap<String, Instant>,
}
impl Store {
    fn apply(&mut self, event: Update) {
        self.updated.insert(event.name.clone(), event.sampled);
        self.current.sources.insert(event.name, event.source);
        self.current.sequence += 1;
    }
    fn expire(&mut self, now: Instant) {
        for (name, at) in &self.updated {
            if now.duration_since(*at) >= TTL
                && let Some(s @ Source::Ready(_)) = self.current.sources.get_mut(name)
            {
                *s = Source::Stale;
                self.current.sequence += 1;
            }
        }
    }
}

pub struct Host {
    stop: Arc<AtomicBool>,
    dropped: Arc<AtomicU64>,
    workers: Vec<JoinHandle<()>>,
    rx: Receiver<Update>,
    store: Store,
}
fn sample(c: &mut dyn Collector) -> Source {
    match catch_unwind(AssertUnwindSafe(|| c.collect())) {
        Ok(Ok(mut rows)) => {
            for row in &mut rows {
                row.fields
                    .retain(|_, v| !matches!(v,Field::Float(n) if !n.is_finite()));
            }
            rows.retain(|row| !row.fields.is_empty());
            Source::Ready(rows)
        }
        Ok(Err(_)) => Source::Failed,
        Err(_) => Source::Panicked,
    }
}
pub fn collector_info() -> vrmetrics_ipc::CollectorInfo {
    vrmetrics_ipc::CollectorInfo {
        version: env!("CARGO_PKG_VERSION").into(),
        capabilities: [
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
        ]
        .map(String::from)
        .into(),
    }
}

impl Host {
    pub fn start(collectors: Vec<Worker>, capacity: usize) -> Self {
        assert!(capacity > 0);
        let (tx, rx) = mpsc::sync_channel(capacity);
        let mut host = Self {
            stop: Arc::default(),
            dropped: Arc::default(),
            workers: vec![],
            rx,
            store: Store::default(),
        };
        host.store.current.collector = Some(collector_info());
        for create in collectors {
            let stop = host.stop.clone();
            let dropped = host.dropped.clone();
            let tx = tx.clone();
            host.workers.push(thread::spawn(move || {
                let mut c = create();
                let name = c.name().to_owned();
                while !stop.load(Ordering::Acquire) {
                    let start = Instant::now();
                    let source = sample(&mut *c);
                    let fatal = matches!(source, Source::Panicked);
                    let event = Update {
                        name: name.clone(),
                        sampled: Instant::now(),
                        source,
                    };
                    match tx.try_send(event) {
                        Ok(()) => {}
                        Err(TrySendError::Full(_)) => {
                            dropped.fetch_add(1, Ordering::Relaxed);
                        }
                        Err(TrySendError::Disconnected(_)) => break,
                    }
                    if fatal {
                        break;
                    }
                    thread::park_timeout(PERIOD.saturating_sub(start.elapsed()));
                }
            }));
        }
        host
    }
    pub fn snapshot(&mut self) -> &Snapshot {
        for event in self.rx.try_iter().take(64) {
            self.store.apply(event);
        }
        self.store.expire(Instant::now());
        self.store.current.dropped = self.dropped.load(Ordering::Relaxed);
        &self.store.current
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        for w in &self.workers {
            w.thread().unpark();
        }
        let deadline = Instant::now() + Duration::from_secs(2);
        while self.workers.iter().any(|w| !w.is_finished()) && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        for w in self.workers.drain(..) {
            if w.is_finished() {
                let _ = w.join();
            } else {
                eprintln!("collector shutdown timeout");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fake(&'static str);
    impl Collector for Fake {
        fn name(&self) -> &str {
            self.0
        }
        fn collect(
            &mut self,
        ) -> Result<Vec<vrmetrics_core::MetricSample>, Box<dyn std::error::Error + Send + Sync>>
        {
            match self.0 {
                "panic" => panic!("test"),
                "error" => Err("test".into()),
                _ => Ok(vec![]),
            }
        }
    }
    fn workers() -> Vec<Worker> {
        ["panic", "error", "ok"]
            .into_iter()
            .map(|s| Box::new(move || Box::new(Fake(s)) as Box<dyn Collector>) as Worker)
            .collect()
    }
    #[test]
    fn independent_workers() {
        let mut h = Host::start(workers(), 8);
        let end = Instant::now() + Duration::from_secs(4);
        while h.snapshot().sources.len() < 3 && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        let s = &h.snapshot().sources;
        assert_eq!(s["panic"], Source::Panicked);
        assert_eq!(s["error"], Source::Failed);
        assert_eq!(s["ok"], Source::Ready(vec![]));
    }
    #[test]
    fn full_queue_drops_without_blocking() {
        let mut h = Host::start(workers(), 1);
        let end = Instant::now() + Duration::from_secs(4);
        while h.dropped.load(Ordering::Relaxed) < 2 && Instant::now() < end {
            thread::sleep(Duration::from_millis(10));
        }
        assert!(h.snapshot().dropped >= 2);
    }
    #[test]
    fn stale_values_expire() {
        let mut store = Store::default();
        let now = Instant::now();
        store.apply(Update {
            name: "x".into(),
            sampled: now,
            source: Source::Ready(vec![]),
        });
        store.expire(now + TTL);
        assert_eq!(store.current.sources["x"], Source::Stale);
    }
}
