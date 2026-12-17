use crate::{Error, row};
use std::{collections::BTreeMap, time::Instant};
use vrmetrics_core::{Collector, Field, MetricSample};
use windows::Win32::NetworkManagement::IpHelper::*;

#[derive(Default)]
pub struct Network {
    previous: Option<(Instant, Table)>,
}
type Table = BTreeMap<u64, Interface>;
struct Interface {
    name: String,
    counters: [u64; 6],
}
fn table() -> Result<Table, Error> {
    let mut table = std::ptr::null_mut();
    let mut result = Table::new();
    // SAFETY: 成功時 OS が NumEntries 件分を確保。値をコピーしてから一度だけ解放する。
    unsafe {
        GetIfTable2(&mut table).ok()?;
        if table.is_null() {
            return Err("empty interface table".into());
        }
        let rows = std::slice::from_raw_parts(
            std::ptr::addr_of!((*table).Table).cast::<MIB_IF_ROW2>(),
            (*table).NumEntries as usize,
        );
        for r in rows {
            // netioapi.h の FilterInterface。WFP 等の中間層は同一通信を再計上する。
            const FILTER_INTERFACE: u8 = 1 << 1;
            if r.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE != 0 {
                continue;
            }
            let len = r
                .Alias
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(r.Alias.len());
            let name = String::from_utf16_lossy(&r.Alias[..len]);
            result.insert(
                r.InterfaceLuid.Value,
                Interface {
                    name,
                    counters: [
                        r.InOctets,
                        r.OutOctets,
                        r.InUcastPkts,
                        r.InNUcastPkts,
                        r.OutUcastPkts,
                        r.OutNUcastPkts,
                    ],
                },
            );
        }
        FreeMibTable(table.cast());
    }
    Ok(result)
}
impl Network {
    fn update(&mut self, now: Instant, current: Table) -> Result<Vec<MetricSample>, Error> {
        let old = self.previous.replace((now, current));
        let Some((at, before)) = old else {
            return Ok(vec![]);
        };
        let elapsed = now.duration_since(at).as_secs_f64();
        if elapsed <= 0. {
            return Ok(vec![]);
        }
        let mut out = vec![];
        for (&id, item) in &self.previous.as_ref().unwrap().1 {
            let Some(prev) = before.get(&id) else {
                continue;
            };
            let delta = |i: usize| item.counters[i].checked_sub(prev.counters[i]);
            let packets = |i: usize| delta(i)?.checked_add(delta(i + 1)?);
            let mut s = row("network")?;
            s.tags.insert("interface".into(), id.to_string());
            s.tags.insert("alias".into(), item.name.clone());
            for (key, v) in [
                ("rx_bytes_sec", delta(0)),
                ("tx_bytes_sec", delta(1)),
                ("rx_packets_sec", packets(2)),
                ("tx_packets_sec", packets(4)),
            ] {
                if let Some(n) = v {
                    s.fields
                        .insert(key.into(), Field::Float(n as f64 / elapsed));
                }
            }
            out.push(s);
        }
        Ok(out)
    }
}
impl Collector for Network {
    fn name(&self) -> &str {
        "network"
    }
    fn collect(&mut self) -> Result<Vec<MetricSample>, Error> {
        match table() {
            Ok(t) => self.update(Instant::now(), t),
            Err(e) => {
                self.previous = None;
                Err(e)
            }
        }
    }
}
#[test]
fn attach_reset_and_detach() {
    let mut nic = Network::default();
    let mut at = Instant::now();
    let mut step = |entries: Vec<(u64, [u64; 6])>| {
        at += std::time::Duration::from_secs(2);
        nic.update(
            at,
            entries
                .into_iter()
                .map(|(id, counters)| {
                    (
                        id,
                        Interface {
                            name: "nic".into(),
                            counters,
                        },
                    )
                })
                .collect(),
        )
        .unwrap()
    };
    assert!(step(vec![(1, [10; 6])]).is_empty());
    let rows = step(vec![(1, [5, 14, 13, 11, 10, 10]), (2, [0; 6])]);
    assert_eq!(rows.len(), 1);
    assert!(!rows[0].fields.contains_key("rx_bytes_sec"));
    assert_eq!(rows[0].fields["tx_bytes_sec"], Field::Float(2.));
    assert_eq!(rows[0].fields["rx_packets_sec"], Field::Float(2.));
    assert_eq!(rows[0].fields["tx_packets_sec"], Field::Float(0.));
    assert!(step(vec![]).is_empty());
    assert!(step(vec![(1, [100; 6])]).is_empty());
}
