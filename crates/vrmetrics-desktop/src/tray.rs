use gpui_kit::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    ptr::null_mut,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
};
use windows_sys::{
    Win32::{
        Foundation::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

const CALLBACK: u32 = WM_APP + 0x471;
static INSTALLED: AtomicBool = AtomicBool::new(false);
static RESTART: AtomicU32 = AtomicU32::new(0);

pub struct Tray(HWND);
impl Tray {
    pub fn attach(window: &Window) -> Option<Self> {
        let RawWindowHandle::Win32(handle) = HasWindowHandle::window_handle(window).ok()?.as_raw()
        else {
            return None;
        };
        let h = handle.hwnd.get() as HWND;
        // SAFETY: GPUI が所有するウィンドウの UI スレッドで登録。静的関数以外の参照は渡さない。
        unsafe {
            RESTART.store(
                RegisterWindowMessageW(w!("TaskbarCreated")),
                Ordering::Relaxed,
            );
            if SetWindowSubclass(h, Some(callback), 1, 0) == 0 {
                return None;
            }
            icon(h, NIM_ADD);
        }
        Some(Self(h))
    }
    #[cfg(debug_assertions)]
    pub fn test_restore(&self) {
        // SAFETY: 隔離試験で自身のトレイ通知だけを再現する。
        unsafe {
            PostMessageW(self.0, CALLBACK, 1, WM_LBUTTONUP as isize);
        }
    }
    pub fn ready(&self) -> bool {
        INSTALLED.load(Ordering::Relaxed)
    }
    pub fn hide(&self) {
        if self.ready() {
            // SAFETY: ダッシュボード自身のウィンドウ。イベント処理の再入を避けて非同期で隠す。
            unsafe {
                ShowWindowAsync(self.0, SW_HIDE);
            }
        }
    }
    pub fn visible(&self) -> bool {
        // SAFETY: GPUI の UI スレッド上で所有ウィンドウの状態のみを取得。
        unsafe { IsWindowVisible(self.0) != 0 && IsIconic(self.0) == 0 }
    }
}

unsafe fn icon(h: HWND, op: u32) {
    // SAFETY: 呼出元の有効な HWND と共有アイコンを使用し、構造体は同期呼出中保持。
    unsafe {
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: h,
            uID: 1,
            uCallbackMessage: CALLBACK,
            uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
            ..Default::default()
        };
        for (dest, ch) in data.szTip.iter_mut().zip("VRMetrics".encode_utf16()) {
            *dest = ch;
        }
        let ok = Shell_NotifyIconW(op, &data) != 0 && op == NIM_ADD;
        INSTALLED.store(ok, Ordering::Relaxed);
        if op == NIM_ADD && !ok {
            ShowWindowAsync(h, SW_SHOW);
        }
    }
}
unsafe extern "system" fn callback(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    // SAFETY: Windows が UI スレッドで渡す HWND を同期利用。メニューは表示後に破棄する。
    unsafe {
        if msg == WM_NCDESTROY {
            icon(h, NIM_DELETE);
            RemoveWindowSubclass(h, Some(callback), 1);
        } else if msg != 0 && msg == RESTART.load(Ordering::Relaxed) {
            icon(h, NIM_ADD);
        } else if msg == CALLBACK && wp == 1 {
            let action = match lp as u32 {
                WM_LBUTTONUP => 1,
                WM_RBUTTONUP => {
                    let menu = CreatePopupMenu();
                    if menu.is_null() {
                        return 0;
                    }
                    AppendMenuW(menu, MF_STRING, 1, w!("Show VRMetrics"));
                    AppendMenuW(menu, MF_STRING, 2, w!("Hide"));
                    AppendMenuW(menu, MF_STRING, 3, w!("Exit dashboard"));
                    let mut p = POINT::default();
                    GetCursorPos(&mut p);
                    SetForegroundWindow(h);
                    let cmd = TrackPopupMenu(
                        menu,
                        TPM_RETURNCMD | TPM_RIGHTBUTTON,
                        p.x,
                        p.y,
                        0,
                        h,
                        null_mut(),
                    );
                    DestroyMenu(menu);
                    PostMessageW(h, WM_NULL, 0, 0);
                    cmd
                }
                _ => 0,
            };
            match action {
                1 => {
                    ShowWindow(h, SW_RESTORE);
                    SetForegroundWindow(h);
                }
                2 => {
                    ShowWindowAsync(h, SW_HIDE);
                }
                3 => {
                    PostMessageW(h, WM_CLOSE, 0, 0);
                }
                _ => {}
            }
            return 0;
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}
