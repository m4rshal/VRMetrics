use crate::drives::Drives;
use vrmetrics_core::{Field, MetricSample};
use vrmetrics_ipc::{Snapshot, Source};

const NA: &str = "Unavailable";
#[derive(Default, PartialEq)]
pub struct DisplayState(pub Option<Snapshot>);
pub struct Section {
    pub title: String,
    pub rows: Vec<(String, String)>,
}
impl Section {
    fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            rows: vec![],
        }
    }
    fn add(&mut self, label: impl Into<String>, value: impl Into<String>) {
        self.rows.push((label.into(), value.into()));
    }
}
fn get(s: &MetricSample, k: &str) -> Option<f64> {
    let n = match s.fields.get(k)? {
        Field::Integer(n) => *n as f64,
        Field::Float(n) => *n,
        _ => return None,
    };
    (n.is_finite() && n >= 0.).then_some(n)
}
pub fn format_value(key: &str, n: Option<f64>) -> String {
    let Some(n) = n else { return NA.into() };
    if key.ends_with("_pct") {
        return format!("{n:.1}%");
    }
    if key.ends_with("_bytes") {
        return format!("{:.2} GiB", n / 1073741824.);
    }
    if key.ends_with("_ms") {
        return format!("{n:.3} ms");
    }
    if key.ends_with("_iops") {
        return format!("{n:.1} IOPS");
    }
    if key.ends_with("_packets_sec") {
        return format!("{n:.1} pkt/s");
    }
    let mut value = n;
    let mut unit = "B/s";
    for next in ["KiB/s", "MiB/s", "GiB/s"] {
        if value < 1024. {
            break;
        }
        value /= 1024.;
        unit = next;
    }
    format!("{value:.1} {unit}")
}
fn show(row: Option<&MetricSample>, key: &str) -> String {
    format_value(key, row.and_then(|s| get(s, key)))
}
fn core_order(s: &MetricSample) -> (u32, u32) {
    let id = &s.tags["core"];
    id.split_once(',')
        .and_then(|(g, i)| Some((g.parse().ok()?, i.parse().ok()?)))
        .unwrap_or((u32::MAX, u32::MAX))
}
impl DisplayState {
    pub fn status(&self) -> String {
        match &self.0 {
            // 起動直後はメモリだけ届くことがある。複数周期続いた場合のみ案内する。
            Some(s)
                if s.sequence >= 4 && s.sources.len() == 1 && s.sources.contains_key("memory") =>
            {
                "Connected  /  Memory only  /  Check Collector version".into()
            }
            Some(s) => format!(
                "Connected  /  Snapshot {}  /  Dropped {}",
                s.sequence, s.dropped
            ),
            None => "Collector offline  /  Retrying…".into(),
        }
    }
    fn rows(&self, name: &str) -> &[MetricSample] {
        match self.0.as_ref().and_then(|s| s.sources.get(name)) {
            Some(Source::Ready(rows)) => rows,
            _ => &[],
        }
    }
    fn busiest(&self) -> Option<&MetricSample> {
        self.rows("network")
            .iter()
            .filter_map(|s| Some((s, get(s, "rx_bytes_sec")? + get(s, "tx_bytes_sec")?)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(s, _)| s)
    }
    pub fn trends(&self, drives: &Drives, secondary: Option<char>) -> [Option<f64>; 6] {
        let cpu = self
            .rows("cpu")
            .iter()
            .find(|s| !s.tags.contains_key("core"));
        let disk = |c| {
            drives
                .row(c, self.rows("disk"))
                .and_then(|s| get(s, "active_pct"))
        };
        let nic = self.busiest();
        [
            cpu.and_then(|s| get(s, "cpu_usage_pct")),
            self.rows("memory")
                .first()
                .and_then(|s| get(s, "ram_usage_pct")),
            disk('C'),
            secondary.filter(|c| !drives.shared(*c)).and_then(disk),
            nic.and_then(|s| get(s, "rx_bytes_sec")),
            nic.and_then(|s| get(s, "tx_bytes_sec")),
        ]
    }
    pub fn sections(&self, detail: bool, drives: &Drives, secondary: Option<char>) -> Vec<Section> {
        let cpu = self.rows("cpu");
        let memory = self.rows("memory").first();
        let disks = self.rows("disk");
        let network = self.rows("network");
        let mut summary = Section::new("System");
        summary.add(
            "CPU usage",
            show(
                cpu.iter().find(|s| !s.tags.contains_key("core")),
                "cpu_usage_pct",
            ),
        );
        summary.add("RAM used", show(memory, "ram_used_bytes"));
        summary.add("RAM usage", show(memory, "ram_usage_pct"));
        summary.add("Commit", show(memory, "commit_used_bytes"));
        if !detail {
            let busiest = self.busiest();
            let mut nic = Section::new("Busiest interface");
            nic.add(
                "Interface",
                busiest
                    .and_then(|s| s.tags.get("alias"))
                    .map_or(NA, String::as_str),
            );
            nic.add("Receive", show(busiest, "rx_bytes_sec"));
            nic.add("Send", show(busiest, "tx_bytes_sec"));
            let mut sections = vec![summary, nic];
            for (role, c) in [("Primary", Some('C')), ("Secondary", secondary)] {
                let Some(c) = c else { continue };
                let mut block = Section::new(format!("{role}   /   {c}:"));
                let disk = drives.row(c, disks);
                if disk.is_none() {
                    block.add("Disk", NA);
                } else if c != 'C' && drives.shared(c) {
                    block.add("Shared with C:", "I/O shown once");
                } else {
                    block.add("Active time", show(disk, "active_pct"));
                    block.add("Read", show(disk, "read_bytes_sec"));
                    block.add("Write", show(disk, "write_bytes_sec"));
                }
                sections.push(block);
            }
            return sections;
        }
        for (label, key) in [
            ("RAM total", "ram_total_bytes"),
            ("RAM available", "ram_available_bytes"),
            ("Commit limit", "commit_limit_bytes"),
            ("Pagefile used", "pagefile_used_bytes"),
            ("Pagefile total", "pagefile_total_bytes"),
            ("Pagefile usage", "pagefile_usage_pct"),
        ] {
            summary.add(label, show(memory, key));
        }
        let mut cores = Section::new("Logical processors");
        let mut ordered: Vec<_> = cpu.iter().filter(|s| s.tags.contains_key("core")).collect();
        ordered.sort_by_key(|s| core_order(s));
        for s in ordered {
            cores.add(
                format!("CPU {}", s.tags["core"]),
                show(Some(s), "cpu_usage_pct"),
            );
        }
        if cores.rows.is_empty() {
            cores.add("Per-core usage", NA);
        }
        let mut sections = vec![summary, cores];
        if disks.is_empty() {
            let mut block = Section::new("Physical disks");
            block.add("Disk activity", NA);
            sections.push(block);
        }
        for disk in disks {
            let mut block = Section::new(format!(
                "Disk  /  {}",
                crate::drives::disk_id(disk)
                    .map(|n| {
                        let letters = drives
                            .0
                            .iter()
                            .filter(|(_, v)| **v == Some(n))
                            .map(|(c, _)| format!("{c}:"))
                            .collect::<Vec<_>>();
                        if letters.is_empty() {
                            disk.tags["disk"].clone()
                        } else {
                            format!("{n}   {}", letters.join("  "))
                        }
                    })
                    .unwrap_or_else(|| NA.into())
            ));
            block.add("Active time", show(Some(disk), "active_pct"));
            for (dir, label) in [("read", "Read"), ("write", "Write")] {
                block.add(
                    label,
                    format!(
                        "{}   ·   {}",
                        show(Some(disk), &format!("{dir}_bytes_sec")),
                        show(Some(disk), &format!("{dir}_iops"))
                    ),
                );
                block.add(
                    format!("{label} latency"),
                    show(Some(disk), &format!("{dir}_latency_ms")),
                );
            }
            sections.push(block)
        }
        if network.is_empty() {
            let mut block = Section::new("Network");
            block.add("Interfaces", NA);
            sections.push(block);
        }
        for nic in network {
            let alias = nic.tags.get("alias").map_or(NA, String::as_str);

            let mut block = Section::new(format!("Network  /  {alias}"));
            for (dir, label) in [("rx", "Receive"), ("tx", "Send")] {
                block.add(
                    label,
                    format!(
                        "{}   ·   {}",
                        show(Some(nic), &format!("{dir}_bytes_sec")),
                        show(Some(nic), &format!("{dir}_packets_sec"))
                    ),
                );
            }
            sections.push(block);
        }
        sections
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn overview_resolves_physical_io_once_and_recovers() {
        let mut snapshot = Snapshot::default();
        let disk = |name: &str, value: i64| MetricSample {
            measurement: "disk".into(),
            timestamp_ns: 1,
            tags: [("disk".into(), name.into())].into(),
            fields: [
                ("active_pct".into(), Field::Integer(value)),
                ("read_bytes_sec".into(), Field::Integer(1024)),
            ]
            .into(),
        };
        snapshot.sources.insert(
            "disk".into(),
            Source::Ready(vec![disk("0 D:", 20), disk("1 C:", 40)]),
        );
        let view = DisplayState(Some(snapshot));
        let mut drives = Drives([('C', Some(1)), ('F', Some(1)), ('G', Some(0))].into());
        let none = view.sections(false, &drives, None);
        assert_eq!(none.len(), 3);
        assert_eq!(none[2].rows[0].1, "40.0%");
        let shared = view.sections(false, &drives, Some('F'));
        assert_eq!(shared[3].rows.len(), 1);
        assert_eq!(shared[3].rows[0].0, "Shared with C:");
        assert_eq!(view.trends(&drives, Some('F'))[3], None);
        drives.0.remove(&'G');
        assert_eq!(view.sections(false, &drives, Some('G'))[3].rows[0].1, NA);
        drives.0.insert('G', Some(0));
        assert_eq!(
            view.sections(false, &drives, Some('G'))[3].rows[0].1,
            "20.0%"
        );
        assert_eq!(view.trends(&drives, Some('G'))[3], Some(20.));
        assert_eq!(
            view.sections(true, &drives, None)
                .iter()
                .filter(|s| s.title.starts_with("Disk  /"))
                .count(),
            2
        );
    }
    #[test]
    fn observed_zero_is_not_missing() {
        let mut s = Snapshot::default();
        s.sources.insert(
            "memory".into(),
            Source::Ready(vec![MetricSample {
                measurement: "system".into(),
                tags: Default::default(),
                fields: [("ram_used_bytes".into(), Field::Integer(0))].into(),
                timestamp_ns: 1,
            }]),
        );
        let mut state = DisplayState(Some(s));
        assert_eq!(
            state.sections(false, &Drives::default(), None)[0].rows[1].1,
            "0.00 GiB"
        );
        state
            .0
            .as_mut()
            .unwrap()
            .sources
            .insert("memory".into(), Source::Stale);
        assert_eq!(
            state.sections(true, &Drives::default(), None)[0].rows[1].1,
            NA
        );
        assert_eq!(
            DisplayState::default().sections(false, &Drives::default(), None)[0].rows[1].1,
            NA
        );
    }
    #[test]
    fn memory_only_notice_skips_startup_and_clears_on_reconnect() {
        let mut snapshot = Snapshot {
            sequence: 1,
            ..Default::default()
        };
        snapshot
            .sources
            .insert("memory".into(), Source::Ready(vec![]));
        let mut view = DisplayState(Some(snapshot));
        assert!(!view.status().contains("Memory only"));
        view.0.as_mut().unwrap().sequence = 553;
        assert!(view.status().contains("Memory only"));
        view.0
            .as_mut()
            .unwrap()
            .sources
            .insert("cpu".into(), Source::Ready(vec![]));
        assert!(!view.status().contains("Memory only"));
    }
    #[test]
    fn display_units() {
        assert_eq!(format_value("rx_bytes_sec", Some(1048576.)), "1.0 MiB/s");
        assert_eq!(format_value("ram_usage_pct", Some(12.345)), "12.3%");
        assert_eq!(
            DisplayState::default().trends(&Drives::default(), None),
            [None; 6]
        );
    }
}
