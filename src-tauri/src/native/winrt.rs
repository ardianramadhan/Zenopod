// Bantuan WinRT: baca stream jadi data URL, waktu WinRT → milidetik Unix, nilai properti perangkat → teks.

use base64::Engine;
use windows::core::{IInspectable, Interface, Result, HSTRING};
use windows_collections::{IIterable, IMapView};
use windows::Foundation::{DateTime, IPropertyValue, PropertyType};
use windows::Storage::Streams::{DataReader, IRandomAccessStream, IRandomAccessStreamReference};

pub fn read_all(stream: &IRandomAccessStream) -> Result<Vec<u8>> {
    let size = stream.Size()? as u32;
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;
    reader.DetachStream()?;
    Ok(bytes)
}

pub fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

// Gambar (sampul lagu, logo aplikasi) sebagai data URL; None bila tidak ada / gagal dibaca.
pub fn read_image(reference: Option<IRandomAccessStreamReference>) -> Option<String> {
    let stream = reference?.OpenReadAsync().ok()?.join().ok()?;
    let mime = stream.ContentType().map(|t| t.to_string()).unwrap_or_default();
    let mime = if mime.is_empty() { "image/png".to_string() } else { mime };
    let bytes = read_all(&stream.cast().ok()?).ok()?;
    Some(data_url(&mime, &bytes))
}

// DateTime WinRT: satuan 100 ns sejak 1601-01-01.
pub fn unix_ms(t: DateTime) -> i64 {
    (t.UniversalTime - 116_444_736_000_000_000) / 10_000
}

pub fn strings(list: &[&str]) -> IIterable<HSTRING> {
    let items: Vec<HSTRING> = list.iter().map(|s| HSTRING::from(*s)).collect();
    IIterable::from(items)
}

// Nilai properti (GUID, angka, teks) sebagai teks huruf kecil, seperti .ToString().ToLowerInvariant() di C#.
pub fn prop(props: &IMapView<HSTRING, IInspectable>, keys: &[&str]) -> Option<String> {
    for key in keys {
        let Ok(value) = props.Lookup(&HSTRING::from(*key)) else { continue };
        let Ok(value) = value.cast::<IPropertyValue>() else { continue };
        let text = match value.Type().ok()? {
            PropertyType::String => value.GetString().ok().map(|s| s.to_string()),
            PropertyType::Guid => value.GetGuid().ok().map(|g| format!("{g:?}")),
            PropertyType::UInt8 => value.GetUInt8().ok().map(|n| n.to_string()),
            PropertyType::Int32 => value.GetInt32().ok().map(|n| n.to_string()),
            PropertyType::UInt32 => value.GetUInt32().ok().map(|n| n.to_string()),
            PropertyType::Boolean => value.GetBoolean().ok().map(|b| b.to_string()),
            _ => None,
        };
        if let Some(text) = text {
            return Some(text.to_lowercase());
        }
    }
    None
}
