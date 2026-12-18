use crate::pdh::Query;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{FILETIME, WAIT_TIMEOUT},
    System::{ProcessStatus::*, Threading::*},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Identity {
    pub pid: u32,
    pub created: u64,
}

#[derive(Default)]
pub(super) struct Sample {
    pub name: Option<String>,
    pub cpu: Option<f64>,
    pub working: Option<u64>,
    pub private: Option<u64>,
    pub dedicated: Option<u64>,
    pub shared: Option<u64>,
}
fn ticks(t: FILETIME) -> u64 {
    (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
}
fn open(pid: u32) -> Option<(OwnedHandle, Identity, u64)> {
    // SAFETY: OpenProcess 成功時のみ所有権を移す。各 FILETIME は独立した有効な出力領域。
    unsafe {
        let h = OpenProcess(
            PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_SYNCHRONIZE,
            0,
            pid,
        );
        if h.is_null() {
            return None;
        }
        let handle = OwnedHandle::from_raw_handle(h);
        let mut t = [FILETIME::default(); 4];
        let [start, end, kernel, user] = &mut t;
        if GetProcessTimes(h, start, end, kernel, user) == 0
            || WaitForSingleObject(h, 0) != WAIT_TIMEOUT
        {
            return None;
        }
        Some((
            handle,
            Identity {
                pid,
                created: ticks(*start),
            },
            ticks(*kernel) + ticks(*user),
        ))
    }
}
pub(super) fn identity(pid: u32) -> Option<Identity> {
    open(pid).map(|(_, key, _)| key)
}
#[derive(Default)]
pub(super) struct Sampler {
    last: Option<(Identity, Instant, u64)>,
    gpu: Option<Query>,
}
fn sum(pid: u32, values: Vec<(String, f64)>) -> Option<u64> {
    let prefix = format!("pid_{pid}_");
    values
        .into_iter()
        .filter(|(name, v)| name.starts_with(&prefix) && v.is_finite() && *v >= 0.)
        .map(|(_, v)| v as u64)
        .reduce(u64::saturating_add)
}
impl Sampler {
    pub fn read(&mut self, key: Identity) -> Option<Sample> {
        let (handle, current, total) = open(key.pid)?;
        if key != current {
            return None;
        }
        let now = Instant::now();
        let mut s = Sample::default();
        if let Some((id, at, old)) = self.last.replace((key, now, total))
            && id == key
            && let Some(diff) = total.checked_sub(old)
        {
            // SAFETY: ALL_PROCESSOR_GROUPS は全グループを対象にする定数。
            let cores = unsafe { GetActiveProcessorCount(u16::MAX) };
            let denom = now.duration_since(at).as_secs_f64() * f64::from(cores);
            if denom > 0. {
                s.cpu = Some((diff as f64 / 100_000. / denom).min(100.));
            }
        }
        let h = handle.as_raw_handle();
        // SAFETY: 同じプロセスハンドルを保持し、UTF-16 配列と EX 構造体の実サイズを渡す。
        unsafe {
            let mut buf = vec![0u16; 32768];
            let mut len = buf.len() as u32;
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len) != 0 {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                s.name = full.rsplit('\\').next().map(String::from);
            }
            let mut mem = PROCESS_MEMORY_COUNTERS_EX::default();
            mem.cb = size_of_val(&mem) as u32;
            if K32GetProcessMemoryInfo(
                h,
                (&mut mem as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
                mem.cb,
            ) != 0
            {
                s.working = Some(mem.WorkingSetSize as u64);
                s.private = Some(mem.PrivateUsage as u64);
            }
        }
        if self.gpu.is_none() {
            self.gpu = Query::new().ok()
        }
        if let Some(query) = &mut self.gpu {
            if query
                .sample(&[
                    ("dedicated", r"\GPU Process Memory(*)\Dedicated Usage"),
                    ("shared", r"\GPU Process Memory(*)\Shared Usage"),
                ])
                .is_ok()
            {
                s.dedicated = sum(key.pid, query.read("dedicated"));
                s.shared = sum(key.pid, query.read("shared"));
            } else {
                self.gpu = None
            }
        }
        // SAFETY: 生存中の同期権限付きハンドル。終了した PID の GPU 値は採用しない。
        (unsafe { WaitForSingleObject(h, 0) } == WAIT_TIMEOUT).then_some(s)
    }
}
#[test]
fn gpu_pid_boundary() {
    let values = vec![
        ("pid_10_luid_x".into(), 3.),
        ("pid_1_luid_y".into(), 4.),
        ("pid_1_luid_z".into(), 2.),
    ];
    assert_eq!(sum(1, values), Some(6));
    assert_eq!(sum(1, vec![]), None);
}
#[test]
fn current_process_and_reused_pid() {
    let key = identity(std::process::id()).unwrap();
    let mut sampler = Sampler::default();
    let s = sampler.read(key).unwrap();
    assert!(s.cpu.is_none() && s.name.is_some() && s.working.is_some() && s.private.is_some());
    assert!(
        sampler
            .read(Identity {
                created: key.created + 1,
                ..key
            })
            .is_none()
    );
}
