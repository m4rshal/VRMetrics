use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use vrmetrics_core::MetricSample;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Default)]
pub struct Snapshot {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub collector: Option<CollectorInfo>,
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

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CollectorInfo {
    pub version: String,
    pub capabilities: Vec<String>,
}

#[cfg(windows)]
mod pipe;
#[cfg(windows)]
pub use pipe::*;
