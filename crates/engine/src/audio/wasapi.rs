//! WASAPI capture clients.
//!
//! * Application audio uses **process loopback** (`AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK`,
//!   Windows 10 build 20348+ / Windows 11). It captures what one process tree renders, before
//!   it is mixed, without changing what you hear. "Exclude" mode captures everything except a
//!   process tree; Clutch uses it with its own PID for "all desktop audio".
//! * Microphones use a regular shared-mode capture client.
//!
//! All clients deliver 48 kHz stereo float (Windows converts with AUTOCONVERTPCM).

use anyhow::{anyhow, Context, Result};
use windows::core::{implement, Interface, HRESULT, PCWSTR, PWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::*;
use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
use windows::Win32::System::Com::*;
use windows::Win32::System::Threading::*;

pub const SAMPLE_RATE: u32 = 48_000;

pub fn com_init() {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
}

fn float_format() -> WAVEFORMATEX {
    WAVEFORMATEX {
        wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
        nChannels: 2,
        nSamplesPerSec: SAMPLE_RATE,
        nAvgBytesPerSec: SAMPLE_RATE * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    }
}

/// True if this Windows build supports per-process audio capture.
pub fn process_loopback_supported() -> bool {
    crate::os_build() >= 20348
}

#[derive(Clone, Debug)]
pub enum Endpoint {
    Process { pid: u32, exclude: bool },
    Microphone { id: Option<String> },
}

#[implement(IActivateAudioInterfaceCompletionHandler)]
struct Completion {
    event: HANDLE,
}

impl IActivateAudioInterfaceCompletionHandler_Impl for Completion_Impl {
    fn ActivateCompleted(&self, _op: windows::core::Ref<IActivateAudioInterfaceAsyncOperation>) -> windows::core::Result<()> {
        unsafe {
            let _ = SetEvent(self.event);
        }
        Ok(())
    }
}

/// Raw PROPVARIANT layout for a VT_BLOB (the activation API takes the params as a blob).
#[repr(C)]
struct BlobVariant {
    vt: u16,
    r1: u16,
    r2: u16,
    r3: u16,
    size: u32,
    _pad: u32,
    data: *const u8,
}

fn activate_process_loopback(pid: u32, exclude: bool) -> Result<IAudioClient> {
    if !process_loopback_supported() {
        return Err(anyhow!("per-application audio capture needs Windows 10 build 20348 or Windows 11"));
    }
    let params = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: pid,
                ProcessLoopbackMode: if exclude {
                    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE
                } else {
                    PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE
                },
            },
        },
    };
    let blob = BlobVariant {
        vt: 65, // VT_BLOB
        r1: 0,
        r2: 0,
        r3: 0,
        size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
        _pad: 0,
        data: &params as *const _ as *const u8,
    };
    unsafe {
        let event = CreateEventW(None, true, false, PCWSTR::null())?;
        let handler: IActivateAudioInterfaceCompletionHandler = Completion { event }.into();
        let op = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&blob as *const BlobVariant as *const PROPVARIANT),
            &handler,
        );
        let op = match op {
            Ok(op) => op,
            Err(e) => {
                let _ = CloseHandle(event);
                return Err(e).context("ActivateAudioInterfaceAsync");
            }
        };
        let w = WaitForSingleObject(event, 5000);
        let _ = CloseHandle(event);
        if w != WAIT_OBJECT_0 {
            return Err(anyhow!("audio activation timed out"));
        }
        let mut hr = HRESULT(0);
        let mut unk = None;
        op.GetActivateResult(&mut hr, &mut unk)?;
        hr.ok().context("process loopback activation")?;
        let unk = unk.ok_or_else(|| anyhow!("activation returned no interface"))?;
        Ok(unk.cast()?)
    }
}

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { Ok(CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?) }
}

pub struct Capture {
    client: IAudioClient,
    capture: IAudioCaptureClient,
    event: HANDLE,
}

unsafe impl Send for Capture {}

pub struct Chunk<'a> {
    pub samples: &'a [f32],
    pub frames: usize,
    /// Capture time of the first frame, in clock ticks (100ns QPC), if reported.
    pub qpc: Option<i64>,
    pub silent: bool,
}

impl Capture {
    pub fn open(ep: &Endpoint) -> Result<Self> {
        unsafe {
            let (client, flags) = match ep {
                Endpoint::Process { pid, exclude } => (
                    activate_process_loopback(*pid, *exclude)?,
                    AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM,
                ),
                Endpoint::Microphone { id } => {
                    // Never fall back silently: a missing device used to switch to the Windows
                    // default (often a webcam). Callers resolve "auto" with resolve_microphone().
                    let en = enumerator()?;
                    let id = match id {
                        Some(id) => id.clone(),
                        None => resolve_microphone(None).map(|d| d.id).ok_or_else(|| anyhow!("no usable microphone found"))?,
                    };
                    let w: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
                    let dev = en.GetDevice(PCWSTR(w.as_ptr())).context("microphone not found")?;
                    if dev.GetState().map(|s| s != DEVICE_STATE_ACTIVE).unwrap_or(true) {
                        return Err(anyhow!("microphone is disconnected"));
                    }
                    (
                        dev.Activate::<IAudioClient>(CLSCTX_ALL, None)?,
                        AUDCLNT_STREAMFLAGS_EVENTCALLBACK | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                    )
                }
            };
            let fmt = float_format();
            client.Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 200_000, 0, &fmt, None).context("IAudioClient::Initialize")?;
            let event = CreateEventW(None, false, false, PCWSTR::null())?;
            client.SetEventHandle(event)?;
            let capture: IAudioCaptureClient = client.GetService()?;
            client.Start()?;
            Ok(Self { client, capture, event })
        }
    }

    /// Waits up to `wait_ms` for audio and passes every available packet to `f`.
    pub fn read(&mut self, wait_ms: u32, mut f: impl FnMut(Chunk)) -> Result<()> {
        unsafe {
            WaitForSingleObject(self.event, wait_ms);
            loop {
                let n = self.capture.GetNextPacketSize()?;
                if n == 0 {
                    return Ok(());
                }
                let mut data = std::ptr::null_mut();
                let mut frames = 0u32;
                let mut flags = 0u32;
                let mut qpc = 0u64;
                self.capture.GetBuffer(&mut data, &mut frames, &mut flags, None, Some(&mut qpc))?;
                let silent = flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32) != 0 || data.is_null();
                let ts_err = flags & (AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32) != 0;
                let samples: &[f32] = if silent || frames == 0 { &[] } else { std::slice::from_raw_parts(data as *const f32, frames as usize * 2) };
                f(Chunk { samples, frames: frames as usize, qpc: if qpc == 0 || ts_err { None } else { Some(qpc as i64) }, silent });
                self.capture.ReleaseBuffer(frames)?;
            }
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        unsafe {
            let _ = self.client.Stop();
            let _ = CloseHandle(self.event);
        }
    }
}

#[derive(Clone, Debug, serde::Serialize)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    /// Windows default recording device (console role).
    pub default: bool,
    /// Windows default communications device (what Discord/Teams use by default).
    pub communications: bool,
    /// "headset", "headphones", "microphone", "webcam", "virtual" or "other".
    pub kind: String,
    /// The device Clutch picks for "Auto".
    pub recommended: bool,
    #[serde(skip)]
    pub score: i32,
}

const WEBCAM_WORDS: &[&str] = &["camera", "webcam", " cam", "cam)", "c920", "c922", "c930", "c270", "c310", "c615", "brio", "kiyo", "facecam", "streamcam", "lifecam", "insta360", "obsbot", "emeet", "anker powerconf", "ugreen camera"];
const VIRTUAL_WORDS: &[&str] = &["steam streaming", "virtual", "vb-audio", "voicemeeter", "cable output", "wave link", "stereo mix", "what u hear"];
const HEADSET_WORDS: &[&str] = &[
    "headset", "headphone", "earphone", "earbuds", "buds", "airpods", "blackshark", "kraken", "barracuda", "arctis", "hyperx", "cloud ii", "cloud iii", "cloud alpha",
    "astro", "virtuoso", "hs80", "hs70", "void", "g pro", "g733", "g435", "g535", "g935", "pro x", "nari", "corsair", "steelseries", "logitech g", "turtle beach", "stealth",
    "razer", "chat", "hands-free", "handsfree", "jabra", "plantronics", "poly ", "sennheiser", "epos", "beyerdynamic", "audeze",
];

fn classify(name: &str, form_factor: Option<u32>) -> (&'static str, i32) {
    let n = format!(" {} ", name.to_ascii_lowercase());
    if WEBCAM_WORDS.iter().any(|w| n.contains(w)) {
        return ("webcam", -100);
    }
    if VIRTUAL_WORDS.iter().any(|w| n.contains(w)) {
        return ("virtual", -60);
    }
    match form_factor {
        Some(5) | Some(6) => return ("headset", 40),
        Some(3) => return ("headphones", 35),
        _ => {}
    }
    if HEADSET_WORDS.iter().any(|w| n.contains(w)) {
        return ("headset", 30);
    }
    match form_factor {
        Some(4) => ("microphone", 10),
        _ => ("other", 0),
    }
}

/// Picks the microphone to record. A preferred device wins whenever it is connected.
/// Otherwise (or for "Auto") the best-scoring device is used: headsets first, then the
/// Windows communications default, then the console default. Webcam and virtual
/// microphones are never chosen automatically.
pub fn resolve_microphone(preferred: Option<&str>) -> Option<DeviceInfo> {
    let list = list_microphones();
    if let Some(p) = preferred.filter(|p| !p.is_empty()) {
        if let Some(d) = list.iter().find(|d| d.id == p) {
            return Some(d.clone());
        }
    }
    list.into_iter().find(|d| d.recommended)
}

unsafe fn pwstr_to_string(p: PWSTR) -> String {
    let s = p.to_string().unwrap_or_default();
    CoTaskMemFree(Some(p.0 as *const _));
    s
}

/// Lists active microphones / capture devices, best candidate first.
pub fn list_microphones() -> Vec<DeviceInfo> {
    com_init();
    let mut out = Vec::new();
    unsafe {
        let Ok(en) = enumerator() else { return out };
        let role_id = |role| en.GetDefaultAudioEndpoint(eCapture, role).ok().and_then(|d| d.GetId().ok()).map(|p| pwstr_to_string(p)).unwrap_or_default();
        let default_id = role_id(eConsole);
        let comms_id = role_id(eCommunications);
        let Ok(coll) = en.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE) else { return out };
        let n = coll.GetCount().unwrap_or(0);
        for i in 0..n {
            let Ok(dev) = coll.Item(i) else { continue };
            let Ok(idp) = dev.GetId() else { continue };
            let id = pwstr_to_string(idp);
            let props = dev.OpenPropertyStore(STGM_READ).ok();
            let name = props.as_ref().and_then(|ps| ps.GetValue(&PKEY_Device_FriendlyName).ok()).map(|v| v.to_string()).unwrap_or_else(|| "Microphone".into());
            let form_factor = props.as_ref().and_then(|ps| ps.GetValue(&PKEY_AudioEndpoint_FormFactor).ok()).and_then(|v| v.to_string().trim().parse::<u32>().ok());
            let (kind, mut score) = classify(&name, form_factor);
            let (default, communications) = (id == default_id, id == comms_id);
            if score > -50 {
                score += if communications { 15 } else { 0 } + if default { 8 } else { 0 };
            }
            out.push(DeviceInfo { default, communications, kind: kind.into(), recommended: false, score, id, name });
        }
    }
    out.sort_by(|a, b| b.score.cmp(&a.score).then(a.name.cmp(&b.name)));
    if let Some(best) = out.first_mut().filter(|d| d.score > -50) {
        best.recommended = true;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::classify;
    #[test]
    fn webcams_and_virtual_mics_are_never_preferred() {
        assert_eq!(classify("Microphone (UGREEN Camera)", Some(4)).0, "webcam");
        assert_eq!(classify("Microphone (HD Pro Webcam C920)", Some(4)).0, "webcam");
        assert_eq!(classify("Microphone (2- Steam Streaming Microphone)", Some(4)).0, "virtual");
        let headset = classify("Microphone (2- BlackShark V3 Pro PS - Chat)", Some(4));
        assert_eq!(headset.0, "headset");
        assert!(headset.1 > classify("Microphone (Realtek(R) Audio)", Some(4)).1);
    }
}
