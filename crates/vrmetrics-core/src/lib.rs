use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Field {
    Integer(i64),
    Float(f64),
    Boolean(bool),
    Text(String),
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MetricSample {
    pub measurement: String,
    pub tags: BTreeMap<String, String>,
    pub fields: BTreeMap<String, Field>,
    pub timestamp_ns: i64,
}

pub trait Collector {
    fn name(&self) -> &str;
    fn collect(&mut self) -> Result<Vec<MetricSample>, Box<dyn std::error::Error + Send + Sync>>;
}
