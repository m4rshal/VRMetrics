use super::{Adapter, Field, MetricSample};

static MODELS: &[(u64, &str)] = include!("models.in");

fn lookup(key: u64) -> Option<&'static str> {
    MODELS
        .binary_search_by_key(&key, |row| row.0)
        .ok()
        .map(|i| MODELS[i].1)
}

fn short_name(name: &str) -> String {
    let name = name.trim();
    let name = name
        .strip_prefix("NVIDIA ")
        .or_else(|| name.strip_prefix("AMD "))
        .unwrap_or(name);
    let name = name.strip_prefix("GeForce ").unwrap_or(name);
    let name = if name.starts_with("Radeon RX ") {
        &name[7..]
    } else {
        name
    };
    name.replace("Laptop GPU", "Laptop")
}

impl Adapter {
    pub(super) fn resolve_model(&self, s: &mut MetricSample) {
        // DXGI SubSysId は下位16ビットがメーカー、上位16ビットが製品。
        let sv = self.subsystem & 0xffff;
        let sd = self.subsystem >> 16;
        for (key, value) in [
            ("vendor_id", self.vendor),
            ("device_id", self.device),
            ("subsystem_vendor_id", sv),
            ("subsystem_device_id", sd),
        ] {
            if value <= 0xffff && (self.subsystem != 0 || !key.starts_with("subsystem")) {
                s.tags.insert(key.into(), format!("{value:04x}"));
            }
        }
        let base = (self.vendor <= 0xffff && self.device <= 0xffff)
            .then_some((u64::from(self.vendor) << 48) | (u64::from(self.device) << 32));
        let nvml = match s.fields.get("nvml_name") {
            Some(Field::Text(n)) if !n.trim().is_empty() => Some(n.as_str()),
            _ => None,
        };
        let dxgi = (!self.name.trim().is_empty()).then_some(self.name.as_str());
        let (source, model) = base
            .and_then(|key| {
                let full = key | u64::from(self.subsystem.rotate_left(16));
                (sv != 0)
                    .then(|| lookup(full))
                    .flatten()
                    .map(|n| ("pci_subsystem", n))
                    .or_else(|| lookup(key).map(|n| ("pci_device", n)))
            })
            .or_else(|| nvml.map(|n| ("nvml", n)))
            .or_else(|| dxgi.map(|n| ("dxgi", n)))
            .unwrap_or(("unknown", "Unknown"));
        let display = short_name(model);
        let model = model.trim().to_owned();
        if let Some(raw) = nvml.or(dxgi) {
            s.fields.insert("raw_name".into(), Field::Text(raw.into()));
        }
        s.fields.insert("model".into(), Field::Text(model));
        s.fields.insert("display_name".into(), Field::Text(display));
        s.fields
            .insert("name_source".into(), Field::Text(source.into()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn card(device: u32, subsystem: u32) -> Adapter {
        Adapter {
            vendor: 0x10de,
            device,
            subsystem,
            pci: Some("0000:06:00.0".into()),
            luid: 1,
            name: "DXGI GPU".into(),
            total: 0,
        }
    }
    fn resolve(a: &Adapter, nvml: &str) -> MetricSample {
        let mut s = a.sample().unwrap();
        s.fields
            .insert("nvml_name".into(), Field::Text(nvml.into()));
        a.resolve_model(&mut s);
        s
    }
    #[test]
    fn sorted_unique_keys() {
        assert!(MODELS.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(
            MODELS
                .iter()
                .all(|(k, _)| matches!(k >> 48, 0x10de | 0x1002))
        );
    }
    #[test]
    fn subsystem_precedes_device() {
        let mut a = card(0x2484, 0x14ae_10de);
        let s = resolve(&a, "Other");
        assert_eq!(s.tags["subsystem_vendor_id"], "10de");
        assert_eq!(s.tags["subsystem_device_id"], "14ae");
        assert_eq!(
            s.fields["display_name"],
            Field::Text("RTX 3070 16GB".into())
        );
        assert_eq!(s.fields["name_source"], Field::Text("pci_subsystem".into()));
        a.subsystem = 0x10de_14ae;
        let s = resolve(&a, "Other");
        assert_eq!(s.fields["display_name"], Field::Text("RTX 3070".into()));
        assert_eq!(s.fields["name_source"], Field::Text("pci_device".into()));
        a.vendor = 0x1002;
        a.device = 0x744c;
        a.subsystem = 0x471e_1da2;
        assert_eq!(
            resolve(&a, "").fields["display_name"],
            Field::Text("RX 7900 XTX".into())
        );
        a.subsystem = 0;
        assert_eq!(
            resolve(&a, "").fields["name_source"],
            Field::Text("dxgi".into())
        );
    }
    #[test]
    fn unknown_pci_falls_back_in_order() {
        let mut a = card(0xffff, 0);
        let raw = " NVIDIA GeForce RTX Future ";
        let s = resolve(&a, raw);
        assert_eq!(s.fields["raw_name"], Field::Text(raw.into()));
        assert_eq!(s.fields["name_source"], Field::Text("nvml".into()));
        assert_eq!(s.fields["display_name"], Field::Text("RTX Future".into()));
        assert_eq!(
            resolve(&a, "  ").fields["display_name"],
            Field::Text(a.name.clone())
        );
        a.name.clear();
        let s = resolve(&a, "");
        assert_eq!(s.fields["display_name"], Field::Text("Unknown".into()));
        assert!(!s.fields.contains_key("raw_name"));
        assert_eq!(s.tags["gpu"], a.key());
    }
    #[test]
    fn identical_models_keep_distinct_slots() {
        let mut a = card(0x2783, 0);
        let first = resolve(&a, "");
        a.luid = 2;
        assert_eq!(first.tags["gpu"], a.key());
        a.pci = Some("0000:07:00.0".into());
        let second = resolve(&a, "");
        assert_eq!(
            first.fields["display_name"],
            Field::Text("RTX 4070 SUPER".into())
        );
        assert_eq!(first.fields["model"], second.fields["model"]);
        assert_ne!(first.tags["gpu"], second.tags["gpu"]);
    }
}
