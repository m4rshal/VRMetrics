#![cfg(windows)]
mod gpu;
mod memory;
mod network;
mod pdh;
mod steamvr;
use vrmetrics_core::{Collector, MetricSample};

type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Factory = Box<dyn FnOnce() -> Box<dyn Collector> + Send>;

/// PDH ハンドルの生成・使用・破棄は同一ワーカー内に閉じ込める。
pub fn system_collectors() -> Vec<Factory> {
    collectors(None)
}

pub fn collectors(clear: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>) -> Vec<Factory> {
    let (tx, rx) = std::sync::mpsc::sync_channel(4);
    vec![
        Box::new(|| Box::new(pdh::Counters::cpu())),
        Box::new(|| Box::new(memory::Memory)),
        Box::new(|| Box::new(pdh::Counters::disk())),
        Box::new(|| Box::new(network::Network::default())),
        Box::new(|| Box::new(gpu::Gpu::default())),
        // SteamVR 未起動時も他の Collector は独立して動く。
        Box::new(move || {
            let mut vr = steamvr::SteamVr::default();
            vr.output = Some(tx);
            Box::new(vr)
        }),
        Box::new(move || Box::new(steamvr::sessions::Manager::new(rx, clear))),
    ]
}
fn row(measurement: &str) -> Result<MetricSample, Error> {
    Ok(MetricSample {
        measurement: measurement.into(),
        tags: Default::default(),
        fields: Default::default(),
        timestamp_ns: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)?
            .as_nanos()
            .try_into()?,
    })
}
