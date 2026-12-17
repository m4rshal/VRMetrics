#[cfg(not(windows))]
fn main() {
    eprintln!("Windows only");
}
#[cfg(windows)]
fn main() {
    probe::run();
}
#[cfg(windows)]
mod probe {
    use std::{
        collections::BTreeMap,
        time::{Duration, Instant},
    };
    use windows::{
        Win32::{
            NetworkManagement::IpHelper::*,
            System::{Performance::*, ProcessStatus::*},
        },
        core::{BOOL, PCWSTR, w},
    };

    struct Query(PDH_HQUERY);
    impl Drop for Query {
        fn drop(&mut self) {
            // SAFETY: open 成功時だけ所有し、子 counter もここで一括解放する。
            unsafe {
                PdhCloseQuery(self.0);
            }
        }
    }
    impl Query {
        fn open() -> Option<Self> {
            let mut q = Default::default();
            // SAFETY: リアルタイムソース、書き込み可能なハンドル領域。
            (unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut q) } == 0).then(|| Self(q))
        }
        fn sample(&self) -> bool {
            // SAFETY: self の生存中は query が有効。
            unsafe { PdhCollectQueryData(self.0) == 0 }
        }
        fn counters(&self) -> Vec<(&'static str, PDH_HCOUNTER)> {
            [
                ("cpu_usage_pct", w!(r"\Processor(_Total)\% Processor Time")),
                (
                    "read_bytes_sec",
                    w!(r"\PhysicalDisk(_Total)\Disk Read Bytes/sec"),
                ),
                (
                    "write_bytes_sec",
                    w!(r"\PhysicalDisk(_Total)\Disk Write Bytes/sec"),
                ),
                ("read_iops", w!(r"\PhysicalDisk(_Total)\Disk Reads/sec")),
                ("write_iops", w!(r"\PhysicalDisk(_Total)\Disk Writes/sec")),
            ]
            .into_iter()
            .filter_map(|(name, path)| {
                let mut c = Default::default();
                // SAFETY: 静的な終端付きパス、出力先は有効。呼び出し側は query 解放前に読む。
                (unsafe { PdhAddEnglishCounterW(self.0, path, 0, &mut c) } == 0)
                    .then_some((name, c))
            })
            .collect()
        }
    }
    unsafe extern "system" fn page(
        ctx: *mut core::ffi::c_void,
        info: *mut ENUM_PAGE_FILE_INFORMATION,
        _: PCWSTR,
    ) -> BOOL {
        // SAFETY: EnumPageFilesW が同期呼び出し中のみ渡す集計先とページ情報。
        unsafe {
            let sum = &mut *ctx.cast::<Option<usize>>();
            *sum = sum.and_then(|v| v.checked_add((*info).TotalInUse));
        }
        BOOL(1)
    }
    fn memory() {
        let mut m = PERFORMANCE_INFORMATION::default();
        // SAFETY: Windows 定義の構造体と一致するサイズ。
        if unsafe { GetPerformanceInfo(&mut m, size_of::<PERFORMANCE_INFORMATION>() as u32) }
            .is_err()
            || m.PageSize == 0
        {
            return;
        }
        let mut pages = Some(0usize);
        // SAFETY: pages は同期列挙完了まで生存し、callback のみが更新。
        if unsafe { EnumPageFilesW(Some(page), std::ptr::from_mut(&mut pages).cast()) }.is_err() {
            pages = None;
        }
        for (key, n) in [
            ("ram_total_bytes", Some(m.PhysicalTotal)),
            (
                "ram_used_bytes",
                m.PhysicalTotal.checked_sub(m.PhysicalAvailable),
            ),
            ("commit_used_bytes", Some(m.CommitTotal)),
            ("commit_limit_bytes", Some(m.CommitLimit)),
            ("pagefile_used_bytes", pages),
        ] {
            if let Some(bytes) = n.and_then(|v| v.checked_mul(m.PageSize)) {
                eprintln!("{key}={bytes}");
            }
        }
    }
    fn network() -> BTreeMap<u64, (u64, u64)> {
        let mut table = std::ptr::null_mut();
        let mut values = BTreeMap::new();
        // SAFETY: 成功時に OS が NumEntries 件分を確保。数値だけコピーし一度だけ解放。
        unsafe {
            if GetIfTable2(&mut table).is_ok() && !table.is_null() {
                let rows = std::slice::from_raw_parts(
                    std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
                    (*table).NumEntries as usize,
                );
                for row in rows {
                    values.insert(row.InterfaceLuid.Value, (row.InOctets, row.OutOctets));
                }
                FreeMibTable(table.cast());
            }
        }
        values
    }
    fn rate(old: u64, new: u64, elapsed: f64) -> Option<f64> {
        let value = new.checked_sub(old)? as f64 / elapsed;
        (value.is_finite() && elapsed > 0.).then_some(value)
    }
    pub fn run() {
        let q = Query::open();
        let counters = q.as_ref().map(Query::counters).unwrap_or_default();
        let primed = q.as_ref().is_some_and(Query::sample);
        let before = network();
        let start = Instant::now();
        std::thread::sleep(Duration::from_secs(1));
        let after = network();
        let seconds = start.elapsed().as_secs_f64();
        if primed && q.as_ref().is_some_and(Query::sample) {
            for (name, c) in counters {
                let mut value = PDH_FMT_COUNTERVALUE::default();
                // SAFETY: query は生存中。成功かつ VALID_DATA / NEW_DATA のときのみ DOUBLE を読む。
                unsafe {
                    if PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE, None, &mut value) == 0
                        && value.CStatus <= 1
                    {
                        let n = value.Anonymous.doubleValue;
                        if n.is_finite() && n >= 0. {
                            eprintln!("{name}={n:.2}");
                        }
                    }
                }
            }
        }
        memory();
        for (id, (rx, tx)) in after {
            if let Some(&(r, t)) = before.get(&id) {
                for (key, v) in [
                    ("rx_bytes_sec", rate(r, rx, seconds)),
                    ("tx_bytes_sec", rate(t, tx, seconds)),
                ] {
                    if let Some(n) = v {
                        eprintln!("interface={id} {key}={n:.2}");
                    }
                }
            }
        }
    }
    #[test]
    fn reset_is_missing() {
        assert_eq!(rate(4, 2, 1.), None);
        assert_eq!(rate(2, 2, 1.), Some(0.));
        assert_eq!(rate(2, 4, 0.), None);
        assert_eq!(rate(2, 5, 2.), Some(1.5));
    }
}
