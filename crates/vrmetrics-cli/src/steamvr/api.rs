//! OpenVR の初期化、バージョン付き関数表と終了処理を単一ワーカーに閉じ込める。
use super::Hmd;
use openvr_sys as vr;
use std::{
    ffi::CStr,
    sync::atomic::{AtomicBool, Ordering},
};
const HMD: u32 = vr::k_unTrackedDeviceIndex_Hmd;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Failure {
    pub stage: &'static str,
    pub code: Option<i32>,
    pub symbol: String,
    pub description: String,
}
impl Failure {
    fn api(stage: &'static str, code: i32) -> Self {
        // SAFETY: OpenVR が所有する終端付きの静的文字列を終了前にコピーする。
        unsafe {
            let copy = |p: *const std::ffi::c_char| {
                if p.is_null() {
                    String::new()
                } else {
                    CStr::from_ptr(p).to_string_lossy().into_owned()
                }
            };
            Self {
                stage,
                code: Some(code),
                symbol: copy(vr::VR_GetVRInitErrorAsSymbol(code)),
                description: copy(vr::VR_GetVRInitErrorAsEnglishDescription(code)),
            }
        }
    }
    pub fn local(stage: &'static str) -> Self {
        Self {
            stage,
            code: None,
            symbol: "Unavailable".into(),
            description: format!("{stage} unavailable"),
        }
    }
}

static IN_USE: AtomicBool = AtomicBool::new(false);
struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        // SAFETY: 初期化成功後だけ生成する。全 API 呼び出しが終わってから一度だけ終了。
        unsafe {
            vr::VR_ShutdownInternal();
        }
        IN_USE.store(false, Ordering::Release);
    }
}
pub(super) struct Context {
    system: vr::VR_IVRSystem_FnTable,
    compositor: vr::VR_IVRCompositor_FnTable,
    _guard: Guard,
}

impl Context {
    pub fn connect() -> Result<Self, Failure> {
        if IN_USE.swap(true, Ordering::Acquire) {
            return Err(Failure::local("OpenVR already initialized"));
        }
        let mut code = 0;
        // SAFETY: 呼び出しは排他的でエラー出力は有効。Background は SteamVR を起動しない。
        unsafe {
            vr::VR_InitInternal(&mut code, vr::EVRApplicationType_VRApplication_Background);
        }
        if code != 0 {
            let failure = Failure::api("VR_InitInternal", code);
            IN_USE.store(false, Ordering::Release);
            return Err(failure);
        }
        let guard = Guard;
        let table = |stage, version: &[u8]| {
            let name = [b"FnTable:".as_slice(), version].concat();
            let mut code = 0;
            // SAFETY: SDK の終端付きインターフェース名と書込み可能な出力を渡す。
            let ptr = unsafe { vr::VR_GetGenericInterface(name.as_ptr().cast(), &mut code) };
            if code != 0 {
                Err(Failure::api(stage, code))
            } else if ptr == 0 {
                Err(Failure::local(stage))
            } else {
                Ok(ptr)
            }
        };
        // SAFETY: 同じ SDK の版定数と対応する C 関数表を組にして、非 null 確認後にコピーする。
        // 関数ポインタは guard の生存中だけ使用する。途中失敗でも guard が終了処理を行う。
        unsafe {
            Ok(Self {
                system: *(table("IVRSystem", vr::IVRSystem_Version)?
                    as *const vr::VR_IVRSystem_FnTable),
                compositor: *(table("IVRCompositor", vr::IVRCompositor_Version)?
                    as *const vr::VR_IVRCompositor_FnTable),
                _guard: guard,
            })
        }
    }

    pub fn scene(&self) -> Option<u32> {
        // SAFETY: 有効な Compositor 関数表から現在の描画アプリを同期取得する。
        let pid = unsafe { self.compositor.GetCurrentSceneFocusProcess?() };
        (pid != 0).then_some(pid)
    }

    pub fn quitting(&self) -> Result<bool, Failure> {
        let poll = self
            .system
            .PollNextEvent
            .ok_or_else(|| Failure::local("PollNextEvent"))?;
        let mut event = vr::VREvent_t::default();
        // SAFETY: Context 生存中の関数表に構造体と正確なサイズを渡す。
        unsafe {
            while poll(&mut event, size_of_val(&event) as u32) {
                if [
                    vr::EVREventType_VREvent_Quit,
                    vr::EVREventType_VREvent_DriverRequestedQuit,
                ]
                .contains(&(event.eventType as i32))
                {
                    if let Some(ack) = self.system.AcknowledgeQuit_Exiting {
                        ack();
                    }
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    pub fn connected(&self) -> Result<bool, Failure> {
        let connected = self
            .system
            .IsTrackedDeviceConnected
            .ok_or_else(|| Failure::local("IsTrackedDeviceConnected"))?;
        let class = self
            .system
            .GetTrackedDeviceClass
            .ok_or_else(|| Failure::local("GetTrackedDeviceClass"))?;
        // SAFETY: 初期化済みの関数表で SDK の HMD 番号だけを問い合わせる。
        Ok(unsafe {
            connected(HMD) && class(HMD) == vr::ETrackedDeviceClass_TrackedDeviceClass_HMD
        })
    }

    pub fn timing(&self, ago: u32) -> Result<Option<vr::Compositor_FrameTiming>, Failure> {
        let timing = self
            .compositor
            .GetFrameTiming
            .ok_or_else(|| Failure::local("GetFrameTiming"))?;
        let mut t = vr::Compositor_FrameTiming {
            m_nSize: size_of::<vr::Compositor_FrameTiming>() as u32,
            ..Default::default()
        };
        // SAFETY: SDK 構造体のサイズを設定済み。成功時だけデータを返す。
        Ok(unsafe { timing(&mut t, ago) }.then_some(t))
    }

    pub fn refresh(&self, hmd: &mut Hmd) {
        // SAFETY: 各出力を初期化し、文字列は渡したバッファの範囲内で成功時のみ読む。
        unsafe {
            hmd.model = self.system.GetStringTrackedDeviceProperty.and_then(|get| {
                let mut buf = [0u8; 1024];
                let mut error = 0;
                let n = get(
                    HMD,
                    vr::ETrackedDeviceProperty_Prop_ModelNumber_String,
                    buf.as_mut_ptr().cast(),
                    buf.len() as u32,
                    &mut error,
                );
                if error != 0 || n < 2 {
                    return None;
                }
                CStr::from_bytes_with_nul(buf.get(..n as usize)?)
                    .ok()?
                    .to_str()
                    .ok()
                    .map(String::from)
            });
            hmd.refresh_hz = self.system.GetFloatTrackedDeviceProperty.and_then(|get| {
                let mut error = 0;
                let hz = get(
                    HMD,
                    vr::ETrackedDeviceProperty_Prop_DisplayFrequency_Float,
                    &mut error,
                );
                (error == 0 && hz.is_finite() && hz > 0.).then_some(hz)
            });
            hmd.render = self.system.GetRecommendedRenderTargetSize.and_then(|get| {
                let (mut w, mut h) = (0, 0);
                get(&mut w, &mut h);
                (w > 0 && h > 0).then_some((w, h))
            });
        }
    }
}
