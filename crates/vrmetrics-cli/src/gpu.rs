mod nvml;
mod resolver;
use crate::{Error, pdh::Query, row};
use std::collections::BTreeMap;
use vrmetrics_core::{Collector, Field, MetricSample};
use windows::{
    Wdk::Graphics::Direct3D::*,
    Win32::{Foundation::LUID, Graphics::Dxgi::*},
};

const NVIDIA: u32 = 0x10de;
const COUNTERS: &[(&str, &str)] = &[
    (
        "dedicated_used_bytes",
        r"\GPU Adapter Memory(*)\Dedicated Usage",
    ),
    ("shared_used_bytes", r"\GPU Adapter Memory(*)\Shared Usage"),
    ("engine", r"\GPU Engine(*)\Utilization Percentage"),
];

struct Adapter {
    luid: u64,
    name: String,
    vendor: u32,
    subsystem: u32,
    device: u32,
    pci: Option<String>,
    total: usize,
}
impl Adapter {
    fn key(&self) -> String {
        let location = self
            .pci
            .clone()
            .unwrap_or_else(|| format!("luid-{:016x}", self.luid));
        format!("{:04x}-{:04x}-{location}", self.vendor, self.device)
    }
    fn sample(&self) -> Result<MetricSample, Error> {
        let mut s = row("gpu")?;
        s.tags.insert("gpu".into(), self.key());
        s.tags.insert("luid".into(), format!("{:016x}", self.luid));
        if let Some(pci) = &self.pci {
            s.tags.insert("pci".into(), pci.clone());
        }
        s.fields
            .insert("name".into(), Field::Text(self.name.clone()));
        if self.total > 0
            && let Ok(n) = i64::try_from(self.total)
        {
            s.fields
                .insert("dedicated_total_bytes".into(), Field::Integer(n));
        }
        Ok(s)
    }
}
fn address(luid: LUID) -> Option<String> {
    let mut open = D3DKMT_OPENADAPTERFROMLUID {
        AdapterLuid: luid,
        ..Default::default()
    };
    let mut addr = D3DKMT_ADAPTERADDRESS::default();
    // SAFETY: LUID は DXGI 由来。問い合わせ種別と出力領域の型・サイズを一致させ、成功したハンドルは必ず閉じる。
    unsafe {
        D3DKMTOpenAdapterFromLuid(&mut open).ok().ok()?;
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: open.hAdapter,
            Type: KMTQAITYPE_ADAPTERADDRESS,
            pPrivateDriverData: (&raw mut addr).cast(),
            PrivateDriverDataSize: size_of_val(&addr) as u32,
        };
        let status = D3DKMTQueryAdapterInfo(&mut query);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER {
            hAdapter: open.hAdapter,
        });
        status.ok().ok()?;
    }
    if addr.BusNumber > 255 || addr.DeviceNumber > 31 || addr.FunctionNumber > 7 {
        return None;
    }
    Some(format!(
        "0000:{:02x}:{:02x}.{}",
        addr.BusNumber, addr.DeviceNumber, addr.FunctionNumber
    ))
}
fn enumerate() -> Result<(IDXGIFactory1, Vec<Adapter>), Error> {
    let mut adapters = Vec::new();
    // SAFETY: 同じ収集ワーカーで COM オブジェクトを所有。正常に取得できた記述子だけを参照する。
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        for i in 0..64 {
            let adapter = match factory.EnumAdapters1(i) {
                Ok(a) => a,
                Err(e) if e.code() == DXGI_ERROR_NOT_FOUND => break,
                Err(_) => continue,
            };
            let Ok(desc) = adapter.GetDesc1() else {
                continue;
            };
            if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
                continue;
            }
            let id = desc.AdapterLuid;
            let len = desc
                .Description
                .iter()
                .position(|v| *v == 0)
                .unwrap_or(desc.Description.len());
            adapters.push(Adapter {
                luid: ((id.HighPart as u32 as u64) << 32) | id.LowPart as u64,
                name: String::from_utf16_lossy(&desc.Description[..len]),
                vendor: desc.VendorId,
                subsystem: desc.SubSysId,
                device: desc.DeviceId,
                pci: address(id),
                total: desc.DedicatedVideoMemory,
            });
        }
        // 同じ BDF が複数の LUID に対応する場合、別 GPU の値を混ぜない。
        let mut counts = BTreeMap::new();
        for a in &adapters {
            if let Some(pci) = a.pci.clone() {
                *counts.entry(pci).or_insert(0) += 1;
            }
        }
        for a in &mut adapters {
            if a.pci.as_ref().is_some_and(|p| counts[p] > 1) {
                a.pci = None;
            }
        }
        Ok((factory, adapters))
    }
}

fn instance(s: &str) -> Option<(u64, &str)> {
    let (_, tail) = s.split_once("luid_0x")?;
    let (hi, tail) = tail.split_once("_0x")?;
    let (lo, phys) = tail.split_once("_phys_")?;
    let high = u32::from_str_radix(hi, 16).ok()?;
    let low = u32::from_str_radix(lo, 16).ok()?;
    Some((((high as u64) << 32) | low as u64, phys))
}

#[derive(Default)]
struct Common {
    bytes: BTreeMap<&'static str, i64>,
    engines: BTreeMap<(u32, u32), f64>,
}
impl Common {
    fn add(&mut self, key: &'static str, tail: &str, n: f64) {
        if !n.is_finite() || n < 0. {
            return;
        }
        if key == "engine" {
            let Some((phys, rest)) = tail.split_once("_eng_") else {
                return;
            };
            let Some((engine, _)) = rest.split_once("_engtype_") else {
                return;
            };
            if let (Ok(p), Ok(e)) = (phys.parse(), engine.parse()) {
                *self.engines.entry((p, e)).or_default() += n;
            }
        } else if tail.parse::<u32>().is_ok() && n < i64::MAX as f64 {
            let entry = self.bytes.entry(key).or_default();
            *entry = entry.saturating_add(n as i64);
        }
    }
    fn apply(&self, s: &mut MetricSample) {
        for (&k, &v) in &self.bytes {
            s.fields.insert(k.into(), Field::Integer(v));
        }
        if let Some(n) = self.engines.values().copied().reduce(f64::max) {
            s.fields
                .insert("engine_peak_pct".into(), Field::Float(n.min(100.)));
            s.fields
                .insert("utilization_pct".into(), Field::Float(n.min(100.)));
        }
    }
}
#[derive(Default)]
pub struct Gpu {
    devices: Option<(IDXGIFactory1, Vec<Adapter>)>,
    query: Option<Query>,
    nvidia: nvml::Provider,
}
impl Gpu {
    fn common(&mut self) -> Result<BTreeMap<u64, Common>, Error> {
        let warm = self.query.is_some();
        if !warm {
            self.query = Some(Query::new()?);
        }
        let q = self.query.as_mut().unwrap();
        q.sample(COUNTERS)?;
        let mut map = BTreeMap::<u64, Common>::new();
        for &(key, _) in COUNTERS {
            if !warm && key == "engine" {
                continue;
            }
            for (name, n) in q.read(key) {
                if let Some((id, tail)) = instance(&name) {
                    map.entry(id).or_default().add(key, tail, n);
                }
            }
        }
        Ok(map)
    }
}
impl Collector for Gpu {
    fn name(&self) -> &str {
        "gpu"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        // SAFETY: ワーカーが保持する DXGI ファクトリーの有効性のみを照会する。
        if self
            .devices
            .as_ref()
            .is_none_or(|(f, a)| a.is_empty() || unsafe { !f.IsCurrent().as_bool() })
        {
            self.devices = Some(enumerate()?);
            self.nvidia = nvml::Provider::default();
        }
        let common = self.common().unwrap_or_else(|_| {
            self.query = None;
            BTreeMap::new()
        });
        let mut rows = Vec::new();
        for adapter in &self.devices.as_ref().unwrap().1 {
            let mut sample = adapter.sample()?;
            if let Some(c) = common.get(&adapter.luid) {
                c.apply(&mut sample);
            }
            if adapter.vendor == NVIDIA {
                self.nvidia.fill(adapter, &mut sample);
            }
            adapter.resolve_model(&mut sample);
            rows.push(sample);
        }
        Ok(rows)
    }
}
#[test]
fn engine_totals_are_per_luid_and_physical_engine() {
    assert_eq!(
        instance("pid_8_luid_0xfffffffe_0x00000013_phys_1_eng_2_engtype_3D"),
        Some((0xfffffffe00000013, "1_eng_2_engtype_3D"))
    );
    assert_eq!(instance("invalid"), None);
    let mut c = Common::default();
    c.add("engine", "0_eng_1_engtype_3D", 32.);
    c.add("engine", "0_eng_1_engtype_3D", 17.);
    c.add("engine", "1_eng_1_engtype_3D", 39.);
    c.add("engine", "0_eng_2_engtype_Copy", f64::NAN);
    c.add("shared_used_bytes", "0", 0.);
    let mut s = row("gpu").unwrap();
    c.apply(&mut s);
    assert_eq!(s.fields["utilization_pct"], Field::Float(49.));
    assert_eq!(s.fields["shared_used_bytes"], Field::Integer(0));
    assert!(!s.fields.contains_key("temperature_c"));
}
