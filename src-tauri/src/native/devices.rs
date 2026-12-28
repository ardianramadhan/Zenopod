// Perangkat: Bluetooth tersambung (+ baterai), USB & drive yang dicolok, aplikasi yang memakai mikrofon/kamera.

use super::{winrt, Out};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use windows::core::{Result, HSTRING};
use windows::Devices::Bluetooth::{BluetoothConnectionStatus, BluetoothDevice, BluetoothLEDevice, BluetoothMajorClass};
use windows::Devices::Enumeration::{DeviceInformation, DeviceInformationKind};
use windows::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW};
use winreg::enums::HKEY_CURRENT_USER;
use winreg::RegKey;

const BT_BATTERY: &str = "{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2";
const USB_SELECTOR: &str =
    "System.Devices.InterfaceClassGuid:=\"{A5DCBF10-6530-11D2-901F-00C04FB951ED}\" AND System.Devices.InterfaceEnabled:=System.StructuredQueryType.Boolean#True";
const ROOT_CONTAINER: &str = "00000000-0000-0000-ffff-ffffffffffff";
const USB_CLASSES: [(&str, &str); 11] = [
    ("4d36e967-e325-11ce-bfc1-08002be10318", "storage"),
    ("eec5ad98-8080-425f-922a-dabf3de3f69a", "phone"),
    ("ca3e7ab9-b4c3-4ae6-8251-579ef933890f", "camera"),
    ("6bdd1fc6-810f-11d0-bec7-08002be2092f", "camera"),
    ("c166523c-fe0c-4a94-a586-f1a80cfbbf3e", "audio"),
    ("4d36e96c-e325-11ce-bfc1-08002be10318", "audio"),
    ("4d36e96f-e325-11ce-bfc1-08002be10318", "mouse"),
    ("4d36e96b-e325-11ce-bfc1-08002be10318", "keyboard"),
    ("4d36e972-e325-11ce-bfc1-08002be10318", "network"),
    ("4d36e978-e325-11ce-bfc1-08002be10318", "serial"),
    ("4d36e979-e325-11ce-bfc1-08002be10318", "printer"),
];
const CONSENT_ROOT: &str = r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

#[derive(Default)]
pub struct Devices {
    last_bluetooth: Option<String>,
    bt_kinds: HashMap<String, &'static str>,
    last_usb: Option<String>,
    usb_kinds: HashMap<String, &'static str>,
    last_privacy: Option<String>,
}

fn trim_braces(s: &str) -> String {
    s.trim_matches(|c| c == '{' || c == '}').to_string()
}

impl Devices {
    // ---------- Bluetooth ----------

    fn bluetooth_kind(&mut self, id: &str) -> &'static str {
        if let Some(kind) = self.bt_kinds.get(id) {
            return kind;
        }
        let kind = BluetoothDevice::FromIdAsync(&HSTRING::from(id))
            .and_then(|op| op.join())
            .and_then(|d| {
                let major = d.ClassOfDevice()?.MajorClass()?;
                let _ = d.Close();
                Ok(match major {
                    BluetoothMajorClass::AudioVideo => "audio",
                    BluetoothMajorClass::Peripheral => "input",
                    BluetoothMajorClass::Phone => "phone",
                    _ => "other",
                })
            })
            .unwrap_or("other");
        self.bt_kinds.insert(id.to_string(), kind);
        kind
    }

    fn bluetooth_batteries() -> HashMap<String, i64> {
        let mut map = HashMap::new();
        let sel = "System.Devices.DeviceInstanceId:~<\"BTHENUM\\\" OR System.Devices.DeviceInstanceId:~<\"BTHLE\\\"";
        let list = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(sel),
            &winrt::strings(&[BT_BATTERY, "System.Devices.ContainerId"]),
            DeviceInformationKind::Device,
        )
        .and_then(|op| op.join());
        if let Ok(list) = list {
            for d in list {
                let Ok(props) = d.Properties() else { continue };
                let container = winrt::prop(&props, &["System.Devices.ContainerId"]);
                let level = winrt::prop(&props, &[BT_BATTERY]).and_then(|v| v.parse().ok());
                if let (Some(c), Some(level)) = (container, level) {
                    map.insert(c, level);
                }
            }
        }
        map
    }

    pub fn bluetooth(&mut self, out: &Out, force: bool) -> Result<()> {
        let batteries = Self::bluetooth_batteries();
        let selectors = [
            (BluetoothDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?, true),
            (BluetoothLEDevice::GetDeviceSelectorFromConnectionStatus(BluetoothConnectionStatus::Connected)?, false),
        ];
        let mut devices: Vec<Value> = Vec::new();
        for (selector, classic) in selectors {
            let list = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(
                &selector,
                &winrt::strings(&["System.Devices.ContainerId", "System.Devices.Aep.ContainerId"]),
            )?
            .join()?;
            for d in list {
                let name = d.Name()?.to_string();
                if name.is_empty() {
                    continue;
                }
                let id = d.Id()?.to_string();
                let container = winrt::prop(&d.Properties()?, &["System.Devices.ContainerId", "System.Devices.Aep.ContainerId"]);
                let battery = container.and_then(|c| batteries.get(&c).copied());
                let kind = if classic { self.bluetooth_kind(&id) } else { "other" };
                devices.push(json!({ "id": id, "name": name, "kind": kind, "battery": battery }));
            }
        }
        let mut keys: Vec<String> = devices.iter().map(|d| format!("{}={}", d["id"].as_str().unwrap_or(""), d["battery"])).collect();
        keys.sort();
        let key = keys.join(",");
        if !force && self.last_bluetooth.as_ref() == Some(&key) {
            return Ok(());
        }
        self.last_bluetooth = Some(key);
        out.send("bluetooth", json!({ "devices": devices }));
        Ok(())
    }

    // ---------- USB & drive ----------

    fn usb_kind(&mut self, container: &str) -> &'static str {
        if let Some(kind) = self.usb_kinds.get(container) {
            return kind;
        }
        let mut found = BTreeSet::new();
        let list = DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
            &HSTRING::from(format!("System.Devices.ContainerId:=\"{{{container}}}\"")),
            &winrt::strings(&["System.Devices.ClassGuid"]),
            DeviceInformationKind::Device,
        )
        .and_then(|op| op.join());
        if let Ok(list) = list {
            for d in list {
                if let Some(g) = d.Properties().ok().and_then(|p| winrt::prop(&p, &["System.Devices.ClassGuid"])) {
                    found.insert(trim_braces(&g));
                }
            }
        }
        let kind = USB_CLASSES.iter().find(|(guid, _)| found.contains(*guid)).map(|(_, kind)| *kind).unwrap_or("other");
        self.usb_kinds.insert(container.to_string(), kind);
        kind
    }

    pub fn usb(&mut self, out: &Out, force: bool) -> Result<()> {
        let mut devices: BTreeMap<String, Value> = BTreeMap::new();
        let list = DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(
            &HSTRING::from(USB_SELECTOR),
            &winrt::strings(&["System.Devices.ContainerId"]),
        )?
        .join()?;
        for d in list {
            let Some(container) = winrt::prop(&d.Properties()?, &["System.Devices.ContainerId"]) else { continue };
            let container = trim_braces(&container);
            if container == ROOT_CONTAINER || devices.contains_key(&container) {
                continue;
            }
            let kind = self.usb_kind(&container);
            devices.insert(container.clone(), json!({ "id": container, "name": d.Name()?.to_string(), "kind": kind }));
        }
        let drives = drives();
        let key = devices
            .keys()
            .cloned()
            .chain(drives.iter().filter_map(|d| d["letter"].as_str().map(str::to_string)))
            .collect::<Vec<_>>()
            .join(",");
        if !force && self.last_usb.as_ref() == Some(&key) {
            return Ok(());
        }
        self.last_usb = Some(key);
        out.send("usb", json!({ "devices": devices.into_values().collect::<Vec<_>>(), "drives": drives }));
        Ok(())
    }

    // ---------- Privasi: aplikasi yang sedang memakai mikrofon / kamera ----------

    pub fn privacy(&mut self, out: &Out, force: bool) {
        let mic = capability_users("microphone");
        let camera = capability_users("webcam");
        let key = format!("{}|{}", mic.join(","), camera.join(","));
        if !force && self.last_privacy.as_ref() == Some(&key) {
            return;
        }
        self.last_privacy = Some(key);
        out.send("privacy", json!({ "mic": mic, "camera": camera }));
    }
}

// Drive selain drive sistem (flashdisk, HDD eksternal, partisi lain) yang siap dipakai.
fn drives() -> Vec<Value> {
    let system = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".into()).to_uppercase();
    let mask = unsafe { GetLogicalDrives() };
    let mut list = Vec::new();
    for i in 0..26u8 {
        if mask & (1 << i) == 0 {
            continue;
        }
        let letter = format!("{}:", (b'A' + i) as char);
        if letter == system {
            continue;
        }
        let root = HSTRING::from(format!("{letter}\\"));
        let kind = unsafe { GetDriveTypeW(&root) };
        // 2 = removable, 3 = fixed
        if kind != 2 && kind != 3 {
            continue;
        }
        let mut label = [0u16; 261];
        if unsafe { GetVolumeInformationW(&root, Some(&mut label), None, None, None, None) }.is_err() {
            continue; // belum siap (mis. pembaca kartu tanpa kartu)
        }
        let (mut free, mut total) = (0u64, 0u64);
        let _ = unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) };
        let end = label.iter().position(|&c| c == 0).unwrap_or(0);
        list.push(json!({
            "letter": letter,
            "label": String::from_utf16_lossy(&label[..end]),
            "size": total,
            "free": free,
            "removable": kind == 2,
        }));
    }
    list
}

// Keluarkan drive dengan aman ("Eject" di File Explorer), lewat objek Shell (jarang dipakai).
pub fn eject(letter: &str) {
    let bytes = letter.as_bytes();
    if bytes.len() != 2 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' {
        return;
    }
    let script = format!("(New-Object -ComObject Shell.Application).Namespace(17).ParseName('{letter}').InvokeVerb('Eject')");
    let mut cmd = std::process::Command::new("powershell.exe");
    cmd.args(["-NoProfile", "-STA", "-Command", &script]);
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let _ = cmd.status();
}

fn capability_users(cap: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    let Ok(base) = RegKey::predef(HKEY_CURRENT_USER).open_subkey(format!("{CONSENT_ROOT}\\{cap}")) else { return Vec::new() };
    let mut scan = vec![(base, false)];
    if let Ok(np) = scan[0].0.open_subkey("NonPackaged") {
        scan.push((np, true));
    }
    for (key, non_packaged) in &scan {
        for sub in key.enum_keys().map_while(|k| k.ok()) {
            if sub == "NonPackaged" {
                continue;
            }
            let Ok(k) = key.open_subkey(&sub) else { continue };
            let start: u64 = k.get_value("LastUsedTimeStart").unwrap_or(0);
            let stop: u64 = k.get_value("LastUsedTimeStop").unwrap_or(0);
            if start == 0 || stop != 0 {
                continue;
            }
            // "C:#Users#…#Zoom.exe" → "Zoom"; "MSTeams_8wekyb3d8bbwe" → "MSTeams"
            let name = if *non_packaged {
                let file = sub.rsplit('#').next().unwrap_or(&sub);
                file.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(file).to_string()
            } else {
                sub.split('_').next().unwrap_or(&sub).to_string()
            };
            let lower = name.to_lowercase();
            if lower == "zenopod" || lower == "electron" || lower == "msedgewebview2" {
                continue;
            }
            names.insert(name);
        }
    }
    names.into_iter().collect()
}
