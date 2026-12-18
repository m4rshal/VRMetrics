//! NVIDIA の公開 nvml.h に対応する Windows x64 用の動的バインディング。
use super::Adapter;
use std::{
    ffi::{CString, c_void},
    time::{Duration, Instant},
};
use vrmetrics_core::{Field, MetricSample};
use windows::{
    Win32::{
        Foundation::{FreeLibrary, HMODULE},
        System::LibraryLoader::*,
    },
    core::{PCSTR, w},
};

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> u32;
type Lookup = unsafe extern "C" fn(*const u8, *mut Device) -> u32;
type Read<T> = unsafe extern "C" fn(Device, *mut T) -> u32;
type Indexed = unsafe extern "C" fn(Device, u32, *mut u32) -> u32;
#[repr(C)]
#[derive(Default)]
struct Pci {
    legacy: [u8; 16],
    domain: u32,
    bus: u32,
    device: u32,
    id: u32,
    subsystem: u32,
    bus_id: [u8; 32],
}
#[repr(C)]
#[derive(Default)]
struct Util {
    gpu: u32,
    memory: u32,
}
#[repr(C)]
#[derive(Default)]
struct Memory {
    version: u32,
    total: u64,
    reserved: u64,
    free: u64,
    used: u64,
}

struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: LoadLibraryExW で取得した参照を、全 API 呼び出しが終了した後に一度だけ解放。
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}
struct Api {
    _library: Library,
    shutdown: Init,
    sensors: Sensors,
}
type Name = unsafe extern "C" fn(Device, *mut std::ffi::c_char, u32) -> u32;
struct Sensors {
    name: Option<Name>,
    lookup: Lookup,
    pci: Read<Pci>,
    util: Option<Read<Util>>,
    memory: Option<Read<Memory>>,
    power: Option<Read<u32>>,
    fan: Option<Read<u32>>,
    temp: Option<Indexed>,
    clock: Option<Indexed>,
    pcie: Option<Indexed>,
}
impl Drop for Api {
    fn drop(&mut self) {
        // SAFETY: 初期化に成功した場合だけ Api が生成される。DLL は Drop 完了まで生存。
        unsafe {
            (self.shutdown)();
        }
    }
}
impl Api {
    fn load() -> Option<Self> {
        // SAFETY: システムディレクトリ以外を検索しない。各シンボルは nvml.h の同一版の C ABI に限る。
        unsafe {
            let lib =
                Library(LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            macro_rules! symbol {
                ($name:literal,$ty:ty) => {
                    GetProcAddress(lib.0, PCSTR(concat!($name, "\0").as_ptr())).map(|f| {
                        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(f)
                    })
                };
            }
            let init = symbol!("nvmlInit_v2", Init)?;
            let shutdown = symbol!("nvmlShutdown", Init)?;
            let lookup = symbol!("nvmlDeviceGetHandleByPciBusId_v2", Lookup)?;
            let pci = symbol!("nvmlDeviceGetPciInfo_v3", Read<Pci>)?;
            if init() != 0 {
                return None;
            }
            Some(Self {
                shutdown,
                sensors: Sensors {
                    lookup,
                    pci,
                    name: symbol!("nvmlDeviceGetName", Name),
                    util: symbol!("nvmlDeviceGetUtilizationRates", Read<Util>),
                    memory: symbol!("nvmlDeviceGetMemoryInfo_v2", Read<Memory>),
                    power: symbol!("nvmlDeviceGetPowerUsage", Read<u32>),
                    fan: symbol!("nvmlDeviceGetFanSpeed", Read<u32>),
                    temp: symbol!("nvmlDeviceGetTemperature", Indexed),
                    clock: symbol!("nvmlDeviceGetClockInfo", Indexed),
                    pcie: symbol!("nvmlDeviceGetPcieThroughput", Indexed),
                },
                _library: lib,
            })
        }
    }
}

impl Sensors {
    fn fill(&self, adapter: &Adapter, s: &mut MetricSample) -> Option<()> {
        let pci = CString::new(adapter.pci.as_ref()?.as_str()).ok()?;
        let mut dev = std::ptr::null_mut();
        // SAFETY: PCI 文字列・出力領域は同期呼び出し中有効。成功したハンドルはこの周期内でのみ使う。
        unsafe {
            if (self.lookup)(pci.as_ptr().cast(), &mut dev) != 0 || dev.is_null() {
                return None;
            }
            let mut info = Pci::default();
            if (self.pci)(dev, &mut info) != 0 || info.id != (adapter.device << 16 | adapter.vendor)
            {
                return None;
            }
            let fields = &mut s.fields;
            // SAFETY: dev は照合済み。書き込み可能なバッファの実長を渡す。
            let mut buf = [0u8; 128];
            if self
                .name
                .is_some_and(|f| f(dev, buf.as_mut_ptr().cast(), buf.len() as u32) == 0)
                && let Some(end) = buf.iter().position(|&b| b == 0)
                && let Ok(name) = std::str::from_utf8(&buf[..end])
                && !name.trim().is_empty()
            {
                fields.insert("nvml_name".into(), Field::Text(name.into()));
            }
            let mut util = Util::default();
            if self.util.is_some_and(|f| f(dev, &mut util) == 0) {
                if util.gpu <= 100 {
                    fields.insert("utilization_pct".into(), Field::Float(util.gpu.into()));
                    fields.insert("nvml_gpu_pct".into(), Field::Float(util.gpu.into()));
                }
                if util.memory <= 100 {
                    fields.insert(
                        "memory_controller_pct".into(),
                        Field::Float(util.memory.into()),
                    );
                }
            }
            let mut memory = Memory {
                version: (2 << 24) | size_of::<Memory>() as u32,
                ..Default::default()
            };
            if self.memory.is_some_and(|f| f(dev, &mut memory) == 0)
                && memory.total > 0
                && memory.used <= memory.total
                && memory.reserved <= memory.total
                && memory.total <= i64::MAX as u64
            {
                fields.insert(
                    "nvml_reserved_bytes".into(),
                    Field::Integer(memory.reserved as i64),
                );
                for (kind, n) in [("used", memory.used), ("total", memory.total)] {
                    fields.insert(format!("nvml_{kind}_bytes"), Field::Integer(n as i64));
                    fields
                        .entry(format!("dedicated_{kind}_bytes"))
                        .or_insert(Field::Integer(n as i64));
                }
            }
            for (key, fun, scale) in [("power_w", self.power, 0.001), ("fan_pct", self.fan, 1.)] {
                let mut n = 0;
                if fun.is_some_and(|f| f(dev, &mut n) == 0) && n != u32::MAX {
                    fields.insert(key.into(), Field::Float(n as f64 * scale));
                }
            }
            for (key, fun, kind) in [
                ("temperature_c", self.temp, 0),
                ("graphics_mhz", self.clock, 0),
                ("memory_mhz", self.clock, 2),
                ("pcie_rx_kb_sec", self.pcie, 1),
                ("pcie_tx_kb_sec", self.pcie, 0),
            ] {
                let mut n = 0;
                if fun.is_some_and(|f| f(dev, kind, &mut n) == 0) && n != u32::MAX {
                    fields.insert(key.into(), Field::Integer(n.into()));
                }
            }
        }
        Some(())
    }
}
#[derive(Default)]
pub(super) struct Provider {
    api: Option<Api>,
    retry: Option<Instant>,
}
impl Provider {
    pub(super) fn fill(&mut self, a: &Adapter, s: &mut MetricSample) {
        if a.pci.is_none() {
            return;
        }
        if self.api.is_none() && self.retry.is_none_or(|t| Instant::now() >= t) {
            self.retry = Some(Instant::now() + Duration::from_secs(30));
            if std::env::var("VRMETRICS_DISABLE_NVML").as_deref() != Ok("1") {
                self.api = Api::load();
            }
        }
        if let Some(api) = &self.api {
            api.sensors.fill(a, s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    unsafe extern "C" fn lookup(_: *const u8, out: *mut Device) -> u32 {
        // SAFETY: テストの呼び出し側が有効な出力領域を渡す。ハンドルは参照しない。
        unsafe {
            *out = std::ptr::dangling_mut();
        }
        0
    }
    unsafe extern "C" fn pci(_: Device, out: *mut Pci) -> u32 {
        // SAFETY: テスト内の初期化済み構造体に対する書き込み。
        unsafe {
            (*out).id = 0x278310de;
        }
        0
    }
    unsafe extern "C" fn failed(_: Device, _: *mut u32) -> u32 {
        999
    }
    unsafe extern "C" fn stopped(_: Device, out: *mut u32) -> u32 {
        // SAFETY: 呼び出し元の u32 出力領域。
        unsafe {
            *out = 0;
        }
        0
    }
    #[test]
    fn mismatched_device_and_failed_sensor_keep_pdh() {
        let sensors = Sensors {
            lookup,
            pci,
            name: None,
            util: None,
            memory: None,
            power: Some(failed),
            fan: Some(stopped),
            clock: None,
            temp: None,
            pcie: None,
        };
        let mut a = Adapter {
            luid: 1,
            name: "test".into(),
            device: 123,
            vendor: 0x10de,
            subsystem: 0,
            pci: Some("0000:01:00.0".into()),
            total: 0,
        };
        let mut row = a.sample().unwrap();
        row.fields
            .insert("utilization_pct".into(), Field::Float(23.));
        assert!(sensors.fill(&a, &mut row).is_none());
        assert!(!row.fields.contains_key("fan_pct"));
        a.device = 0x2783;
        sensors.fill(&a, &mut row).unwrap();
        assert_eq!(row.fields["fan_pct"], Field::Float(0.));
        assert_eq!(row.fields["utilization_pct"], Field::Float(23.));
        assert!(!row.fields.contains_key("power_w"));
        assert!(!row.fields.contains_key("temperature_c"));
        assert!(!row.fields.contains_key("dedicated_total_bytes"));
    }
}
