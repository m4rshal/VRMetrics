use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use vrmetrics_core::MetricSample;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Snapshot {
    pub sequence: u64,
    pub dropped: u64,
    pub sources: BTreeMap<String, Source>,
}
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Source {
    Ready(Vec<MetricSample>),
    Failed,
    Panicked,
    Stale,
}

#[cfg(windows)]
mod pipe;
#[cfg(windows)]
pub use pipe::*;
