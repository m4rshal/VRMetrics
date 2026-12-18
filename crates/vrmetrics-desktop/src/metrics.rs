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
    (n.is_finite() && n >= 0. && !(n == 0. && k.starts_with("cpu_frame_"))).then_some(n)
}
pub fn format_value(key: &str, n: Option<f64>) -> String {
    let Some(n) = n else { return NA.into() };
    match key {
        "dropped_frames" => return format!("{n:.0}"),
        "temperature_c" => return format!("{n:.0} °C"),
        "power_w" => return format!("{n:.1} W"),
        k if k.ends_with("_mhz") => return format!("{n:.0} MHz"),
        k if k.ends_with("_kb_sec") => return format!("{n:.0} KB/s"),
        k if k.ends_with("_fps") => return format!("{n:.1} FPS"),
        k if k.ends_with("_hz") => return format!("{n:.0} Hz"),
        _ => {}
    }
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
fn text_field<'a>(s: &'a MetricSample, key: &str) -> Option<&'a str> {
    match s.fields.get(key) {
        Some(Field::Text(v)) if !v.trim().is_empty() => Some(v),
        _ => None,
    }
}
fn gpu_name(s: &MetricSample) -> &str {
    text_field(s, "display_name")
        .or_else(|| text_field(s, "name"))
        .unwrap_or(NA)
}

fn show(row: Option<&MetricSample>, key: &str) -> String {
    format_value(key, row.and_then(|s| get(s, key)))
}
/// 件数は単位を付けず整数で表示する。
fn count(row: Option<&MetricSample>, key: &str) -> String {
    match row.and_then(|s| get(s, key)) {
        Some(n) => format!("{n:.0}"),
        None => NA.into(),
    }
}
fn text(row: Option<&MetricSample>, key: &str) -> String {
    row.and_then(|s| text_field(s, key))
        .unwrap_or(NA)
        .to_owned()
}
fn date(row: Option<&MetricSample>, k: &str) -> String {
    use windows_sys::Win32::{
        Foundation::{FILETIME, SYSTEMTIME},
        System::Time::FileTimeToSystemTime,
    };
    let Some(ms) = row.and_then(|r| get(r, k)) else {
        return NA.into();
    };
    let Some(t) = (ms as u64)
        .checked_add(11644473600000)
        .and_then(|n| n.checked_mul(10000))
    else {
        return NA.into();
    };
    let ft = FILETIME {
        dwLowDateTime: t as u32,
        dwHighDateTime: (t >> 32) as u32,
    };
    let mut d = SYSTEMTIME::default();
    // SAFETY: 有効な FILETIME と SYSTEMTIME の出力領域を渡す。UTC 表示。
    if unsafe { FileTimeToSystemTime(&ft, &mut d) } == 0 {
        return NA.into();
    }
    format!(
        "{:04}-{:02}-{:02} {:02}:{:02}:{:02}",
        d.wYear, d.wMonth, d.wDay, d.wHour, d.wMinute, d.wSecond
    )
}
fn duration(r: &MetricSample) -> String {
    let Some(n) = get(r, "elapsed_sec") else {
        return NA.into();
    };
    let n = n as u64;
    format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
}
fn session_card(r: &MetricSample, detail: bool) -> Section {
    let history = r.measurement == "session_history";
    let mut card = Section::new(if history {
        "Session details"
    } else {
        "Active session"
    });
    card.add("Application", text(Some(r), "app"));
    card.add("Elapsed", duration(r));
    card.add("Average FPS", show(Some(r), "average_fps"));
    if detail {
        card.add("Session ID", text(Some(r), "id"));
        card.add("Start · UTC", date(Some(r), "start_ms"));
        if history {
            card.add("End · UTC", date(Some(r), "end_ms"));
            card.add("Ended by", text(Some(r), "reason"));
        }
        for (label, key) in [("CPU interval", "cpu_interval"), ("GPU frame", "gpu_frame")] {
            for kind in ["min", "avg", "max", "p95", "p99"] {
                card.add(
                    format!("{label} · {kind}"),
                    show(Some(r), &format!("{key}_{kind}_ms")),
                );
            }
        }
        for (label, key) in [
            ("Peak working set", "peak_ram_bytes"),
            ("Peak dedicated", "peak_vram_bytes"),
        ] {
            card.add(label, show(Some(r), key));
        }
        card.add("Reprojected", count(Some(r), "reprojected_frames"));
        card.add("Dropped", count(Some(r), "dropped_frames"));
    }
    card
}
fn steamvr_state(status: Option<&MetricSample>) -> &'static str {
    match status.and_then(|s| text_field(s, "state")) {
        Some("active") => "Active",
        Some("connecting") => "Connecting",
        Some("connection_error") => "Connection error",
        Some("no_hmd") => "HMD not connected",
        Some("not_running") => "Not running",
        _ => NA,
    }
}
fn core_order(s: &MetricSample) -> (u32, u32) {
    let id = &s.tags["core"];
    id.split_once(',')
        .and_then(|(g, i)| Some((g.parse().ok()?, i.parse().ok()?)))
        .unwrap_or((u32::MAX, u32::MAX))
}
impl DisplayState {
    pub fn warning(&self) -> Option<String> {
        crate::control::compatibility(self.0.as_ref()?).err()
    }
    pub fn status(&self) -> String {
        if let Some(warning) = self.warning() {
            return warning;
        }
        match &self.0 {
            Some(s) => format!(
                "Connected  /  Collector {}  /  Snapshot {}  /  Dropped {}",
                env!("CARGO_PKG_VERSION"),
                s.sequence,
                s.dropped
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
    pub fn gpu_choices(&self) -> impl Iterator<Item = (&str, String)> {
        self.rows("gpu").iter().filter_map(|s| {
            let id = s.tags.get("gpu")?;
            let slot = s
                .tags
                .get("pci")
                .cloned()
                .unwrap_or_else(|| format!("{id} (session only)"));
            Some((id.as_str(), format!("{} / {slot}", gpu_name(s))))
        })
    }
    fn gpu(&self, id: Option<&str>) -> Option<&MetricSample> {
        let rows = self.rows("gpu");
        if let Some(id) = id {
            return rows
                .iter()
                .find(|s| s.tags.get("gpu").is_some_and(|v| v == id));
        }
        rows.iter()
            .find(|s| s.tags.get("gpu").is_some_and(|v| v.starts_with("10de-")))
            .or_else(|| rows.first())
    }
    pub fn gpu_id(&self, id: Option<&str>) -> Option<&str> {
        self.gpu(id)?.tags.get("gpu").map(String::as_str)
    }
    pub fn gpu_trends(&self, id: Option<&str>) -> [Option<f64>; 6] {
        let gpu = self.gpu(id);
        [
            "utilization_pct",
            "memory_controller_pct",
            "dedicated_used_bytes",
            "shared_used_bytes",
            "graphics_mhz",
            "memory_mhz",
        ]
        .map(|k| gpu.and_then(|s| get(s, k)))
    }
    pub fn steamvr_trends(&self) -> [Option<f64>; 7] {
        let rows = self.rows("steamvr");
        let field = |measurement: &str, key: &str| {
            rows.iter()
                .find(|s| s.measurement == measurement)
                .and_then(|s| get(s, key))
        };
        let frame = |key| field("steamvr_frame", key);
        [
            frame("app_fps"),
            frame("compositor_fps"),
            frame("cpu_frame_avg_ms"),
            frame("gpu_frame_avg_ms"),
            frame("reprojected_frames"),
            frame("dropped_frames"),
            field("steamvr_status", "frame_budget_ms"),
        ]
    }
    pub fn session_choices(&self) -> Vec<(String, String)> {
        self.rows("process")
            .iter()
            .filter(|r| r.measurement == "session_history")
            .map(|r| {
                (
                    text(Some(r), "id"),
                    format!(
                        "{} UTC   ·   {}   ·   {}",
                        date(Some(r), "start_ms"),
                        text(Some(r), "app"),
                        duration(r)
                    ),
                )
            })
            .collect()
    }
    pub fn session_sections(&self, detail: bool, selected: Option<&str>) -> Vec<Section> {
        let rows = self.rows("process");
        let find = |name: &str| rows.iter().find(|r| r.measurement == name);
        let p = find("process");
        let active = find("active_session");
        let mut app = Section::new("Scene process");
        app.add("Application", text(p, "app"));
        app.add("CPU", show(p, "cpu_pct"));
        app.add("Working set", show(p, "working_bytes"));
        app.add("Dedicated GPU", show(p, "dedicated_bytes"));
        if detail {
            app.add("Scene", text(p, "kind"));
            app.add("PID", count(p, "pid"));
            app.add("Created · UTC", date(p, "created_ms"));
            app.add("Private memory", show(p, "private_bytes"));
            app.add("Shared GPU", show(p, "shared_bytes"));
            app.add("Local history", text(find("session_status"), "storage"));
        }
        let mut cards = vec![
            active.map(|r| session_card(r, detail)).unwrap_or_else(|| {
                let mut s = Section::new("Active session");
                s.add(
                    "Status",
                    if rows.is_empty() {
                        NA
                    } else {
                        "No active session"
                    },
                );
                s
            }),
            app,
        ];
        if detail
            && let Some(record) = rows
                .iter()
                .find(|r| r.measurement == "session_history" && text_field(r, "id") == selected)
                .or_else(|| find("session_history"))
        {
            cards.push(session_card(record, true));
        }
        cards
    }
    /// SteamVR の状態と Frame Timing。値が無いものは Unavailable と表示し、0 で代用しない。
    pub fn steamvr_sections(&self, detail: bool) -> Vec<Section> {
        let rows = self.rows("steamvr");
        let status = rows.iter().find(|s| s.measurement == "steamvr_status");
        let frame = rows.iter().find(|s| s.measurement == "steamvr_frame");
        let state = match self.0.as_ref().and_then(|s| s.sources.get("steamvr")) {
            Some(Source::Ready(_)) => steamvr_state(status).to_owned(),
            Some(Source::Stale) => "Collector stale".to_owned(),
            Some(Source::Failed | Source::Panicked) => "Collector error".to_owned(),
            None => NA.to_owned(),
        };
        let mut main = Section::new(format!("SteamVR  /  {state}"));
        main.add("Application FPS", show(frame, "app_fps"));
        main.add("Compositor FPS (est.)", show(frame, "compositor_fps"));
        main.add("HMD refresh rate", show(status, "hmd_refresh_hz"));
        main.add("Frame budget", show(status, "frame_budget_ms"));
        main.add("GPU frame time (p95)", show(frame, "gpu_frame_p95_ms"));
        main.add("Reprojection rate", show(frame, "reprojection_rate_pct"));
        main.add("Dropped frames / window", count(frame, "dropped_frames"));
        if !detail {
            return vec![main];
        }
        let mut timing = Section::new("Frame timing (1 s)");
        for (label, key) in [
            ("CPU interval average", "cpu_frame_avg_ms"),
            ("CPU interval p95", "cpu_frame_p95_ms"),
            ("CPU interval p99", "cpu_frame_p99_ms"),
            ("GPU frame average", "gpu_frame_avg_ms"),
            ("GPU frame p95", "gpu_frame_p95_ms"),
            ("GPU frame p99", "gpu_frame_p99_ms"),
            ("Compositor GPU average", "compositor_frame_avg_ms"),
            ("Compositor GPU p95", "compositor_frame_p95_ms"),
        ] {
            timing.add(label, show(frame, key));
        }
        let mut frames = Section::new("Frame counts (1 s)");
        for (label, key) in [
            ("Observed frames", "frames"),
            ("Missing frames", "missing_frames"),
            ("Dropped frames", "dropped_frames"),
            ("Reprojected frames", "reprojected_frames"),
            ("Motion smoothing frames", "motion_smoothing_frames"),
        ] {
            frames.add(label, count(frame, key));
        }
        let mut hmd = Section::new("HMD & session");
        hmd.add("Model", text(status, "hmd_model"));
        hmd.add(
            "Recommended render size (per eye)",
            match (
                status.and_then(|s| get(s, "recommended_render_width")),
                status.and_then(|s| get(s, "recommended_render_height")),
            ) {
                (Some(w), Some(h)) => format!("{w:.0} × {h:.0}"),
                _ => NA.into(),
            },
        );
        hmd.add("Counter resets", count(status, "session_resets"));
        hmd.add("Motion smoothing enabled", NA);
        let mut diagnostics = Section::new("OpenVR diagnostics");
        diagnostics.add("SteamVR runtime", text(status, "runtime"));
        diagnostics.add("vrserver PID", count(status, "vrserver_pid"));
        diagnostics.add(
            "OpenVR",
            match status.and_then(|s| s.fields.get("openvr_connected")) {
                Some(Field::Boolean(true)) => "Connected",
                Some(Field::Boolean(false)) => "Disconnected",
                _ => NA,
            },
        );
        diagnostics.add("Failed attempts", count(status, "attempts"));
        if let Some(sec) = status.and_then(|s| get(s, "retry_sec")) {
            diagnostics.add("Retry in", format!("{sec:.0} s"));
        }
        if let Some(stage) = status.and_then(|s| text_field(s, "error_stage")) {
            diagnostics.add("Operation", stage);
            if let Some(Field::Integer(code)) = status.and_then(|s| s.fields.get("error_code")) {
                diagnostics.add("OpenVR error", code.to_string());
            }
            diagnostics.add("Symbol", text(status, "error_symbol"));
            diagnostics.add("Details", text(status, "error_description"));
        }
        vec![main, diagnostics, timing, frames, hmd]
    }
    pub fn gpu_sections(&self, id: Option<&str>, detail: bool) -> Vec<Section> {
        let gpu = self.gpu(id);
        let name = gpu.map_or(NA, gpu_name);
        let mut main = Section::new(format!("GPU  /  {name}"));
        let mut memory = Section::new("GPU memory");
        let mut sensors = Section::new("Clocks & cooling");
        let mut pci = Section::new("Adapter & PCIe");
        for (label, key) in [
            ("Utilization", "utilization_pct"),
            ("Temperature", "temperature_c"),
            ("Board power", "power_w"),
        ] {
            main.add(label, show(gpu, key));
        }
        for (label, key) in [
            ("Dedicated used", "dedicated_used_bytes"),
            ("Dedicated total", "dedicated_total_bytes"),
            ("Shared used", "shared_used_bytes"),
        ] {
            memory.add(label, show(gpu, key));
        }
        if !detail {
            return vec![main, memory];
        }
        main.add("Busiest engine", show(gpu, "engine_peak_pct"));
        main.add(
            "Utilization source",
            if gpu.and_then(|s| get(s, "nvml_gpu_pct")).is_some() {
                "NVML"
            } else if gpu.and_then(|s| get(s, "engine_peak_pct")).is_some() {
                "PDH"
            } else {
                NA
            },
        );
        memory.add("NVML used", show(gpu, "nvml_used_bytes"));
        memory.add("NVML total", show(gpu, "nvml_total_bytes"));
        memory.add("NVML reserved", show(gpu, "nvml_reserved_bytes"));
        for (label, key) in [
            ("GPU clock", "graphics_mhz"),
            ("Memory clock", "memory_mhz"),
            ("Memory controller", "memory_controller_pct"),
            ("Fan", "fan_pct"),
        ] {
            sensors.add(label, show(gpu, key));
        }
        for (label, key) in [
            ("Model", "model"),
            ("Name source", "name_source"),
            ("Raw name", "raw_name"),
            ("DXGI name", "name"),
            ("NVML name", "nvml_name"),
        ] {
            pci.add(label, gpu.and_then(|s| text_field(s, key)).unwrap_or(NA));
        }
        for (label, key) in [
            ("LUID", "luid"),
            ("PCI", "pci"),
            ("Vendor ID", "vendor_id"),
            ("Device ID", "device_id"),
            ("Subsystem vendor", "subsystem_vendor_id"),
            ("Subsystem device", "subsystem_device_id"),
        ] {
            pci.add(
                label,
                gpu.and_then(|s| s.tags.get(key)).map_or(NA, String::as_str),
            );
        }
        pci.add("PCIe RX", show(gpu, "pcie_rx_kb_sec"));
        pci.add("PCIe TX", show(gpu, "pcie_tx_kb_sec"));
        vec![main, memory, sensors, pci]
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
    fn gpu_selection_is_stable_and_missing_never_switches_to_another_card() {
        let gpu = |id: &str, n: i64| MetricSample {
            timestamp_ns: 1,
            measurement: "gpu".into(),
            tags: [("gpu".into(), id.into())].into(),
            fields: [("utilization_pct".into(), Field::Integer(n))].into(),
        };
        let mut view = DisplayState(Some(Snapshot::default()));
        let source = |rows| Snapshot {
            sources: [("gpu".into(), Source::Ready(rows))].into(),
            ..Default::default()
        };
        view.0 = Some(source(vec![gpu("1002-a", 12), gpu("10de-b", 0)]));
        assert_eq!(view.gpu_id(None), Some("10de-b"));
        assert_eq!(view.gpu_trends(None)[0], Some(0.));
        assert_eq!(view.gpu_trends(Some("1002-a"))[0], Some(12.));
        assert_eq!(view.gpu_sections(None, true)[0].rows[1].1, NA);
        view.0 = Some(source(vec![gpu("10de-b", 20)]));
        assert_eq!(view.gpu_trends(Some("1002-a")), [None; 6]);
        view.0 = Some(source(vec![gpu("10de-b", 20), gpu("1002-a", 8)]));
        assert_eq!(view.gpu_trends(Some("1002-a"))[0], Some(8.));
    }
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
    fn compatibility_is_independent_of_received_metrics() {
        let mut view = DisplayState::default();
        assert!(!view.status().contains("Connected"));
        let mut s = Snapshot::default();
        s.sources.insert("memory".into(), Source::Ready(vec![]));
        view.0 = Some(s.clone());
        assert!(view.status().contains("Legacy Collector"));
        assert!(!view.status().contains("Connected"));
        let mut info = vrmetrics_ipc::CollectorInfo {
            version: env!("CARGO_PKG_VERSION").into(),
            capabilities: ["cpu", "disk", "network", "memory", "extra"]
                .map(String::from)
                .into(),
        };
        s.collector = Some(info.clone());
        view.0 = Some(s.clone());
        assert!(view.status().contains("missing gpu"));
        info.capabilities.extend(
            [
                "gpu",
                "gpu_model",
                "steamvr",
                "steamvr_present",
                "steamvr_diagnostics",
                "process",
                "sessions",
            ]
            .map(String::from),
        );
        s.collector = Some(info.clone());
        view.0 = Some(s.clone());
        assert!(view.status().starts_with("Connected"));
        s.sources.insert("gpu".into(), Source::Failed);
        view.0 = Some(s.clone());
        assert!(view.warning().is_none());
        info.version = "0.0.0".into();
        s.collector = Some(info);
        view.0 = Some(s);
        assert!(view.status().contains("Version mismatch"));
        assert!(view.status().contains("Restart collector"));
    }
    #[test]
    fn sessions_keep_missing_and_select_by_id() {
        let make = |id: &str| MetricSample {
            timestamp_ns: 1,
            measurement: "session_history".into(),
            tags: Default::default(),
            fields: [
                ("id".into(), Field::Text(id.into())),
                ("elapsed_sec".into(), Field::Integer(62)),
                ("start_ms".into(), Field::Integer(0)),
            ]
            .into(),
        };
        let mut s = Snapshot::default();
        s.sources
            .insert("process".into(), Source::Ready(vec![make("a"), make("b")]));
        let v = DisplayState(Some(s));
        assert_eq!(v.session_choices().len(), 2);
        let sections = v.session_sections(true, Some("b"));
        let fields = &sections.last().unwrap().rows;
        for (k, value) in [
            ("Session ID", "b"),
            ("Elapsed", "00:01:02"),
            ("Average FPS", NA),
            ("Start · UTC", "1970-01-01 00:00:00"),
        ] {
            assert!(fields.contains(&(k.into(), value.into())));
        }
    }
    #[test]
    fn steamvr_states_never_show_missing_values_as_zero() {
        let value = |sections: &[Section], title: &str, label: &str| -> String {
            sections
                .iter()
                .find(|s| s.title.contains(title))
                .and_then(|s| s.rows.iter().find(|(l, _)| l == label))
                .map(|(_, v)| v.clone())
                .unwrap_or_default()
        };
        let mut view = DisplayState::default();
        assert!(value(&view.steamvr_sections(false), "SteamVR", "Application FPS") == NA);
        let mut s = Snapshot::default();
        s.sources.insert(
            "steamvr".into(),
            Source::Ready(vec![MetricSample {
                measurement: "steamvr_status".into(),
                tags: Default::default(),
                fields: [("state".to_string(), Field::Text("not_running".into()))]
                    .into_iter()
                    .collect(),
                timestamp_ns: 0,
            }]),
        );
        view.0 = Some(s.clone());
        let overview = view.steamvr_sections(false);
        assert_eq!(overview[0].title, "SteamVR  /  Not running");
        assert_eq!(value(&overview, "SteamVR", "Application FPS"), NA);
        assert_eq!(value(&overview, "SteamVR", "Dropped frames / window"), NA);
        s.sources.insert("steamvr".into(), Source::Failed);
        view.0 = Some(s.clone());
        assert_eq!(
            view.steamvr_sections(false)[0].title,
            "SteamVR  /  Collector error"
        );
        s.sources.insert("steamvr".into(), Source::Stale);
        view.0 = Some(s);
        assert_eq!(
            view.steamvr_sections(true)[0].title,
            "SteamVR  /  Collector stale"
        );
    }
    #[test]
    fn steamvr_series_keep_gaps_budget_and_zero_counts() {
        let sample = |measurement: &str, fields| MetricSample {
            measurement: measurement.into(),
            fields,
            timestamp_ns: 1,
            tags: Default::default(),
        };
        let rows = vec![
            sample(
                "steamvr_status",
                [("frame_budget_ms".into(), Field::Float(11.11))].into(),
            ),
            sample(
                "steamvr_frame",
                [
                    ("app_fps".into(), Field::Float(45.)),
                    ("compositor_fps".into(), Field::Float(90.)),
                    ("cpu_frame_avg_ms".into(), Field::Float(0.)),
                    ("gpu_frame_avg_ms".into(), Field::Float(8.)),
                    ("reprojected_frames".into(), Field::Integer(4)),
                    ("dropped_frames".into(), Field::Integer(0)),
                ]
                .into(),
            ),
        ];
        assert_eq!(show(rows.get(1), "cpu_frame_avg_ms"), NA);
        let mut s = Snapshot::default();
        s.sources.insert("steamvr".into(), Source::Ready(rows));
        assert_eq!(
            DisplayState(Some(s)).steamvr_trends(),
            [
                Some(45.),
                Some(90.),
                None,
                Some(8.),
                Some(4.),
                Some(0.),
                Some(11.11)
            ]
        );
        assert_eq!(DisplayState::default().steamvr_trends(), [None; 7]);
        assert_eq!(format_value("dropped_frames", Some(0.)), "0");
    }
    #[test]
    fn steamvr_error_is_not_a_stopped_runtime() {
        let mut s = Snapshot::default();
        s.sources.insert(
            "steamvr".into(),
            Source::Ready(vec![MetricSample {
                timestamp_ns: 0,
                measurement: "steamvr_status".into(),
                tags: Default::default(),
                fields: [
                    ("state".into(), Field::Text("connection_error".into())),
                    ("runtime".into(), Field::Text("running".into())),
                    ("error_stage".into(), Field::Text("VR_InitInternal".into())),
                    ("error_code".into(), Field::Integer(121)),
                    ("openvr_connected".into(), Field::Boolean(false)),
                ]
                .into(),
            }]),
        );
        let view = DisplayState(Some(s));
        let sections = view.steamvr_sections(true);
        assert_eq!(sections[0].title, "SteamVR  /  Connection error");
        assert!(
            sections[1]
                .rows
                .contains(&("OpenVR error".into(), "121".into()))
        );
        assert!(
            sections[1]
                .rows
                .contains(&("OpenVR".into(), "Disconnected".into()))
        );
        assert_eq!(view.steamvr_trends(), [None; 7]);
    }

    #[test]
    fn steamvr_units_are_explicit() {
        assert_eq!(format_value("app_fps", Some(89.96)), "90.0 FPS");
        assert_eq!(format_value("hmd_refresh_hz", Some(90.)), "90 Hz");
        assert_eq!(format_value("gpu_frame_p95_ms", Some(7.5)), "7.500 ms");
        assert_eq!(format_value("reprojection_rate_pct", Some(2.5)), "2.5%");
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
