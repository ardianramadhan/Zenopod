// Kontrol cepat: volume & bisu speaker, bisu mikrofon (Core Audio), kecerahan layar (WMI), Wi-Fi & Bluetooth (Radios).

use super::Out;
use serde_json::{json, Value};
use windows::core::{Result, BSTR};
use windows::Win32::System::Variant::VARIANT;
use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{eCapture, eCommunications, eConsole, eMultimedia, eRender, EDataFlow, ERole, IMMDeviceEnumerator, MMDeviceEnumerator};
use windows::Win32::System::Com::{
    CoCreateInstance, CoSetProxyBlanket, CoTaskMemFree, CLSCTX_ALL, CLSCTX_INPROC_SERVER, EOAC_NONE, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
};
use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
use windows::Win32::System::Wmi::{IWbemClassObject, IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY, WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE};

fn endpoint(flow: EDataFlow, role: ERole) -> Result<IAudioEndpointVolume> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        enumerator.GetDefaultAudioEndpoint(flow, role)?.Activate(CLSCTX_ALL, None)
    }
}

fn speaker() -> Result<IAudioEndpointVolume> {
    endpoint(eRender, eMultimedia)
}

fn volume() -> Result<(i64, bool)> {
    let s = speaker()?;
    unsafe { Ok(((s.GetMasterVolumeLevelScalar()? * 100.0).round() as i64, s.GetMute()?.as_bool())) }
}

// Id perangkat suara keluaran yang aktif: berganti saat earbuds / headset tersambung atau dilepas, supaya
// perubahan volume karena ganti perangkat tidak dianggap tombol volume (OSD).
fn speaker_id() -> Option<String> {
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let id = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.GetId().ok()?;
        let text = id.to_string().ok();
        CoTaskMemFree(Some(id.0 as _));
        text
    }
}

// Nama perangkat suara keluaran yang aktif, mis. "Headphones (Soundtech S18)" atau "Speakers (Realtek(R) Audio)".
fn speaker_name() -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::STGM_READ;
    unsafe {
        let enumerator: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let store = enumerator.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        Some(value.to_string()).filter(|s| !s.is_empty())
    }
}

// Mikrofon rapat (komunikasi); saat diubah, mikrofon konsol ikut.
fn mic_muted() -> Result<bool> {
    unsafe { Ok(endpoint(eCapture, eCommunications)?.GetMute()?.as_bool()) }
}

// ---------- Kecerahan lewat WMI (root\WMI) ----------

fn wmi() -> Result<IWbemServices> {
    unsafe {
        let locator: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
        let services = locator.ConnectServer(&BSTR::from("root\\WMI"), &BSTR::new(), &BSTR::new(), &BSTR::new(), 0, &BSTR::new(), None)?;
        CoSetProxyBlanket(&services, RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE, None, RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE, None, EOAC_NONE)?;
        Ok(services)
    }
}

fn first(services: &IWbemServices, query: &str) -> Result<Option<IWbemClassObject>> {
    unsafe {
        let rows = services.ExecQuery(&BSTR::from("WQL"), &BSTR::from(query), WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY, None)?;
        let mut objects = [None];
        let mut returned = 0;
        rows.Next(WBEM_INFINITE, &mut objects, &mut returned).ok()?;
        Ok(if returned > 0 { objects[0].take() } else { None })
    }
}

fn brightness(services: &IWbemServices) -> Option<i64> {
    let row = first(services, "SELECT CurrentBrightness FROM WmiMonitorBrightness").ok()??;
    let mut value = VARIANT::default();
    unsafe { row.Get(windows::core::w!("CurrentBrightness"), 0, &mut value, None, None).ok()? };
    u32::try_from(&value).ok().map(i64::from)
}

fn set_brightness(services: &IWbemServices, level: u8) -> Result<()> {
    unsafe {
        let Some(instance) = first(services, "SELECT * FROM WmiMonitorBrightnessMethods")? else { return Ok(()) };
        let mut path = VARIANT::default();
        instance.Get(windows::core::w!("__PATH"), 0, &mut path, None, None)?;
        let path = BSTR::try_from(&path)?;
        let mut class = None;
        services.GetObject(&BSTR::from("WmiMonitorBrightnessMethods"), Default::default(), None, Some(&mut class), None)?;
        let Some(class) = class else { return Ok(()) };
        let mut params = None;
        class.GetMethod(windows::core::w!("WmiSetBrightness"), 0, &mut params, std::ptr::null_mut())?;
        let Some(params) = params else { return Ok(()) };
        let input = params.SpawnInstance(0)?;
        input.Put(windows::core::w!("Timeout"), 0, &VARIANT::from(1u32), 0)?;
        input.Put(windows::core::w!("Brightness"), 0, &VARIANT::from(level), 0)?;
        services.ExecMethod(&path, &BSTR::from("WmiSetBrightness"), Default::default(), None, &input, None, None)?;
        Ok(())
    }
}

// ---------- Radio ----------

fn radio_state(state: RadioState) -> &'static str {
    match state {
        RadioState::On => "On",
        RadioState::Off => "Off",
        RadioState::Disabled => "Disabled",
        _ => "Unknown",
    }
}

pub struct Quick {
    radio_access: bool,
    wmi: Option<IWbemServices>,
    last: Option<String>,
    last_volume: Option<String>,
    last_brightness: Option<i64>,
}

impl Quick {
    pub fn new() -> Self {
        let radio_access = Radio::RequestAccessAsync().and_then(|op| op.join()) == Ok(RadioAccessStatus::Allowed);
        Quick { radio_access, wmi: wmi().ok(), last: None, last_volume: None, last_brightness: None }
    }

    fn radios(&self) -> Vec<Radio> {
        if !self.radio_access {
            return Vec::new();
        }
        Radio::GetRadiosAsync().and_then(|op| op.join()).map(|list| list.into_iter().collect()).unwrap_or_default()
    }

    pub fn emit(&mut self, out: &Out, force: bool) -> Result<()> {
        let (volume, muted) = match volume() {
            Ok((v, m)) => (json!(v), json!(m)),
            Err(_) => (Value::Null, Value::Null),
        };
        let mic = mic_muted().map(|m| json!(m)).unwrap_or(Value::Null);
        let output = speaker_id().map(|id| json!(id)).unwrap_or(Value::Null);
        let output_name = speaker_name().map(|n| json!(n)).unwrap_or(Value::Null);
        let level = self.wmi.as_ref().and_then(brightness);
        self.last_brightness = level;
        let (mut wifi, mut bt) = (Value::Null, Value::Null);
        for r in self.radios() {
            match r.Kind() {
                Ok(RadioKind::WiFi) => wifi = json!(radio_state(r.State()?)),
                Ok(RadioKind::Bluetooth) => bt = json!(radio_state(r.State()?)),
                _ => {}
            }
        }
        let key = format!("{volume}|{muted}|{mic}|{level:?}|{wifi}|{bt}|{output}");
        if !force && self.last.as_ref() == Some(&key) {
            return Ok(());
        }
        self.last = Some(key);
        out.send(
            "quick",
            json!({ "volume": volume, "muted": muted, "micMuted": mic, "brightness": level, "wifi": wifi, "bluetooth": bt, "output": output, "outputName": output_name }),
        );
        Ok(())
    }

    pub fn set(&mut self, what: &str, value: &str) -> Result<()> {
        // Angka tidak valid = perintah diabaikan (seperti helper C#), bukan dianggap 0.
        let number = value.parse::<f64>().ok().filter(|n| n.is_finite()).map(|n| n.clamp(0.0, 100.0));
        unsafe {
            match what {
                "volume" => {
                    let Some(level) = number else { return Ok(()) };
                    let s = speaker()?;
                    s.SetMasterVolumeLevelScalar((level / 100.0) as f32, std::ptr::null())?;
                    if s.GetMute()?.as_bool() {
                        s.SetMute(false, std::ptr::null())?;
                    }
                }
                "mute" => {
                    let s = speaker()?;
                    let next = if value == "toggle" { !s.GetMute()?.as_bool() } else { value == "1" };
                    s.SetMute(next, std::ptr::null())?;
                }
                "micmute" => {
                    let next = if value == "toggle" { !mic_muted()? } else { value == "1" };
                    endpoint(eCapture, eCommunications)?.SetMute(next, std::ptr::null())?;
                    if let Ok(console) = endpoint(eCapture, eConsole) {
                        let _ = console.SetMute(next, std::ptr::null());
                    }
                }
                "brightness" => {
                    if let (Some(services), Some(level)) = (&self.wmi, number) {
                        set_brightness(services, level as u8)?;
                    }
                }
                "wifi" | "bluetooth" => {
                    let kind = if what == "wifi" { RadioKind::WiFi } else { RadioKind::Bluetooth };
                    let target = if value == "on" { RadioState::On } else { RadioState::Off };
                    for r in self.radios() {
                        if r.Kind()? == kind {
                            r.SetStateAsync(target)?.join()?;
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    // Volume berubah dari luar (tombol keyboard, mixer) → kirim kondisi lengkap saat itu juga.
    pub fn check_volume(&mut self, out: &Out) {
        let Ok((v, m)) = volume() else { return };
        let key = format!("{v}|{m}|{}", speaker_id().unwrap_or_default());
        if self.last_volume.as_ref().is_some_and(|last| *last != key) {
            let _ = self.emit(out, false);
        }
        self.last_volume = Some(key);
    }

    // Kecerahan berubah (tombol Fn, slider Windows): diperiksa tiap ±1,8 dtk.
    pub fn check_brightness(&mut self, out: &Out) {
        let Some(services) = &self.wmi else { return };
        let level = brightness(services);
        if level != self.last_brightness {
            let _ = self.emit(out, false);
        }
    }
}
