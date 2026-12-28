// Kostum Zeno menurut tanggal (Masehi & Hijriah) dan ulang tahun. Port lib/season.js.
// (Payung/kacamata hitam hanya di halaman Cuaca, lihat forecast::weather_look.)

use chrono::{DateTime, Datelike, Local, Weekday};
use serde_json::{json, Map, Value};

// Urutan = urutan pilihan di Pengaturan.
pub const COSTUMES: &[(&str, &str)] = &[
    ("peci", "Peci"),
    ("lebaran", "Peci & ketupat"),
    ("merahputih", "Ikat kepala merah putih"),
    ("party", "Topi pesta"),
    ("umbrella", "Payung"),
    ("sunglasses", "Kacamata hitam"),
    ("ninja", "Ikat kepala ninja"),
    ("tentara", "Helm tentara"),
    ("natal", "Topi Natal"),
    ("koki", "Topi koki"),
    ("wisuda", "Topi wisuda"),
    ("proyek", "Helm proyek"),
    ("polisi", "Topi polisi"),
    ("dokter", "Dokter (cermin kepala)"),
    ("pilot", "Topi pilot"),
    ("pemadam", "Helm pemadam kebakaran"),
];

pub fn costumes_json() -> Value {
    Value::Object(COSTUMES.iter().map(|(id, name)| (id.to_string(), json!(name))).collect::<Map<_, _>>())
}

// Tanggal Hijriah (hari, bulan) kalender Umm al-Qura, seperti Intl 'islamic-umalqura' di Electron.
pub fn hijri(date: &DateTime<Local>) -> (u32, u32) {
    #[cfg(windows)]
    if let Ok(found) = hijri_winrt(date.timestamp_millis()) {
        return found;
    }
    hijri_tabular(date.date_naive())
}

// Windows.Globalization punya kalender Umm al-Qura (zona waktu = zona komputer).
#[cfg(windows)]
fn hijri_winrt(ms: i64) -> windows::core::Result<(u32, u32)> {
    use windows::Foundation::DateTime;
    use windows::Globalization::{Calendar, CalendarIdentifiers};
    let calendar = Calendar::new()?;
    calendar.ChangeCalendarSystem(&CalendarIdentifiers::UmAlQura()?)?;
    // DateTime WinRT: satuan 100 ns sejak 1601-01-01 UTC.
    calendar.SetDateTime(DateTime { UniversalTime: ms * 10_000 + 116_444_736_000_000_000 })?;
    Ok((calendar.Day()? as u32, calendar.Month()? as u32))
}

// Cadangan: kalender Hijriah tabular (bisa meleset ±1 hari dari Umm al-Qura).
fn hijri_tabular(date: chrono::NaiveDate) -> (u32, u32) {
    let jd = date.num_days_from_ce() as i64 + 1_721_425;
    let mut l = jd - 1_948_440 + 10_632;
    let n = (l - 1) / 10_631;
    l = l - 10_631 * n + 354;
    let j = ((10_985 - l) / 5_316) * ((50 * l) / 17_719) + (l / 5_670) * ((43 * l) / 15_238);
    l = l - ((30 - j) / 15) * ((17_719 * j) / 50) - (j / 16) * ((15_238 * j) / 43) + 29;
    let month = (24 * l) / 709;
    let day = l - (709 * month) / 24;
    (day as u32, month as u32)
}

fn pick(costume: &str, reason: &str) -> Value {
    json!({ "costume": costume, "reason": reason })
}

fn none() -> Value {
    json!({ "costume": null, "reason": "" })
}

// Urutan prioritas: hari besar > ulang tahun > Ramadan > Jumat.
pub fn seasonal_costume(date: &DateTime<Local>, birthday: &str) -> Value {
    let (h_day, h_month) = hijri(date);
    let (m, d) = (date.month(), date.day());

    if (h_month == 10 && h_day <= 3) || (h_month == 12 && (10..=13).contains(&h_day)) {
        return pick("lebaran", if h_month == 10 { "Idul Fitri" } else { "Idul Adha" });
    }
    match (m, d) {
        (8, 17) => return pick("merahputih", "Hari Kemerdekaan"),
        (10, 5) => return pick("tentara", "HUT TNI"),
        (11, 10) => return pick("tentara", "Hari Pahlawan"),
        (12, 24) | (12, 25) => return pick("natal", "Natal"),
        (12, 31) | (1, 1) => return pick("party", "Tahun baru"),
        _ => {}
    }
    if !birthday.is_empty() && birthday.get(5..) == Some(format!("{m:02}-{d:02}").as_str()) {
        return pick("party", "Ulang tahun");
    }
    if h_month == 9 {
        return pick("peci", "Ramadan");
    }
    if date.weekday() == Weekday::Fri {
        return pick("peci", "Jumat");
    }
    none()
}

// mode: 'auto' | 'none' | nama kostum (pilihan manual)
pub fn costume_for(mode: &str, birthday: &str, now: &DateTime<Local>) -> Value {
    if mode == "none" {
        return none();
    }
    if mode != "auto" && COSTUMES.iter().any(|(id, _)| *id == mode) {
        return pick(mode, "Pilihan sendiri");
    }
    seasonal_costume(now, birthday)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn day(y: i32, m: u32, d: u32) -> DateTime<Local> {
        Local.with_ymd_and_hms(y, m, d, 0, 0, 0).earliest().unwrap()
    }

    #[test]
    fn kostum_hari_besar() {
        assert_eq!(seasonal_costume(&day(2026, 10, 5), "")["costume"], "tentara");
        assert_eq!(seasonal_costume(&day(2026, 11, 10), "")["costume"], "tentara");
        assert_eq!(seasonal_costume(&day(2026, 12, 25), "")["costume"], "natal");
        assert_eq!(seasonal_costume(&day(2026, 12, 24), "")["reason"], "Natal");
    }

    #[test]
    fn kostum_profesi_manual() {
        let now = day(2026, 10, 19);
        for name in ["ninja", "koki", "wisuda", "proyek", "polisi", "dokter", "pilot", "pemadam"] {
            assert!(COSTUMES.iter().any(|(id, _)| *id == name), "{name}");
            assert_eq!(costume_for(name, "", &now), json!({ "costume": name, "reason": "Pilihan sendiri" }));
        }
        assert_ne!(costume_for("tidak-ada", "", &now)["reason"], "Pilihan sendiri");
        assert_eq!(costume_for("none", "", &now), none());
    }

    #[test]
    fn ulang_tahun() {
        // 19 Okt 2026 hari Senin, bukan hari besar.
        assert_eq!(seasonal_costume(&day(2026, 10, 19), "1995-10-19")["reason"], "Ulang tahun");
    }

    #[test]
    fn hijriah() {
        // 1 Ramadan 1447 = 18 Feb 2026; 1 Syawal 1447 = 20 Mar 2026 (Umm al-Qura).
        assert_eq!(hijri(&day(2026, 2, 18)), (1, 9));
        assert_eq!(hijri(&day(2026, 3, 20)), (1, 10));
        assert_eq!(seasonal_costume(&day(2026, 3, 20), "")["costume"], "lebaran");
        // Tabular hanya cadangan: cukup dekat (bulan sama di tengah bulan).
        assert_eq!(hijri_tabular(chrono::NaiveDate::from_ymd_opt(2026, 3, 5).unwrap()).1, 9);
    }
}
