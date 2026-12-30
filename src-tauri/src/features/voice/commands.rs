// Pengurai perintah suara (bahasa Indonesia, sebagian Inggris) → aksi. Port lib/commands.js.
// Murni teks: tidak menjalankan apa-apa, jadi mudah diuji.

use chrono::{Duration, NaiveDateTime, Timelike};
use regex::Regex;
use std::sync::LazyLock;

macro_rules! re {
    ($p:expr) => {{
        static R: LazyLock<Regex> = LazyLock::new(|| Regex::new($p).unwrap());
        &*R
    }};
}

const NUMBER_WORDS: [(&str, u32); 17] = [
    ("satu", 1),
    ("dua", 2),
    ("tiga", 3),
    ("empat", 4),
    ("lima", 5),
    ("enam", 6),
    ("tujuh", 7),
    ("delapan", 8),
    ("sembilan", 9),
    ("sepuluh", 10),
    ("sebelas", 11),
    ("dua belas", 12),
    ("lima belas", 15),
    ("dua puluh", 20),
    ("tiga puluh", 30),
    ("empat puluh lima", 45),
    ("sejam", 1),
];

// Satu aplikasi yang bisa dibuka (tombol panel = prioritas 0, aplikasi terpasang = 1).
#[derive(Clone, Debug, PartialEq)]
pub struct AppName {
    pub name: String,
    pub priority: u8,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Intent {
    Empty,
    Greet,
    Media(&'static str),
    // what: volume | mute | brightness | wifi | bluetooth; value (angka / "1" / "on") atau delta.
    Quick { what: &'static str, value: Option<String>, delta: i64 },
    Power(&'static str),
    Focus(&'static str),
    TimerCancel,
    Timer(String),
    Calc(String),
    Reminder { title: String, date: String, time: String, when: NaiveDateTime },
    ReminderMissingTime,
    Todo(String),
    Habit(String),
    Ocr,
    Agenda { tomorrow: bool },
    System(&'static str),
    Feed,
    Play,
    Stats,
    Time,
    Date,
    Weather,
    Settings,
    Open(AppName),
    OpenMissing(String),
    Unknown(String),
}

// Titik bukan desimal (tidak diikuti angka) jadi spasi (pengganti /\.(?!\d)/ yang tidak didukung regex Rust).
fn drop_dots(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    chars
        .iter()
        .enumerate()
        .map(|(i, &c)| if c == '.' && !chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()) { ' ' } else { c })
        .collect()
}

// Kata perintah yang sering salah dengar oleh whisper ("bukas spotify", "putr musik"): kata pertama yang
// hanya beda satu huruf dari salah satu kata ini dianggap kata itu.
const VERBS: [&str; 14] = [
    "buka", "bukain", "bukakan", "putar", "puterin", "jeda", "lanjut", "catat", "ingatkan", "ingetin", "mulai", "berhenti", "matikan", "nyalakan",
];

fn fix_verb(text: &str) -> String {
    let Some((first, rest)) = text.split_once(' ').or(Some((text, ""))) else { return text.to_string() };
    if first.len() < 4 || VERBS.contains(&first) {
        return text.to_string();
    }
    let squash = |s: &str| s.bytes().filter(u8::is_ascii_alphanumeric).collect::<Vec<u8>>();
    let near = VERBS.iter().find(|v| distance(&squash(first), &squash(v)) <= 1);
    match near {
        Some(verb) if rest.is_empty() => verb.to_string(),
        Some(verb) => format!("{verb} {rest}"),
        None => text.to_string(),
    }
}

pub fn normalize(text: &str) -> String {
    let t = format!(" {} ", text.to_lowercase());
    let t = re!(r#"[“”"!?,;]"#).replace_all(&t, " ");
    let t = re!(r"(\d)[.:](\d{2})").replace_all(&t, "${1}:${2}"); // 17.30 → 17:30
    let mut t = drop_dots(&t);
    // Kata bilangan → angka (yang panjang dulu).
    let mut words = NUMBER_WORDS.to_vec();
    words.sort_by_key(|(w, _)| std::cmp::Reverse(w.len()));
    for (word, n) in words {
        let pattern = Regex::new(&format!(r"\b{word}\b")).unwrap();
        t = pattern.replace_all(&t, n.to_string().as_str()).into_owned();
    }
    let t = re!(r"\b(hei|hey|hai|halo|oke|ok)\s+zeno\b").replace_all(&t, " ");
    let t = re!(r"\bzeno\b").replace_all(&t, " ");
    let t = re!(r"\b(tolong|dong|ya|deh|please|coba)\b").replace_all(&t, " ");
    fix_verb(re!(r"\s+").replace_all(&t, " ").trim())
}

// Jarak Levenshtein (huruf a-z0-9 saja, setelah squash).
fn distance(a: &[u8], b: &[u8]) -> usize {
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut row = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            row[j] = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + usize::from(a[i - 1] != b[j - 1]));
        }
        prev = row;
    }
    prev[b.len()]
}

fn squash(s: &str) -> String {
    s.to_lowercase().chars().filter(|c| c.is_ascii_lowercase() || c.is_ascii_digit()).collect()
}

// Cocokkan nama aplikasi: sama persis > diawali > mengandung > beda ≤ 2 huruf.
pub fn match_app<'a>(query: &str, apps: &'a [AppName]) -> Option<&'a AppName> {
    let q = squash(query);
    if q.is_empty() {
        return None;
    }
    let mut best: Option<(&AppName, u8)> = None;
    for app in apps {
        let name = squash(&app.name);
        let score = if name == q {
            0
        } else if name.starts_with(&q) || q.starts_with(&name) {
            1
        } else if name.contains(&q) {
            2
        } else if distance(name.as_bytes(), q.as_bytes()) <= 1.max(q.len() / 4) {
            3
        } else {
            continue;
        };
        if best.is_none_or(|(b, s)| score < s || (score == s && app.priority < b.priority)) {
            best = Some((app, score));
        }
    }
    best.map(|(app, _)| app)
}

// ---------- Waktu untuk pengingat ----------

fn at(base: NaiveDateTime, hour: u32, minute: u32) -> NaiveDateTime {
    base.date().and_hms_opt(0, 0, 0).unwrap_or(base) + Duration::hours(hour.into()) + Duration::minutes(minute.into())
}

// Ambil frasa waktu dari teks: "jam 5 sore", "pukul 17:30", "10 menit lagi", "besok jam 8".
pub fn parse_when(text: &str, now: NaiveDateTime) -> (Option<NaiveDateTime>, String) {
    if let Some(m) = re!(r"\b(\d+)\s*(menit|jam)\s*(lagi|kemudian|dari sekarang)\b").captures(text) {
        let n: i64 = m[1].parse().unwrap_or(0);
        let when = now + if &m[2] == "menit" { Duration::minutes(n) } else { Duration::hours(n) };
        return (Some(when), text.replacen(&m[0], " ", 1));
    }

    let tomorrow = re!(r"\bbesok\b").is_match(text);
    let rest = re!(r"\bbesok\b").replace(text, " ").into_owned();
    let Some(clock) = re!(r"\b(?:jam|pukul)\s*(\d{1,2})(?::(\d{2}))?\s*(pagi|siang|sore|malam)?\b").captures(&rest) else {
        return (None, text.to_string());
    };
    let mut hour: u32 = clock[1].parse().unwrap_or(99);
    let minute: u32 = clock.get(2).map_or(0, |m| m.as_str().parse().unwrap_or(99));
    let part = clock.get(3).map(|m| m.as_str());
    let rest = rest.replacen(&clock[0], " ", 1);
    if hour > 23 || minute > 59 {
        return (None, text.to_string());
    }
    if part == Some("siang") && hour < 11 {
        hour += 12;
    }
    if matches!(part, Some("sore" | "malam")) && hour < 12 {
        hour += 12;
    }

    let base = if tomorrow { now + Duration::days(1) } else { now };
    let when = if part.is_some() || hour >= 13 || tomorrow {
        let when = at(base, hour, minute);
        if !tomorrow && when <= now {
            when + Duration::days(1)
        } else {
            when
        }
    } else {
        // "jam 5" tanpa keterangan: kejadian terdekat di masa depan (05.00 atau 17.00).
        [at(base, hour, minute), at(base, hour + 12, minute)]
            .into_iter()
            .find(|d| *d > now)
            .unwrap_or_else(|| at(base, hour, minute) + Duration::days(1))
    };
    (Some(when), rest)
}

fn clean_title(text: &str) -> String {
    let t = re!(r"\b(aku|saya|gue|gw|aku untuk|untuk|buat|soal|tentang|kalau|kalo|bahwa|supaya|agar|harus|mau)\b").replace_all(text, " ");
    re!(r"\s+").replace_all(&t, " ").trim().to_string()
}

fn capitalize(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

// ---------- Perintah ----------

pub fn parse(raw: &str, apps: &[AppName], now: NaiveDateTime) -> Intent {
    let text = normalize(raw);
    let text = text.as_str();
    let is = |re: &Regex| re.is_match(text);
    // "Halo Zeno" tinggal kosong setelah nama Zeno dibuang: tetap sapaan.
    if text.is_empty() {
        return if re!(r"\b(halo|hai|hi|hei|hey|hello)\b").is_match(&raw.to_lowercase()) { Intent::Greet } else { Intent::Empty };
    }

    // Musik (sebelum "buka" supaya "putar lagu" tidak dianggap aplikasi).
    if is(re!(r"\b(lagu|musik)?\s*(berikutnya|selanjutnya|next|skip)\b|\bganti lagu\b")) {
        return Intent::Media("next");
    }
    if is(re!(r"\b(lagu|musik)\s*(sebelumnya|tadi)\b|\bprevious\b")) {
        return Intent::Media("prev");
    }
    if is(re!(r"\b(jeda|pause|stop|hentikan|matikan|berhenti)\b.*\b(musik|lagu|spotify)\b|^(jeda|pause)$")) {
        return Intent::Media("pause");
    }
    if is(re!(r"\b(putar|play|lanjutkan|nyalakan|setel|puter)\b.*\b(musik|lagu)\b|^(putar|play|lanjutkan)$")) {
        return Intent::Media("play");
    }

    // Kontrol cepat: volume, kecerahan, Wi-Fi, Bluetooth
    let quick = |what, value: Option<String>, delta| Intent::Quick { what, value, delta };
    let percent = |n: &str| n.parse::<u32>().unwrap_or(0).min(100).to_string();
    if let Some(m) = re!(r"\b(?:volume|suara)\s*(?:ke\s*)?(\d{1,3})\b").captures(text) {
        return quick("volume", Some(percent(&m[1])), 0);
    }
    if is(re!(r"\b(naikkan|besarkan|keraskan|tambah)\b.*\b(volume|suara)\b|\b(volume|suara)\b.*\b(naik|besar|keras)\b")) {
        return quick("volume", None, 10);
    }
    if is(re!(r"\b(turunkan|kecilkan|pelankan|kurangi)\b.*\b(volume|suara)\b|\b(volume|suara)\b.*\b(turun|kecil|pelan)\b")) {
        return quick("volume", None, -10);
    }
    if is(re!(r"\b(bisukan|mute)\b|\bmatikan suara\b")) {
        return quick("mute", Some("1".into()), 0);
    }
    if is(re!(r"\b(unmute|nyalakan suara|bunyikan)\b")) {
        return quick("mute", Some("0".into()), 0);
    }
    if let Some(m) = re!(r"\b(?:kecerahan|brightness)\s*(?:layar\s*)?(?:ke\s*)?(\d{1,3})\b").captures(text) {
        return quick("brightness", Some(percent(&m[1])), 0);
    }
    if is(re!(r"\b(terangkan|cerahkan)\b|\bkecerahan\b.*\bnaik")) {
        return quick("brightness", None, 20);
    }
    if is(re!(r"\b(redupkan|gelapkan)\b|\bkecerahan\b.*\bturun")) {
        return quick("brightness", None, -20);
    }
    if let Some(m) = re!(
        r"\b(nyalakan|hidupkan|aktifkan|matikan|nonaktifkan|on|off)\b\s*(wifi|wi fi|wi-fi|bluetooth)\b|\b(wifi|wi fi|wi-fi|bluetooth)\b\s*(on|off)\b"
    )
    .captures(text)
    {
        let verb = m.get(1).or(m.get(4)).map_or("", |v| v.as_str());
        let device = m.get(2).or(m.get(3)).map_or("", |v| v.as_str());
        let what = if device.contains("blue") { "bluetooth" } else { "wifi" };
        let on = matches!(verb, "nyalakan" | "hidupkan" | "aktifkan" | "on");
        return quick(what, Some(if on { "on" } else { "off" }.into()), 0);
    }

    // Daya (setelah musik, supaya "matikan musik" tetap jeda lagu)
    if is(re!(r"\b(restart|reboot|mulai ulang|nyalakan ulang|restart laptop|restart komputer)\b")) {
        return Intent::Power("restart");
    }
    if is(re!(r"\b(matikan|shutdown|shut down|matiin)\b\s*(laptop|komputer|pc|windows)\b|^(shutdown|shut down)$")) {
        return Intent::Power("shutdown");
    }
    if is(re!(r"\b(kunci|lock)\b\s*(layar|laptop|komputer|pc|screen)?$")) {
        return Intent::Power("lock");
    }
    if is(re!(r"\b(tidurkan|sleep)\b\s*(laptop|komputer|pc)?$|\bmode tidur\b")) {
        return Intent::Power("sleep");
    }
    if is(re!(r"\b(keluar akun|sign out|log ?out)\b")) {
        return Intent::Power("signout");
    }

    // Fokus
    if is(re!(r"\b(mulai|start|ayo)\b.*\bfokus\b|\bfokus sekarang\b")) {
        return Intent::Focus("focus");
    }
    if is(re!(r"\b(jeda)\b.*\bfokus\b")) {
        return Intent::Focus("pause");
    }
    if is(re!(r"\b(berhenti|stop|selesai|akhiri)\b.*\bfokus\b")) {
        return Intent::Focus("stop");
    }

    // Timer
    if is(re!(r"\b(batalkan|batalin|hapus|stop|hentikan|matikan)\b.*\btimer\b")) {
        return Intent::TimerCancel;
    }
    if let Some(m) = re!(r"^(?:timer|setel timer|pasang timer|set timer|hitung mundur)\s+(.+)$").captures(text) {
        return Intent::Timer(m[1].to_string());
    }

    // Hitungan: "berapa 250 ribu kali 12", "hitung 15 persen dari 200 ribu"
    if let Some(m) = re!(r"^(?:berapa|hitung|hitungkan)\s+(.+)$").captures(text) {
        let e = re!(r"(\d+)\s*persen\s*dari\s*(\d+(?:\s*(?:ribu|juta|miliar))?)").replace_all(&m[1], "${2}*${1}%");
        let e = re!(r"(\d+(?:[.,]\d+)?)\s*ribu").replace_all(&e, "(${1}*1000)");
        let e = re!(r"(\d+(?:[.,]\d+)?)\s*juta").replace_all(&e, "(${1}*1000000)");
        let e = re!(r"(\d+(?:[.,]\d+)?)\s*miliar").replace_all(&e, "(${1}*1000000000)");
        let e = re!(r"\b(kali|dikali)\b").replace_all(&e, "*");
        let e = re!(r"\b(bagi|dibagi)\b").replace_all(&e, "/");
        let e = re!(r"\b(tambah|ditambah|plus)\b").replace_all(&e, "+");
        let e = re!(r"\b(kurang|dikurangi|minus)\b").replace_all(&e, "-");
        let e = re!(r"\bpersen\b").replace_all(&e, "%");
        let e = re!(r"\b(sama dengan|hasilnya)\b").replace_all(&e, "");
        if re!(r"\d").is_match(&e) && re!(r"[+\-*/%]").is_match(&e) {
            return Intent::Calc(e.into_owned());
        }
    }

    // Pengingat
    if let Some(m) = re!(r"^(?:ingatkan|ingetin|ingatin|reminder|set pengingat|buat pengingat)\b(.*)$").captures(text) {
        let (when, rest) = parse_when(&m[1], now);
        let title = Some(clean_title(&rest)).filter(|t| !t.is_empty()).unwrap_or_else(|| "Pengingat".into());
        let Some(when) = when else { return Intent::ReminderMissingTime };
        return Intent::Reminder {
            title: capitalize(&title),
            date: when.format("%Y-%m-%d").to_string(),
            time: format!("{:02}:{:02}", when.hour(), when.minute()),
            when,
        };
    }

    // Catatan / tugas
    if let Some(m) = re!(r"^(?:catat|tulis|tambah(?:kan)?\s+(?:tugas|catatan|todo)|catatan)\s+(.+)$").captures(text) {
        return Intent::Todo(capitalize(&m[1]));
    }

    // Kebiasaan: "sudah olahraga", "udah baca buku", "tandai jalan pagi selesai"
    if let Some(m) = re!(r"^(?:(?:aku|saya|gue)\s+)?(?:sudah|udah|tandai)\s+(.+?)(?:\s+(?:selesai|beres|done))?$").captures(text) {
        return Intent::Habit(m[1].to_string());
    }

    // Ambil teks dari layar (OCR)
    if is(re!(r"\b(ambil|salin|copy|baca)\b.*\b(teks|tulisan)\b|\bbaca layar\b|\bocr\b")) {
        return Intent::Ocr;
    }

    // Jadwal dari kalender
    if is(re!(r"\b(jadwal|agenda|rapat|meeting|acara)\b")) {
        return Intent::Agenda { tomorrow: is(re!(r"\bbesok\b")) };
    }

    // Sistem & internet
    if is(re!(r"\b(internet|koneksi|sinyal|online|offline)\b")) {
        return Intent::System("internet");
    }
    if is(re!(r"\b(cpu|prosesor|ram|memori|disk|hardisk|penyimpanan)\b|\b(status|kondisi)\s+(sistem|laptop|komputer|pc)\b")) {
        return Intent::System("resources");
    }

    // Peliharaan
    if is(re!(r"\b(beri|kasih|kasi)\b.*\bmakan\b|^(ayo )?makan( dulu)?$")) {
        return Intent::Feed;
    }
    if is(re!(r"^(main|ayo main|main yuk|ajak main)\b")) {
        return Intent::Play;
    }

    // Ringkasan hari ini
    if is(re!(r"\b(statistik|ringkasan|rekap)\b|\bngapain aja\b")) {
        return Intent::Stats;
    }

    // Pertanyaan
    if is(re!(r"\b(jam berapa|pukul berapa|waktu sekarang|sekarang jam)\b")) {
        return Intent::Time;
    }
    if is(re!(r"\b(tanggal berapa|hari apa|hari ini tanggal|tanggal hari ini)\b")) {
        return Intent::Date;
    }
    if is(re!(r"\b(cuaca|hujan|panas|gerah)\b")) {
        return Intent::Weather;
    }

    // Buka aplikasi / pengaturan
    if let Some(m) = re!(r"^(?:buka|bukain|bukakan|open|jalankan|jalanin|launch|start|nyalakan)\s+(?:aplikasi\s+)?(.+)$").captures(text) {
        let target = m[1].trim();
        if re!(r"^(pengaturan|setting|settings|setelan)( kapsul| zenopod)?$").is_match(target) {
            return Intent::Settings;
        }
        return match match_app(target, apps) {
            Some(app) => Intent::Open(app.clone()),
            None => Intent::OpenMissing(target.to_string()),
        };
    }

    if is(re!(r"^(halo|hai|hi|hello|selamat (pagi|siang|sore|malam)|assalamualaikum|apa kabar)\b")) {
        return Intent::Greet;
    }

    Intent::Unknown(text.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveDate;

    fn now() -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 10, 19).unwrap().and_hms_opt(14, 0, 0).unwrap()
    }

    fn apps() -> Vec<AppName> {
        vec![
            AppName { name: "Spotify".into(), priority: 0 },
            AppName { name: "Visual Studio Code".into(), priority: 1 },
            AppName { name: "Google Chrome".into(), priority: 1 },
        ]
    }

    fn p(text: &str) -> Intent {
        parse(text, &apps(), now())
    }

    #[test]
    fn normalisasi() {
        assert_eq!(normalize("Hei Zeno, tolong putar musik dong!"), "putar musik");
        assert_eq!(normalize("Ingatkan aku jam 17.30"), "ingatkan aku jam 17:30");
        assert_eq!(normalize("timer lima belas menit."), "timer 15 menit");
        assert_eq!(normalize("dua belas"), "12");
    }

    #[test]
    fn sapaan_dan_kosong() {
        assert_eq!(p("Halo Zeno"), Intent::Greet);
        assert_eq!(p("Zeno"), Intent::Empty);
        assert_eq!(p("selamat pagi"), Intent::Greet);
    }

    #[test]
    fn musik_dan_daya() {
        assert_eq!(p("lagu berikutnya"), Intent::Media("next"));
        assert_eq!(p("lagu sebelumnya"), Intent::Media("prev"));
        assert_eq!(p("matikan musik"), Intent::Media("pause"));
        assert_eq!(p("putar lagu"), Intent::Media("play"));
        assert_eq!(p("matikan laptop"), Intent::Power("shutdown"));
        assert_eq!(p("kunci layar"), Intent::Power("lock"));
        assert_eq!(p("restart"), Intent::Power("restart"));
        assert_eq!(p("mode tidur"), Intent::Power("sleep"));
        assert_eq!(p("sign out"), Intent::Power("signout"));
    }

    #[test]
    fn kontrol_cepat() {
        assert_eq!(p("volume 150"), Intent::Quick { what: "volume", value: Some("100".into()), delta: 0 });
        assert_eq!(p("naikkan volume"), Intent::Quick { what: "volume", value: None, delta: 10 });
        assert_eq!(p("bisukan"), Intent::Quick { what: "mute", value: Some("1".into()), delta: 0 });
        assert_eq!(p("kecerahan layar 40"), Intent::Quick { what: "brightness", value: Some("40".into()), delta: 0 });
        assert_eq!(p("redupkan layar"), Intent::Quick { what: "brightness", value: None, delta: -20 });
        assert_eq!(p("matikan wifi"), Intent::Quick { what: "wifi", value: Some("off".into()), delta: 0 });
        assert_eq!(p("bluetooth on"), Intent::Quick { what: "bluetooth", value: Some("on".into()), delta: 0 });
    }

    #[test]
    fn fokus_timer_hitung() {
        assert_eq!(p("mulai fokus"), Intent::Focus("focus"));
        assert_eq!(p("jeda fokus"), Intent::Focus("pause"));
        assert_eq!(p("batalkan timer"), Intent::TimerCancel);
        assert_eq!(p("timer sepuluh menit"), Intent::Timer("10 menit".into()));
        assert_eq!(p("berapa 250 ribu kali 12"), Intent::Calc("(250*1000) * 12".into()));
        assert_eq!(p("hitung 15 persen dari 200 ribu"), Intent::Calc("(200*1000)*15%".into()));
        assert_eq!(crate::features::ask::calc::evaluate("(200*1000)*15%"), Some(30_000.0));
    }

    #[test]
    fn pengingat() {
        match p("ingatkan aku rapat jam 3") {
            Intent::Reminder { title, date, time, .. } => {
                assert_eq!((title.as_str(), date.as_str(), time.as_str()), ("Rapat", "2026-10-19", "15:00"));
            }
            other => panic!("{other:?}"),
        }
        match p("ingatkan aku minum obat besok jam 8 pagi") {
            Intent::Reminder { title, date, time, .. } => {
                assert_eq!((title.as_str(), date.as_str(), time.as_str()), ("Minum obat", "2026-10-20", "08:00"));
            }
            other => panic!("{other:?}"),
        }
        match p("ingatkan angkat jemuran 10 menit lagi") {
            Intent::Reminder { time, .. } => assert_eq!(time, "14:10"),
            other => panic!("{other:?}"),
        }
        assert_eq!(p("ingatkan aku rapat"), Intent::ReminderMissingTime);
    }

    #[test]
    fn waktu_pengingat() {
        let (when, _) = parse_when("jam 1 siang", now());
        assert_eq!(when.unwrap().format("%Y-%m-%d %H:%M").to_string(), "2026-10-20 13:00");
        let (when, _) = parse_when("pukul 17:30", now());
        assert_eq!(when.unwrap().format("%H:%M").to_string(), "17:30");
        let (when, _) = parse_when("jam 11", now());
        assert_eq!(when.unwrap().format("%Y-%m-%d %H:%M").to_string(), "2026-10-19 23:00");
        assert_eq!(parse_when("jam 25", now()).0, None);
    }

    #[test]
    fn tugas_kebiasaan_dan_lainnya() {
        assert_eq!(p("catat beli susu"), Intent::Todo("Beli susu".into()));
        assert_eq!(p("aku sudah olahraga"), Intent::Habit("olahraga".into()));
        assert_eq!(p("tandai baca buku selesai"), Intent::Habit("baca buku".into()));
        assert_eq!(p("ambil teks"), Intent::Ocr);
        assert_eq!(p("jadwal besok"), Intent::Agenda { tomorrow: true });
        assert_eq!(p("internet aman?"), Intent::System("internet"));
        assert_eq!(p("kasih makan"), Intent::Feed);
        assert_eq!(p("main yuk"), Intent::Play);
        assert_eq!(p("jam berapa sekarang"), Intent::Time);
        assert_eq!(p("hari ini tanggal berapa"), Intent::Date);
        assert_eq!(p("cuaca hari ini"), Intent::Weather);
        assert!(matches!(p("siapa presiden pertama"), Intent::Unknown(_)));
    }

    #[test]
    fn buka_aplikasi() {
        assert_eq!(p("buka pengaturan"), Intent::Settings);
        assert_eq!(p("buka spotify"), Intent::Open(apps()[0].clone()));
        // Salah dengar whisper: kata perintah beda satu huruf + titik di akhir.
        assert_eq!(p("Bukas Spotify."), Intent::Open(apps()[0].clone()));
        assert_eq!(p("bukak spotify"), Intent::Open(apps()[0].clone()));
        assert_eq!(p("buka vs code"), Intent::OpenMissing("vs code".into()));
        assert_eq!(p("buka visual studio"), Intent::Open(apps()[1].clone()));
        assert_eq!(p("buka chrom"), Intent::Open(apps()[2].clone()));
        assert_eq!(p("buka photoshop"), Intent::OpenMissing("photoshop".into()));
        assert_eq!(match_app("spotfy", &apps()).map(|a| a.name.as_str()), Some("Spotify"));
    }
}
