//! 同じ Windows セッションにある SteamVR プロセスの観測。列挙失敗は未起動と区別する。
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_NO_MORE_FILES},
    System::{Diagnostics::ToolHelp::*, RemoteDesktop::ProcessIdToSessionId},
};

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub(super) enum Runtime {
    #[default]
    Unknown,
    Stopped,
    Starting,
    Server(u32),
}
impl Runtime {
    pub(super) fn detect() -> Self {
        // SAFETY: 固定長の PROCESSENTRY32W にサイズを設定し、取得したスナップショットだけを一度閉じる。
        unsafe {
            let mut current = 0;
            if ProcessIdToSessionId(std::process::id(), &mut current).is_err() {
                return Self::Unknown;
            }
            let Ok(handle) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else {
                return Self::Unknown;
            };
            let mut entry = PROCESSENTRY32W {
                dwSize: size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };
            let mut result = Self::Stopped;
            let mut next = Process32FirstW(handle, &mut entry);
            loop {
                if let Err(err) = next {
                    if err.code() != ERROR_NO_MORE_FILES.to_hresult() {
                        result = Self::Unknown;
                    }
                    break;
                }
                let name = &entry.szExeFile;
                let matches = |s: &str| {
                    name.get(s.len()) == Some(&0)
                        && name[..s.len()]
                            .iter()
                            .zip(s.bytes())
                            .all(|(&c, b)| c < 128 && (c as u8).eq_ignore_ascii_case(&b))
                };
                let server = matches("vrserver.exe");
                if server || matches("vrmonitor.exe") || matches("vrcompositor.exe") {
                    let mut session = 0;
                    if ProcessIdToSessionId(entry.th32ProcessID, &mut session).is_err() {
                        result = Self::Unknown;
                    } else if session == current {
                        if server {
                            result = Self::Server(entry.th32ProcessID);
                            break;
                        }
                        result = Self::Starting;
                    }
                }
                next = Process32NextW(handle, &mut entry);
            }
            let _ = CloseHandle(handle);
            result
        }
    }
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Unknown => "unknown",
            Self::Stopped => "stopped",
            Self::Starting => "starting",
            Self::Server(_) => "running",
        }
    }
}
