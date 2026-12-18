use super::Snapshot;
use std::{
    io,
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    ptr::{null, null_mut},
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::*,
    Security::{Authorization::*, *},
    Storage::FileSystem::*,
    System::{Pipes::*, Threading::*},
};

const MAX: usize = 256 * 1024;
const HEADER: &[u8; 5] = b"VRMS\x01";
fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid snapshot frame")
}
fn encode(snapshot: &Snapshot) -> io::Result<Vec<u8>> {
    let mut frame = HEADER.to_vec();
    serde_json::to_writer(&mut frame, snapshot)?;
    if frame.len() > MAX {
        return Err(invalid());
    }
    Ok(frame)
}
fn decode(frame: &[u8]) -> io::Result<Snapshot> {
    if frame.len() > MAX {
        return Err(invalid());
    }
    Ok(serde_json::from_slice(
        frame.strip_prefix(HEADER).ok_or_else(invalid)?,
    )?)
}
fn check(ok: i32) -> io::Result<()> {
    if ok == 0 {
        Err(io::Error::last_os_error())
    } else {
        Ok(())
    }
}
struct Local(*mut std::ffi::c_void);
impl Drop for Local {
    fn drop(&mut self) {
        // SAFETY: 各 API が LocalAlloc で返した領域を一度だけ解放する。
        unsafe {
            LocalFree(self.0);
        }
    }
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn current_sid() -> io::Result<String> {
    // SAFETY: 成功時のみハンドルを所有。TOKEN_USER と最大 SID を格納できる
    // 整列済み領域を確保し、バッファが有効な間に SID を文字列にコピーする。
    unsafe {
        let mut raw = null_mut();
        check(OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut raw))?;
        let token = OwnedHandle::from_raw_handle(raw);
        let mut data = [0usize; 32];
        let mut len = 0;
        check(GetTokenInformation(
            token.as_raw_handle(),
            TokenUser,
            data.as_mut_ptr().cast(),
            size_of_val(&data) as u32,
            &mut len,
        ))?;
        sid_string((*data.as_ptr().cast::<TOKEN_USER>()).User.Sid)
    }
}
unsafe fn sid_string(sid: PSID) -> io::Result<String> {
    let mut p = null_mut();
    // SAFETY: 呼び出し元は有効な SID を保持する。変換結果は終端付き UTF-16。
    unsafe {
        check(ConvertSidToStringSidW(sid, &mut p))?;
        let _allocation = Local(p.cast());
        let mut n = 0;
        while *p.add(n) != 0 {
            n += 1;
        }
        String::from_utf16(std::slice::from_raw_parts(p, n)).map_err(|_| invalid())
    }
}
pub fn test_id() -> Option<u32> {
    // Debug の実機試験だけを既存の Release プロセスから分離する。
    if !cfg!(debug_assertions) {
        return None;
    }
    std::env::var("VRMETRICS_TEST_ID")
        .ok()
        .and_then(|s| s.parse::<u32>().ok())
}
fn path(sid: &str, role: &str, id: Option<u32>) -> Vec<u16> {
    if let Some(id) = id {
        return wide(&format!(r"\\.\pipe\VRMetrics-{role}-{sid}-test-{id}"));
    }
    wide(&format!(r"\\.\pipe\VRMetrics-{role}-{sid}"))
}

/// GUI 専用の名前をプロセス寿命中だけ占有する。収集用パイプとは別。
pub fn desktop_guard() -> io::Result<OwnedHandle> {
    Ok(Server::bind_role("desktop")?.handle)
}
pub struct Server {
    handle: OwnedHandle,
    sent: Option<Instant>,
}
impl Server {
    pub fn bind() -> io::Result<Self> {
        Self::bind_role("collector")
    }
    fn bind_role(role: &str) -> io::Result<Self> {
        let sid = current_sid()?;
        let sddl = wide(&format!("O:{sid}D:P(A;;GA;;;{sid})"));
        let mut sd = null_mut();
        // SAFETY: 名前と保護 DACL は生成呼び出し中有効。継承は無効。
        unsafe {
            check(ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                SDDL_REVISION_1,
                &mut sd,
                null_mut(),
            ))?;
            let _allocation = Local(sd);
            let sa = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: sd,
                bInheritHandle: 0,
            };
            let raw = CreateNamedPipeW(
                path(&sid, role, test_id()).as_ptr(),
                (if role == "stop" {
                    PIPE_ACCESS_DUPLEX
                } else {
                    PIPE_ACCESS_OUTBOUND
                }) | FILE_FLAG_FIRST_PIPE_INSTANCE,
                PIPE_TYPE_MESSAGE
                    | PIPE_READMODE_MESSAGE
                    | PIPE_NOWAIT
                    | PIPE_REJECT_REMOTE_CLIENTS,
                1,
                MAX as u32,
                if role == "stop" { 16 } else { 0 },
                0,
                &sa,
            );
            if raw == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            Ok(Self {
                handle: OwnedHandle::from_raw_handle(raw),
                sent: None,
            })
        }
    }
    pub fn poll(&mut self, snapshot: &Snapshot) -> io::Result<()> {
        let h = self.handle.as_raw_handle();
        // SAFETY: 単一スレッドが非重複 I/O を行い、書き込み中は frame を保持する。
        unsafe {
            if let Some(at) = self.sent {
                if at.elapsed() >= Duration::from_millis(350) {
                    DisconnectNamedPipe(h);
                    self.sent = None;
                }
                return Ok(());
            }
            if ConnectNamedPipe(h, null_mut()) != 0 {
                return Ok(());
            }
            match GetLastError() {
                ERROR_PIPE_LISTENING => return Ok(()),
                ERROR_NO_DATA | ERROR_BROKEN_PIPE => {
                    DisconnectNamedPipe(h);
                    return Ok(());
                }
                ERROR_PIPE_CONNECTED => {}
                code => return Err(io::Error::from_raw_os_error(code as i32)),
            }
            let Ok(frame) = encode(snapshot) else {
                DisconnectNamedPipe(h);
                return Ok(());
            };
            let mut written = 0;
            if WriteFile(
                h,
                frame.as_ptr(),
                frame.len() as u32,
                &mut written,
                null_mut(),
            ) == 0
                || written as usize != frame.len()
            {
                DisconnectNamedPipe(h);
            } else {
                self.sent = Some(Instant::now());
            }
        }
        Ok(())
    }
}
/// 読み取り専用の Snapshot パイプとは別の同一 SID 用制御口。
#[derive(Debug, PartialEq)]
pub enum Control {
    Stop,
    ClearHistory,
}

pub struct StopListener(Server);
impl StopListener {
    pub fn bind() -> io::Result<Self> {
        Server::bind_role("stop").map(Self)
    }
    pub fn requested(&mut self) -> Option<Control> {
        let h = self.0.handle.as_raw_handle();
        // SAFETY: 所有中の非ブロッキングパイプに対し固定長の同期読み取りだけを行う。
        unsafe {
            if self.0.sent.is_none() {
                if ConnectNamedPipe(h, null_mut()) == 0 {
                    match GetLastError() {
                        ERROR_PIPE_CONNECTED => (),
                        ERROR_PIPE_LISTENING => return None,
                        _ => {
                            DisconnectNamedPipe(h);
                            return None;
                        }
                    }
                }
                self.0.sent = Some(Instant::now());
            }
            let mut data = [0; 4];
            let mut n = 0;
            let ok = ReadFile(h, data.as_mut_ptr(), 4, &mut n, null_mut());
            if ok == 0
                && GetLastError() == ERROR_NO_DATA
                && self
                    .0
                    .sent
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(500))
            {
                return None;
            }
            DisconnectNamedPipe(h);
            self.0.sent = None;
            match (ok != 0 && n == 4, &data) {
                (true, b"STOP") => Some(Control::Stop),
                (true, b"CLRH") => Some(Control::ClearHistory),
                _ => None,
            }
        }
    }
}

/// 接続先のプロセスだけを待機する。強制終了は行わない。
pub fn stop_collector() -> io::Result<()> {
    send_control(test_id(), Control::Stop)
}
#[cfg(debug_assertions)]
pub fn stop_test_collector(id: u32) -> io::Result<()> {
    send_control(Some(id), Control::Stop)
}
pub fn clear_history() -> io::Result<()> {
    send_control(test_id(), Control::ClearHistory)
}
fn send_control(id: Option<u32>, command: Control) -> io::Result<()> {
    let sid = current_sid()?;
    let start = Instant::now();
    let snapshot = loop {
        match open_snapshot(id) {
            Ok(h) => break h,
            Err(e)
                if e.raw_os_error() == Some(ERROR_PIPE_BUSY as i32)
                    && start.elapsed() < Duration::from_secs(2) =>
            {
                std::thread::sleep(Duration::from_millis(50))
            }
            Err(e) => return Err(e),
        }
    };
    let target = server_pid(&snapshot)?;
    // SAFETY: ローカルパイプのみ。成功したハンドルを個別に所有し、同期書き込み中はデータを保持する。
    unsafe {
        let raw = CreateFileW(
            path(&sid, "stop", id).as_ptr(),
            FILE_WRITE_DATA | GENERIC_READ,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        let pipe = OwnedHandle::from_raw_handle(raw);
        verify_owner(&pipe, &sid)?;
        let pid = server_pid(&pipe)?;
        if pid != target {
            return Err(io::Error::other("Collector and stop pipe owners differ"));
        }
        if command == Control::ClearHistory {
            let mut n = 0;
            check(WriteFile(raw, b"CLRH".as_ptr(), 4, &mut n, null_mut()))?;
            return if n == 4 {
                Ok(())
            } else {
                Err(io::ErrorKind::WriteZero.into())
            };
        }
        eprintln!("Stopping Collector PID {pid}");
        let process = OpenProcess(PROCESS_SYNCHRONIZE, 0, pid);
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        let process = OwnedHandle::from_raw_handle(process);
        let mut n = 0;
        check(WriteFile(raw, b"STOP".as_ptr(), 4, &mut n, null_mut()))?;
        if n != 4 {
            return Err(io::ErrorKind::WriteZero.into());
        }
        drop(snapshot);
        match WaitForSingleObject(process.as_raw_handle(), 5000) {
            WAIT_OBJECT_0 => {}
            WAIT_TIMEOUT => {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    "Collector did not exit",
                ));
            }
            _ => return Err(io::Error::last_os_error()),
        }
        drop(pipe);
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    for role in ["collector", "stop"] {
        let name = path(&sid, role, id);
        loop {
            // SAFETY: name は終端付き UTF-16。接続や新しいインスタンスの作成はしない。
            if unsafe { WaitNamedPipeW(name.as_ptr(), 1) } == 0 {
                let err = io::Error::last_os_error();
                match err.raw_os_error().map(|code| code as u32) {
                    Some(ERROR_FILE_NOT_FOUND) => break,
                    Some(ERROR_SEM_TIMEOUT | ERROR_PIPE_BUSY) => {}
                    _ => return Err(err),
                }
            }
            if Instant::now() >= deadline {
                return Err(io::Error::new(
                    io::ErrorKind::TimedOut,
                    format!("{role} pipe still occupied"),
                ));
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    Ok(())
}

fn verify_owner(h: &OwnedHandle, sid: &str) -> io::Result<()> {
    let mut owner = null_mut();
    let mut sd = null_mut();
    // SAFETY: 所有者 SID は sd の解放前だけ参照する。
    unsafe {
        let status = GetSecurityInfo(
            h.as_raw_handle(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            null_mut(),
            null_mut(),
            null_mut(),
            &mut sd,
        );
        if status != 0 {
            return Err(io::Error::from_raw_os_error(status as i32));
        }
        let _allocation = Local(sd);
        if owner.is_null() || sid_string(owner)? != sid {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
    }
    Ok(())
}
/// 1回だけ受信し、失敗時の再接続は次回の呼び出しに委ねる。
pub fn read_snapshot() -> io::Result<Snapshot> {
    read_from(test_id())
}
#[cfg(debug_assertions)]
pub fn read_test_snapshot(id: u32) -> io::Result<Snapshot> {
    read_from(Some(id))
}
fn open_snapshot(id: Option<u32>) -> io::Result<OwnedHandle> {
    let role = "collector";
    let sid = current_sid()?;
    // SAFETY: ローカル固定パス、偽装不可、読み取り専用。成功時のみ所有する。
    let handle = unsafe {
        let raw = CreateFileW(
            path(&sid, role, id).as_ptr(),
            GENERIC_READ,
            0,
            null(),
            OPEN_EXISTING,
            SECURITY_SQOS_PRESENT | SECURITY_ANONYMOUS,
            null_mut(),
        );
        if raw == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        OwnedHandle::from_raw_handle(raw)
    };
    verify_owner(&handle, &sid)?;
    Ok(handle)
}

fn server_pid(handle: &OwnedHandle) -> io::Result<u32> {
    let mut pid = 0;
    // SAFETY: 呼び出し中は接続ハンドルと出力先を保持する。
    unsafe {
        check(GetNamedPipeServerProcessId(
            handle.as_raw_handle(),
            &mut pid,
        ))?;
    }
    Ok(pid)
}

fn read_from(id: Option<u32>) -> io::Result<Snapshot> {
    read_with_pid(id).map(|(_, s)| s)
}

/// 検証済みの同一接続からサーバー PID と Snapshot を取得する。
pub fn read_collector() -> io::Result<(u32, Snapshot)> {
    read_with_pid(test_id())
}
fn read_with_pid(id: Option<u32>) -> io::Result<(u32, Snapshot)> {
    let handle = open_snapshot(id)?;
    let pid = server_pid(&handle)?;
    let h = handle.as_raw_handle();
    let start = Instant::now();
    loop {
        let mut available = 0;
        // SAFETY: 読み手は1つ。受信領域は確認したバイト数に制限する。
        unsafe {
            check(PeekNamedPipe(
                h,
                null_mut(),
                0,
                null_mut(),
                &mut available,
                null_mut(),
            ))?;
            if available as usize > MAX {
                return Err(invalid());
            }
            if available > 0 {
                let mut frame = vec![0; available as usize];
                let mut read = 0;
                check(ReadFile(
                    h,
                    frame.as_mut_ptr(),
                    available,
                    &mut read,
                    null_mut(),
                ))?;
                if read != available {
                    return Err(invalid());
                }
                return Ok((pid, decode(&frame)?));
            }
        }
        if start.elapsed() > Duration::from_millis(500) {
            return Err(io::ErrorKind::TimedOut.into());
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn acl_contains_only_current_user() {
        let server = Server::bind_role(&format!("test-{}", std::process::id())).unwrap();
        let mut sd = null_mut();
        let mut acl = null_mut();
        let mut ace = null_mut();
        // SAFETY: セキュリティ記述子を保持したまま OS が返した DACL の唯一の ACE を調べる。
        unsafe {
            assert_eq!(
                GetSecurityInfo(
                    server.handle.as_raw_handle(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    &mut acl,
                    null_mut(),
                    &mut sd
                ),
                0
            );
            let _allocation = Local(sd);
            assert!(!acl.is_null());
            assert_eq!((*acl).AceCount, 1);
            check(GetAce(acl, 0, &mut ace)).unwrap();
            let allow = ace.cast::<ACCESS_ALLOWED_ACE>();
            assert_eq!((*allow).Header.AceType, 0);
            let sid = std::ptr::addr_of_mut!((*allow).SidStart).cast();
            assert_eq!(sid_string(sid).unwrap(), current_sid().unwrap());
        }
    }
    #[test]
    fn bounded_versioned_messages() {
        // 旧 Collector は同じ版番号で collector を含まない。欠損として復号できること。
        let legacy = b"VRMS\x01{\"sequence\":2,\"dropped\":0,\"sources\":{}}";
        assert!(decode(legacy).unwrap().collector.is_none());
        let frame = encode(&Snapshot::default()).unwrap();
        assert_eq!(decode(&frame).unwrap(), Snapshot::default());
        assert!(decode(b"VRMS\x02{}").is_err());
        assert!(decode(&frame[..frame.len() - 1]).is_err());
        assert!(decode(&vec![0; MAX + 1]).is_err());
    }
}
