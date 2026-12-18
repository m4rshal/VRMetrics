use std::{
    collections::BTreeMap,
    os::windows::io::{FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
};
use vrmetrics_core::MetricSample;
use windows_sys::Win32::{
    Foundation::INVALID_HANDLE_VALUE,
    Storage::FileSystem::*,
    System::{
        IO::DeviceIoControl,
        Ioctl::VOLUME_DISK_EXTENTS,
        WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    },
};

#[derive(Default, Clone, PartialEq)]
pub struct Drives(pub BTreeMap<char, Option<u32>>);

impl Drives {
    pub fn scan() -> Self {
        let mut map = BTreeMap::new();
        // SAFETY: ドライブ文字は A〜Z、各パスは呼び出し中有効な NUL 終端 UTF-16。
        unsafe {
            let mask = GetLogicalDrives();
            for (i, letter) in ('A'..='Z').enumerate() {
                if mask & (1 << i) == 0 {
                    continue;
                }
                let root = [letter as u16, 58, 92, 0];
                if matches!(GetDriveTypeW(root.as_ptr()), DRIVE_FIXED | DRIVE_REMOVABLE) {
                    map.insert(letter, physical_number(letter));
                }
            }
        }
        Self(map)
    }
    pub fn choices(&self) -> impl Iterator<Item = char> + '_ {
        self.0.keys().copied().filter(|c| *c != 'C')
    }
    pub fn number(&self, c: char) -> Option<u32> {
        self.0.get(&c).copied().flatten()
    }
    pub fn shared(&self, c: char) -> bool {
        self.number(c).is_some_and(|n| self.number('C') == Some(n))
    }
    pub fn row<'a>(&self, c: char, rows: &'a [MetricSample]) -> Option<&'a MetricSample> {
        let n = self.number(c)?;
        rows.iter().find(|s| disk_id(s) == Some(n))
    }
}

pub fn disk_id(s: &MetricSample) -> Option<u32> {
    s.tags.get("disk")?.split_whitespace().next()?.parse().ok()
}

fn physical_number(letter: char) -> Option<u32> {
    let path: Vec<u16> = format!(r"\\.\{letter}:")
        .encode_utf16()
        .chain([0])
        .collect();
    // SAFETY: アクセス権 0 で照会専用に開く。同期 I/O の出力は構造体のサイズに制限し、
    // ハンドルは成功した場合だけ所有する。複数 extent は物理 I/O を特定できないため省く。
    unsafe {
        let raw = CreateFileW(
            path.as_ptr(),
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            null(),
            OPEN_EXISTING,
            0,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return None;
        }
        let _volume = OwnedHandle::from_raw_handle(raw);
        let mut data = VOLUME_DISK_EXTENTS::default();
        let mut bytes = 0;
        let size = size_of::<VOLUME_DISK_EXTENTS>() as u32;
        let ok = DeviceIoControl(
            raw,
            IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS,
            null(),
            0,
            (&raw mut data).cast(),
            size,
            &mut bytes,
            null_mut(),
        );
        (ok != 0 && bytes >= size && data.NumberOfDiskExtents == 1)
            .then_some(data.Extents[0].DiskNumber)
    }
}

#[test]
fn partitions_and_reconnect() {
    let mut d = Drives([('C', Some(1)), ('D', Some(1)), ('G', Some(10))].into());
    let rows = [MetricSample {
        measurement: "disk".into(),
        tags: [("disk".into(), "10 E:".into())].into(),
        fields: Default::default(),
        timestamp_ns: 0,
    }];
    assert_eq!(d.choices().collect::<String>(), "DG");
    assert!(d.shared('D'));
    assert!(d.row('C', &rows).is_none());
    assert!(d.row('G', &rows).is_some());
    d.0.remove(&'G');
    assert!(d.row('G', &rows).is_none());
    d.0.insert('G', Some(10));
    assert!(d.row('G', &rows).is_some());
}

#[test]
#[ignore = "Windows 実機のマウント状態を表示"]
fn mounted() {
    eprintln!("{:?}", Drives::scan().0);
}
