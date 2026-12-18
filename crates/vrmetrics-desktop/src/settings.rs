use std::{io, os::windows::ffi::OsStrExt, ptr::null_mut};
use windows_sys::Win32::{Foundation::*, System::Registry::*};

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const PREFS: &str = r"Software\VRMetrics";
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
fn key(path: &str) -> Vec<u16> {
    #[cfg(debug_assertions)]
    if let Some(id) = std::env::var("VRMETRICS_TEST_ID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
    {
        return wide(&format!(r"Software\VRMetrics\Tests\{id}\{path}"));
    }
    wide(path)
}

fn read(path: &str, name: &str) -> io::Result<Option<Vec<u16>>> {
    let mut buf = vec![0u16; 32768];
    let mut size = (buf.len() * 2) as u32;
    // SAFETY: 両文字列は NUL 終端。バッファのサイズはバイト数で渡す。
    let code = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            key(path).as_ptr(),
            wide(name).as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr().cast(),
            &mut size,
        )
    };
    match code {
        ERROR_FILE_NOT_FOUND => Ok(None),
        ERROR_SUCCESS => {
            buf.truncate(size as usize / 2);
            Ok(Some(buf))
        }
        _ => Err(io::Error::from_raw_os_error(code as i32)),
    }
}

fn write(path: &str, name: &str, value: Option<&[u16]>) -> io::Result<()> {
    // SAFETY: REG_SZ は終端込みで渡し、削除は当該ユーザーの指定した値だけに限定。
    let code = unsafe {
        if let Some(v) = value {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key(path).as_ptr(),
                wide(name).as_ptr(),
                REG_SZ,
                v.as_ptr().cast(),
                size_of_val(v) as u32,
            )
        } else {
            RegDeleteKeyValueW(HKEY_CURRENT_USER, key(path).as_ptr(), wide(name).as_ptr())
        }
    };
    if code == ERROR_SUCCESS || (value.is_none() && code == ERROR_FILE_NOT_FOUND) {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32))
    }
}
fn parse_drive(v: &[u16]) -> Option<char> {
    match v {
        [n, 0] => char::from_u32(*n as u32).filter(|c| c.is_ascii_uppercase() && *c != 'C'),
        _ => None,
    }
}
pub fn secondary() -> io::Result<Option<char>> {
    Ok(read(PREFS, "Secondary")?.as_deref().and_then(parse_drive))
}
pub fn select(c: Option<char>) -> io::Result<()> {
    if c.is_some_and(|c| !c.is_ascii_uppercase() || c == 'C') {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    write(
        PREFS,
        "Secondary",
        c.map(|c| wide(&c.to_string())).as_deref(),
    )
}
pub fn gpu() -> io::Result<Option<String>> {
    Ok(read(PREFS, "Gpu")?
        .and_then(|v| String::from_utf16(v.strip_suffix(&[0])?).ok())
        .filter(|id| !id.is_empty() && !id.contains("-luid-")))
}
pub fn select_gpu(id: Option<&str>) -> io::Result<()> {
    write(
        PREFS,
        "Gpu",
        id.filter(|id| !id.contains("-luid-")).map(wide).as_deref(),
    )
}
fn command() -> io::Result<Vec<u16>> {
    let path = std::env::current_exe()?;
    let v: Vec<_> = [34]
        .into_iter()
        .chain(path.as_os_str().encode_wide())
        .chain(wide("\" --login"))
        .collect();
    if v.len() > 260 {
        return Err(io::Error::other("Login command too long"));
    }
    Ok(v)
}
pub fn login() -> io::Result<bool> {
    Ok(read(RUN, "VRMetrics")?.is_some())
}
pub fn set_login(enable: bool) -> io::Result<()> {
    if enable {
        write(RUN, "VRMetrics", Some(&command()?))
    } else {
        write(RUN, "VRMetrics", None)
    }
}

#[test]
fn validate_drive() {
    assert_eq!(parse_drive(&wide("D")), Some('D'));
    for s in ["C", "d", "XX", ""] {
        assert_eq!(parse_drive(&wide(s)), None);
    }
}
#[cfg(debug_assertions)]
#[test]
#[ignore = "隔離したテスト用レジストリが必要"]
fn round_trip() {
    assert!(
        std::env::var("VRMETRICS_TEST_ID")
            .unwrap()
            .parse::<u32>()
            .is_ok()
    );
    assert_eq!(secondary().unwrap(), None);
    select(Some('D')).unwrap();
    assert_eq!(secondary().unwrap(), Some('D'));
    select(None).unwrap();
    assert_eq!(secondary().unwrap(), None);
    select_gpu(Some("10de-2783-0000:06:00.0")).unwrap();
    assert_eq!(gpu().unwrap().as_deref(), Some("10de-2783-0000:06:00.0"));
    select_gpu(Some("10de-2783-luid-0000000000000001")).unwrap();
    assert_eq!(gpu().unwrap(), None);
    select_gpu(None).unwrap();
    assert_eq!(gpu().unwrap(), None);
    set_login(true).unwrap();
    assert_eq!(read(RUN, "VRMetrics").unwrap(), Some(command().unwrap()));
    set_login(false).unwrap();
    assert!(!login().unwrap());
}
