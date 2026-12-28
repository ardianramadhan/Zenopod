// Tanggal & jam gaya Indonesia (pengganti Intl id-ID di main.js): "15.30", "Senin, 28 Desember 2026",
// "Hari ini 15.30" (formatTime), dan tanggal Hijriah Umm al-Qura lewat kalender Windows.

use chrono::{DateTime, Datelike, Local, TimeZone, Timelike};

const DAYS: [&str; 7] = ["Minggu", "Senin", "Selasa", "Rabu", "Kamis", "Jumat", "Sabtu"];
const DAYS_SHORT: [&str; 7] = ["Min", "Sen", "Sel", "Rab", "Kam", "Jum", "Sab"];
const MONTHS: [&str; 12] =
    ["Januari", "Februari", "Maret", "April", "Mei", "Juni", "Juli", "Agustus", "September", "Oktober", "November", "Desember"];
const MONTHS_SHORT: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "Mei", "Jun", "Jul", "Agu", "Sep", "Okt", "Nov", "Des"];
// Nama bulan Hijriah seperti ICU id-ID.
const HIJRI_MONTHS: [&str; 12] = [
    "Muharam", "Safar", "Rabiulawal", "Rabiulakhir", "Jumadilawal", "Jumadilakhir", "Rajab", "Syakban", "Ramadan", "Syawal",
    "Zulkaidah", "Zulhijah",
];

pub fn hhmm<T: Timelike>(t: &T) -> String {
    format!("{:02}.{:02}", t.hour(), t.minute())
}

pub fn weekday<D: Datelike>(d: &D) -> &'static str {
    DAYS[d.weekday().num_days_from_sunday() as usize]
}

// "Senin, 28 Desember 2026"
pub fn long_date<D: Datelike>(d: &D) -> String {
    format!("{}, {} {} {}", weekday(d), d.day(), MONTHS[d.month0() as usize], d.year())
}

pub fn local(ms: i64) -> Option<DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

// formatTime di main.js: "Hari ini 15.30", "Besok 08.00", atau "Sen, 28 Des 15.30".
pub fn format_time(ms: i64) -> String {
    format_time_from(ms, Local::now())
}

pub fn format_time_from(ms: i64, now: DateTime<Local>) -> String {
    let Some(date) = local(ms) else { return String::new() };
    let time = hhmm(&date);
    if date.date_naive() == now.date_naive() {
        return format!("Hari ini {time}");
    }
    if Some(date.date_naive()) == now.date_naive().succ_opt() {
        return format!("Besok {time}");
    }
    let wd = DAYS_SHORT[date.weekday().num_days_from_sunday() as usize];
    format!("{wd}, {} {} {time}", date.day(), MONTHS_SHORT[date.month0() as usize])
}

// "7 Rajab 1448 H" (kalender Umm al-Qura bawaan Windows, sama dengan Intl islamic-umalqura).
pub fn hijri_today() -> Option<String> {
    use windows::Globalization::{Calendar, CalendarIdentifiers};
    let calendar = Calendar::new().ok()?;
    calendar.ChangeCalendarSystem(&CalendarIdentifiers::UmAlQura().ok()?).ok()?;
    calendar.SetToNow().ok()?;
    let month = calendar.Month().ok()?;
    let name = HIJRI_MONTHS.get(usize::try_from(month - 1).ok()?)?;
    Some(format!("{} {} {} H", calendar.Day().ok()?, name, calendar.Year().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tanggal_dan_jam() {
        let now = Local.with_ymd_and_hms(2026, 12, 28, 15, 4, 0).unwrap();
        assert_eq!(hhmm(&now), "15.04");
        assert_eq!(long_date(&now), "Senin, 28 Desember 2026");
        let ms = |d: DateTime<Local>| d.timestamp_millis();
        assert_eq!(format_time_from(ms(now), now), "Hari ini 15.04");
        assert_eq!(format_time_from(ms(Local.with_ymd_and_hms(2026, 12, 29, 8, 0, 0).unwrap()), now), "Besok 08.00");
        assert_eq!(format_time_from(ms(Local.with_ymd_and_hms(2026, 12, 31, 9, 30, 0).unwrap()), now), "Kam, 31 Des 09.30");
    }

    #[test]
    fn hijriah() {
        let text = hijri_today().expect("kalender Windows");
        assert!(text.ends_with(" H"), "{text}");
    }
}
