use crate::{Error, row};
use vrmetrics_core::{Collector, Field, MetricSample};
use windows::{
    Win32::System::ProcessStatus::*,
    core::{BOOL, PCWSTR},
};

pub struct Memory;
#[derive(Default)]
struct Pages {
    used: usize,
    total: usize,
    overflow: bool,
}
unsafe extern "system" fn page(
    ctx: *mut core::ffi::c_void,
    info: *mut ENUM_PAGE_FILE_INFORMATION,
    _: PCWSTR,
) -> BOOL {
    // SAFETY: 同期列挙の間だけ有効な集計先と OS 提供の情報を参照する。
    let (sum, p) = unsafe { (&mut *ctx.cast::<Pages>(), &*info) };
    if let (Some(used), Some(total)) = (
        sum.used.checked_add(p.TotalInUse),
        sum.total.checked_add(p.TotalSize),
    ) {
        sum.used = used;
        sum.total = total;
    } else {
        sum.overflow = true;
    }
    BOOL(1)
}
fn ratio(used: usize, total: usize) -> Option<Field> {
    (total > 0 && used <= total).then(|| Field::Float(used as f64 * 100. / total as f64))
}
impl Collector for Memory {
    fn name(&self) -> &str {
        "memory"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        let mut m = PERFORMANCE_INFORMATION::default();
        // SAFETY: 出力構造体と渡すサイズは一致する。
        unsafe { GetPerformanceInfo(&mut m, size_of::<PERFORMANCE_INFORMATION>() as u32) }?;
        if m.PageSize == 0 {
            return Err("invalid page size".into());
        }
        let mut s = row("system")?;
        let used = m.PhysicalTotal.checked_sub(m.PhysicalAvailable);
        let mut pages = Pages::default();
        // SAFETY: pages は同期呼び出しが完了するまで生存し、コールバックだけが更新する。
        let valid = unsafe { EnumPageFilesW(Some(page), std::ptr::from_mut(&mut pages).cast()) }
            .is_ok()
            && !pages.overflow
            && pages.total > 0;
        for (key, n) in [
            ("ram_total_bytes", Some(m.PhysicalTotal)),
            ("ram_used_bytes", used),
            ("ram_available_bytes", Some(m.PhysicalAvailable)),
            ("commit_used_bytes", Some(m.CommitTotal)),
            ("commit_limit_bytes", Some(m.CommitLimit)),
            ("pagefile_used_bytes", valid.then_some(pages.used)),
            ("pagefile_total_bytes", valid.then_some(pages.total)),
        ] {
            if let Some(v) = n
                .and_then(|n| n.checked_mul(m.PageSize))
                .and_then(|v| i64::try_from(v).ok())
            {
                s.fields.insert(key.into(), Field::Integer(v));
            }
        }
        if let Some(v) = used.and_then(|v| ratio(v, m.PhysicalTotal)) {
            s.fields.insert("ram_usage_pct".into(), v);
        }
        if valid && let Some(v) = ratio(pages.used, pages.total) {
            s.fields.insert("pagefile_usage_pct".into(), v);
        }
        Ok(vec![s])
    }
}
#[test]
fn zero_capacity_is_missing() {
    assert_eq!(ratio(0, 0), None);
    assert_eq!(ratio(0, 10), Some(Field::Float(0.)));
    assert_eq!(ratio(5, 10), Some(Field::Float(50.)));
}
