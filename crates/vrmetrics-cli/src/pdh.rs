use crate::{Error, row};
use std::collections::BTreeMap;
use vrmetrics_core::{Collector, Field, MetricSample};
use windows::{Win32::System::Performance::*, core::PCWSTR};

const CPU: &[(&str, &str)] = &[(
    "cpu_usage_pct",
    r"\Processor Information(*)\% Processor Time",
)];
const DISK: &[(&str, &str)] = &[
    ("read_bytes_sec", r"\PhysicalDisk(*)\Disk Read Bytes/sec"),
    ("write_bytes_sec", r"\PhysicalDisk(*)\Disk Write Bytes/sec"),
    ("read_iops", r"\PhysicalDisk(*)\Disk Reads/sec"),
    ("write_iops", r"\PhysicalDisk(*)\Disk Writes/sec"),
    ("read_latency_ms", r"\PhysicalDisk(*)\Avg. Disk sec/Read"),
    ("write_latency_ms", r"\PhysicalDisk(*)\Avg. Disk sec/Write"),
    ("active_pct", r"\PhysicalDisk(*)\% Idle Time"),
];
type Specs = &'static [(&'static str, &'static str)];
pub(crate) struct Query {
    handle: PDH_HQUERY,
    counters: BTreeMap<&'static str, PDH_HCOUNTER>,
}
impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: 所有するクエリとその子カウンターを同一ワーカーで一括解放。
        unsafe {
            PdhCloseQuery(self.handle);
        }
    }
}
impl Query {
    pub(crate) fn new() -> Result<Self, Error> {
        let mut handle = Default::default();
        // SAFETY: ローカルのリアルタイムソースと有効な出力領域。
        if unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) } != 0 {
            return Err("PDH open".into());
        }
        Ok(Self {
            handle,
            counters: BTreeMap::new(),
        })
    }
    pub(crate) fn sample(&mut self, specs: Specs) -> Result<(), Error> {
        for &(key, path) in specs {
            if self.counters.contains_key(key) {
                continue;
            }
            let wide: Vec<u16> = path.encode_utf16().chain([0]).collect();
            let mut h = Default::default();
            // SAFETY: 終端付きパスは登録完了まで有効、ハンドルはクエリに従属。
            if unsafe { PdhAddEnglishCounterW(self.handle, PCWSTR(wide.as_ptr()), 0, &mut h) } == 0
            {
                self.counters.insert(key, h);
            }
        }
        // SAFETY: 生存中のクエリをこのスレッドだけが操作する。
        if unsafe { PdhCollectQueryData(self.handle) } != 0 {
            return Err("PDH collect".into());
        }
        Ok(())
    }
    pub(crate) fn read(&self, key: &str) -> Vec<(String, f64)> {
        let Some(&h) = self.counters.get(key) else {
            return vec![];
        };
        let (mut bytes, mut count) = (0, 0);
        // SAFETY: 必要バイト数を取得し、構造体境界に整列した領域を確保する。
        // 列挙中に台数が変われば当該メトリクスだけ次回まで欠損にする。
        unsafe {
            if PdhGetFormattedCounterArrayW(h, PDH_FMT_DOUBLE, &mut bytes, &mut count, None)
                != PDH_MORE_DATA
                || bytes == 0
                || bytes > 4 * 1024 * 1024
            {
                return vec![];
            }
            let n = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
            let mut buffer = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); n];
            if PdhGetFormattedCounterArrayW(
                h,
                PDH_FMT_DOUBLE,
                &mut bytes,
                &mut count,
                Some(buffer.as_mut_ptr()),
            ) != 0
                || count as usize > n
            {
                return vec![];
            }
            buffer[..count as usize]
                .iter()
                .filter_map(|item| {
                    if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                        return None;
                    }
                    // SAFETY: VALID_DATA / NEW_DATA の DOUBLE とバッファ内の終端付き名称のみ読む。
                    let value = item.FmtValue.Anonymous.doubleValue;
                    let name = item.szName.to_string().ok()?;
                    Some((name, value))
                })
                .collect()
        }
    }
}
fn convert(key: &str, v: f64) -> Option<f64> {
    if !v.is_finite() || v < 0. {
        return None;
    }
    let v = match key {
        "active_pct" => 100. - v.min(100.),
        "cpu_usage_pct" => v.min(100.),
        "read_latency_ms" | "write_latency_ms" => v * 1000.,
        _ => v,
    };
    v.is_finite().then_some(v)
}
pub struct Counters {
    name: &'static str,
    specs: Specs,
    query: Option<Query>,
}
impl Counters {
    pub fn cpu() -> Self {
        Self {
            name: "cpu",
            specs: CPU,
            query: None,
        }
    }
    pub fn disk() -> Self {
        Self {
            name: "disk",
            specs: DISK,
            query: None,
        }
    }
}
impl Collector for Counters {
    fn name(&self) -> &str {
        self.name
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        let warm = self.query.is_some();
        if !warm {
            self.query = Some(Query::new()?);
        }
        let q = self.query.as_mut().unwrap();
        if let Err(e) = q.sample(self.specs) {
            self.query = None;
            return Err(e);
        }
        if !warm {
            return Ok(vec![]);
        }
        assemble(
            self.name == "cpu",
            q.counters.keys().map(|&k| (k, q.read(k))),
        )
    }
}
fn assemble(
    cpu: bool,
    counters: impl IntoIterator<Item = (&'static str, Vec<(String, f64)>)>,
) -> Result<Vec<MetricSample>, Error> {
    let mut rows = BTreeMap::new();
    for (key, values) in counters {
        for (instance, raw) in values {
            if cpu && instance.ends_with(",_Total") {
                continue;
            }
            if !cpu && instance == "_Total" {
                continue;
            }
            let Some(value) = convert(key, raw) else {
                continue;
            };
            let s = match rows.entry(instance.clone()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let mut s = row(if cpu { "system" } else { "disk" })?;
                    if instance != "_Total" {
                        s.tags
                            .insert(if cpu { "core" } else { "disk" }.into(), instance);
                    }
                    e.insert(s)
                }
            };
            s.fields.insert(key.into(), Field::Float(value));
        }
    }
    if cpu {
        return Ok(rows.into_values().collect());
    }
    for s in rows.values_mut() {
        for (ops, latency) in [
            ("read_iops", "read_latency_ms"),
            ("write_iops", "write_latency_ms"),
        ] {
            if !matches!(s.fields.get(ops), Some(Field::Float(n)) if *n > 0.) {
                s.fields.remove(latency);
            }
        }
    }
    Ok(rows.into_values().collect())
}
#[test]
fn disk_membership_and_failures_are_local() {
    let first = assemble(
        false,
        [
            (
                "read_iops",
                vec![
                    ("0 C:".into(), 0.),
                    ("1 D:".into(), 3.),
                    ("_Total".into(), 3.),
                ],
            ),
            (
                "read_latency_ms",
                vec![("0 C:".into(), 0.), ("1 D:".into(), 0.002)],
            ),
            (
                "write_iops",
                vec![("0 C:".into(), -1.), ("1 D:".into(), 8.)],
            ),
        ],
    )
    .unwrap();
    assert_eq!(first.len(), 2);
    assert!(!first[0].fields.contains_key("read_latency_ms"));
    assert!(!first[0].fields.contains_key("write_iops"));
    assert_eq!(first[1].fields["read_latency_ms"], Field::Float(2.));
    let next = assemble(false, [("read_iops", vec![("2 E:".into(), 4.)])]).unwrap();
    assert_eq!(next.len(), 1);
    assert_eq!(next[0].tags["disk"], "2 E:");
}
#[test]
fn total_and_grouped_cores() {
    let rows = assemble(
        true,
        [(
            "cpu_usage_pct",
            vec![
                ("_Total".into(), 12.),
                ("0,_Total".into(), 13.),
                ("0,0".into(), 13.),
                ("1,0".into(), 11.),
            ],
        )],
    )
    .unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows.iter().filter(|s| s.tags.is_empty()).count(), 1);
    assert_eq!(rows[0].tags["core"], "0,0");
}
#[test]
fn units_and_invalid_values() {
    assert_eq!(convert("active_pct", 88.), Some(12.));
    assert_eq!(convert("write_latency_ms", 0.001), Some(1.));
    assert_eq!(convert("read_iops", -1.), None);
    assert_eq!(convert("cpu_usage_pct", f64::NAN), None);
}
