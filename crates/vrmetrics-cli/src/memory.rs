use vrmetrics_core::{Collector, Field, MetricSample};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
pub struct Memory;
impl Collector for Memory {
    fn name(&self) -> &str {
        "memory"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Box<dyn std::error::Error + Send + Sync>> {
        let mut m = PERFORMANCE_INFORMATION::default();
        // SAFETY: 出力領域と構造体サイズが一致し、呼び出し中は排他的に借用する。
        unsafe { GetPerformanceInfo(&mut m, size_of::<PERFORMANCE_INFORMATION>() as u32) }?;
        if m.PageSize == 0 {
            return Err("invalid page size".into());
        }
        let fields = [
            (
                "ram_used_bytes",
                m.PhysicalTotal.checked_sub(m.PhysicalAvailable),
            ),
            ("commit_used_bytes", Some(m.CommitTotal)),
        ]
        .into_iter()
        .filter_map(|(k, n)| {
            Some((
                k.into(),
                Field::Integer(n?.checked_mul(m.PageSize)?.try_into().ok()?),
            ))
        })
        .collect();
        Ok(vec![MetricSample {
            measurement: "system".into(),
            tags: Default::default(),
            fields,
            timestamp_ns: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)?
                .as_nanos()
                .try_into()?,
        }])
    }
}
