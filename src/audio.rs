//! Windows 音訊輸出：列出裝置、讀寫音量、偵測有沒有聲音。
use crate::error::{Error, Result, err};
use windows::{
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Media::Audio::{
            DEVICE_STATE_ACTIVE, EDataFlow,
            Endpoints::{IAudioEndpointVolume, IAudioMeterInformation},
            IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator, eCapture, eConsole, eRender,
        },
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, STGM_READ,
        },
    },
    core::HSTRING,
};

#[derive(Debug, Clone)]
pub struct Source {
    pub id: String,
    pub name: String,
    pub default: bool,
}

/// 測試用：不碰真實音訊裝置。正式版（release）沒有這個開關。
pub fn fake() -> bool {
    cfg!(debug_assertions) && std::env::var_os("ENCORECAST_FAKE_AUDIO").is_some()
}
fn fail(e: windows::core::Error) -> Error {
    err(
        "audio_failed",
        t!("Windows audio error: {why}", why = e),
        t!("Make sure Windows has at least one enabled audio output"),
    )
}

fn enumerator() -> windows::core::Result<IMMDeviceEnumerator> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
    }
}
unsafe fn describe(d: &IMMDevice) -> windows::core::Result<(String, String)> {
    unsafe {
        let p = d.GetId()?;
        let id = p.to_string().unwrap_or_default();
        windows::Win32::System::Com::CoTaskMemFree(Some(p.0 as _));
        Ok((
            id,
            d.OpenPropertyStore(STGM_READ)?
                .GetValue(&PKEY_Device_FriendlyName)?
                .to_string(),
        ))
    }
}

/// 開一條播放或擷取用的連線。
pub fn client(id: &str) -> windows::core::Result<windows::Win32::Media::Audio::IAudioClient> {
    unsafe {
        enumerator()?
            .GetDevice(&HSTRING::from(id))?
            .Activate(CLSCTX_ALL, None)
    }
}

pub fn sources() -> Result<Vec<Source>> {
    if fake() {
        let s = |id: &str, name: &str, default| Source {
            id: id.into(),
            name: name.into(),
            default,
        };
        return Ok(vec![
            s("fake", "Fake Output", true),
            s("screen", "Fake Screen", false),
        ]);
    }
    let list = || unsafe {
        let e = enumerator()?;
        let default = e
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|d| describe(&d).ok())
            .map(|d| d.0);
        let mut out = active(&e, eRender)?;
        for s in &mut out {
            s.default = default.as_ref() == Some(&s.id);
        }
        Ok(out)
    };
    list().map_err(fail)
}

unsafe fn active(e: &IMMDeviceEnumerator, kind: EDataFlow) -> windows::core::Result<Vec<Source>> {
    unsafe {
        let c = e.EnumAudioEndpoints(kind, DEVICE_STATE_ACTIVE)?;
        let mut out = vec![];
        for i in 0..c.GetCount()? {
            let (id, name) = describe(&c.Item(i)?)?;
            out.push(Source {
                id,
                name,
                default: false,
            });
        }
        Ok(out)
    }
}

/// 可用的麥克風；虛擬的收不到房間的聲音，不列出。
pub fn mics() -> Result<Vec<Source>> {
    if fake() {
        return Ok(vec![Source {
            id: "mic".into(),
            name: "Fake Mic".into(),
            default: false,
        }]);
    }
    let mut all = enumerator()
        .and_then(|e| unsafe { active(&e, eCapture) })
        .map_err(fail)?;
    all.retain(|s| !s.name.to_lowercase().contains("virtual"));
    Ok(all)
}

/// 依名稱（可只給一部分）選麥克風。
pub fn pick_mic(want: &str) -> Result<Source> {
    let w = want.to_lowercase();
    mics()?
        .into_iter()
        .find(|s| s.name.to_lowercase().contains(&w))
        .ok_or_else(|| {
            err(
                "source_not_found",
                t!("Microphone not found: {name}", name = want),
                t!("Make sure the microphone is connected"),
            )
        })
}

/// 系統計時器，單位秒；和擷取聲音的時間戳是同一個時鐘。
pub fn now() -> f64 {
    use windows::Win32::System::Performance::{QueryPerformanceCounter, QueryPerformanceFrequency};
    let (mut hz, mut c) = (1, 0);
    unsafe {
        let _ = QueryPerformanceFrequency(&mut hz);
        let _ = QueryPerformanceCounter(&mut c);
    }
    c as f64 / hz as f64
}

/// 依名稱（可只給一部分）或 id 選輸出；沒指定就用 Windows 預設。
pub fn pick(want: Option<&str>) -> Result<Source> {
    let all = sources()?;
    let names = all
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join(&t!(", "));
    let hit: Vec<&Source> = match want {
        None => all.iter().filter(|s| s.default).collect(),
        Some(w) => {
            let exact: Vec<_> = all
                .iter()
                .filter(|s| s.id == w || s.name.eq_ignore_ascii_case(w))
                .collect();
            let lw = w.to_lowercase();
            if exact.is_empty() {
                all.iter()
                    .filter(|s| s.name.to_lowercase().contains(&lw))
                    .collect()
            } else {
                exact
            }
        }
    };
    match hit.as_slice() {
        [s] => Ok((*s).clone()),
        [] => Err(err(
            "source_not_found",
            t!(
                "Audio output not found: {name}",
                name = want.unwrap_or(&t!("(default)"))
            ),
            t!("Choose one with --source: {names}", names = names),
        )),
        _ => Err(err(
            "source_not_found",
            t!("More than one audio output matches"),
            t!("Use a more complete name: {names}", names = names),
        )),
    }
}

pub struct Endpoint(Option<(IAudioEndpointVolume, IAudioMeterInformation)>);

impl Endpoint {
    pub fn open(id: &str) -> Result<Self> {
        if fake() {
            return Ok(Self(None));
        }
        let o = || unsafe {
            let d = enumerator()?.GetDevice(&HSTRING::from(id))?;
            Ok((d.Activate(CLSCTX_ALL, None)?, d.Activate(CLSCTX_ALL, None)?))
        };
        o().map(|x| Self(Some(x))).map_err(fail)
    }
    /// (音量 0–100, 是否靜音)
    pub fn volume(&self) -> Result<(u32, bool)> {
        let Some((v, _)) = &self.0 else {
            return Ok((100, false));
        };
        unsafe {
            Ok((
                (v.GetMasterVolumeLevelScalar().map_err(fail)? * 100.0).round() as u32,
                v.GetMute().map_err(fail)?.as_bool(),
            ))
        }
    }
    pub fn set_volume(&self, percent: u32) -> Result<()> {
        let Some((v, _)) = &self.0 else { return Ok(()) };
        unsafe {
            v.SetMasterVolumeLevelScalar(percent.min(100) as f32 / 100.0, std::ptr::null())
                .map_err(fail)
        }
    }
    pub fn peak(&self) -> Result<f32> {
        let Some((_, m)) = &self.0 else {
            let f = std::fs::read_to_string(crate::store::path("fake.peak"));
            return Ok(f.ok().and_then(|p| p.parse().ok()).unwrap_or(0.5));
        };
        unsafe { m.GetPeakValue().map_err(fail) }
    }
}
