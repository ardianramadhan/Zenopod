// "Ok Zeno" / "Halo Zeno": pengenal suara bawaan Windows (SAPI 5, mesin desktop en-US, offline) mendengarkan
// terus, hanya untuk daftar frasa panggilan di bawah, jadi ringan dan tidak menyalin ucapan lain. Tiap frasa
// yang tertangkap dikirim sebagai pesan "wake" { text, confidence, raw }; features/voice.rs yang memutuskan
// (kepekaan, mode game, rapat, dsb.), membalas "Iya …", lalu island merekam perintahnya (whisper).
// (Pengenal WinRT Windows.Media.SpeechRecognition tidak bisa dipakai aplikasi desktop tanpa paket: "Internal
// Speech Error"; SAPI in-process bisa.) Thread sendiri memegang pengenal; set(true/false) menyalakan / mematikannya.

use super::Out;
use serde_json::json;
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};
use tauri::AppHandle;
use windows::core::{Interface, HSTRING, PWSTR};
use windows::Win32::Media::Speech::{
    ISpRecoContext, ISpRecoGrammar, ISpRecoResult, ISpRecognizer, SpInprocRecognizer, SpMMAudioIn, SPEI_RECOGNITION, SPEI_RESERVED1, SPEI_RESERVED2,
    SPET_LPARAM_IS_OBJECT, SPEVENT, SPLO_STATIC, SPRAF_Active, SPRAF_TopLevel, SPRS_ACTIVE, SPSTATEHANDLE, SPWT_LEXICAL,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoTaskMemFree, CLSCTX_ALL, COINIT_APARTMENTTHREADED};

// Mesin pengenal desktop di laptop ini berbahasa Inggris (en-US). Tata bahasanya: satu kata sapaan, lalu
// "Zeno". Kata Indonesia diberi lafal sendiri ("/tampilan/leksikal/fonem;", fonem SAPI en-US), dan "Zeno"
// punya dua lafal: Indonesia "ZE-no" dan Inggris "ZII-no", supaya logat apa pun tertangkap.
const GREETINGS: [&str; 10] = [
    "ok",
    "okay",
    "hello",
    "hey",
    "hi",
    "/oke/oke/ow k ey;",
    "/okey/okey/ow k ey;",
    "/halo/halo/h aa l ow;",
    "/hallo/hallo/h ah l ow;",
    "/hai/hai/h ay;",
];
const NAMES: [&str; 3] = ["zeno", "/zeno/zeno/z eh n ow;", "/zeno/zeno/z iy n ow;"];

// (menyala, pakai pembanding dikte). Kepekaan "tinggi" tanpa pembanding: paling peka, sesekali salah panggil.
static CONTROL: OnceLock<Mutex<Sender<(bool, bool)>>> = OnceLock::new();

pub fn set(on: bool, competitor: bool) {
    if let Some(tx) = CONTROL.get() {
        let _ = tx.lock().unwrap().send((on, competitor));
    }
}

// Grammar panggilan dan pembandingnya (dikte bebas). Tanpa pembanding, pengenal "memaksa" ucapan apa pun
// (obrolan, video, musik) agar cocok dengan satu-satunya kalimat yang ia tahu, jadi Zeno sering terpanggil
// sendiri. Dengan dikte aktif, ucapan biasa dimenangkan dikte dan diabaikan.
const WAKE_GRAMMAR: u64 = 1;
const DICTATION_GRAMMAR: u64 = 2;

// Hasil dikte yang tetap dianggap panggilan (pengenal kadang menuliskannya sebagai dikte).
fn dictated_wake(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    let greeting = ["ok", "okay", "oke", "okey", "hello", "halo", "hallo", "hey", "hi", "hai"];
    words.windows(2).any(|w| greeting.contains(&w[0]) && near_zeno(w[1]))
}

// Nama yang dituliskan dikte dengan ejaan meleset: "xeno", "zino", "jeno", "zena", "zeeno" (beda ≤ 1 huruf).
fn near_zeno(word: &str) -> bool {
    const NAME: &[u8] = b"zeno";
    // Kata umum yang juga mirip ("okay zero", "hey zen") bukan panggilan.
    if ["zero", "zen", "zed", "seen", "keno"].contains(&word) {
        return false;
    }
    let w = word.as_bytes();
    if !(3..=6).contains(&w.len()) {
        return false;
    }
    let mut prev: Vec<usize> = (0..=NAME.len()).collect();
    for i in 1..=w.len() {
        let mut row = vec![i; NAME.len() + 1];
        for j in 1..=NAME.len() {
            row[j] = (prev[j] + 1).min(row[j - 1] + 1).min(prev[j - 1] + usize::from(w[i - 1] != NAME[j - 1]));
        }
        prev = row;
    }
    prev[NAME.len()] <= 1
}

// Pengenal yang sedang mendengarkan (urutan lepas: tata bahasa, konteks, lalu pengenal).
struct Listener {
    _dictation: Option<ISpRecoGrammar>,
    _grammar: ISpRecoGrammar,
    context: ISpRecoContext,
    _recognizer: ISpRecognizer,
}

pub fn start(app: AppHandle) {
    let (tx, rx) = channel::<(bool, bool)>();
    let _ = CONTROL.set(Mutex::new(tx));
    thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        }
        run(&Out { app }, &rx);
    });
}

fn run(out: &Out, rx: &Receiver<(bool, bool)>) {
    let mut want = false;
    let mut competitor = true;
    let mut listener: Option<Listener> = None;
    let mut last_try: Option<Instant> = None;
    loop {
        loop {
            match rx.try_recv() {
                Ok((on, with_dictation)) => {
                    // Ganti mode = pengenal disusun ulang.
                    if with_dictation != competitor {
                        listener = None;
                    }
                    competitor = with_dictation;
                    want = on;
                    last_try = None;
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => return,
            }
        }
        if !want {
            listener = None;
            thread::sleep(Duration::from_millis(400));
            continue;
        }
        let Some(active) = &listener else {
            // Gagal mulai (mis. tanpa mikrofon): coba lagi paling sering tiap 15 detik.
            if last_try.is_some_and(|t| t.elapsed() < Duration::from_secs(15)) {
                thread::sleep(Duration::from_millis(400));
                continue;
            }
            last_try = Some(Instant::now());
            match unsafe { listen(competitor) } {
                Ok(l) => {
                    listener = Some(l);
                    out.send("wake-status", json!({ "ok": true }));
                }
                Err(error) => {
                    eprintln!("[zenopod] panggilan suara gagal dimulai: {error}");
                    out.send("wake-status", json!({ "ok": false, "error": error.message().to_string() }));
                }
            }
            continue;
        };
        // Tunggu kejadian dari pengenal (≤ 400 ms supaya perintah nyala/mati tetap cepat terbaca).
        unsafe {
            let _ = active.context.WaitForNotifyEvent(400);
            drain(out, &active.context);
        }
    }
}

unsafe fn listen(competitor: bool) -> windows::core::Result<Listener> {
    unsafe {
        let recognizer: ISpRecognizer = CoCreateInstance(&SpInprocRecognizer, None, CLSCTX_ALL)?;
        // Mikrofon bawaan Windows (perangkat rekam default).
        let audio: windows::core::IUnknown = CoCreateInstance(&SpMMAudioIn, None, CLSCTX_ALL)?;
        recognizer.SetInput(&audio, true)?;
        let context = recognizer.CreateRecoContext()?;
        context.SetNotifyWin32Event()?;
        let flag = |e: i32| 1u64 << e;
        let interest = flag(SPEI_RECOGNITION.0) | flag(SPEI_RESERVED1.0) | flag(SPEI_RESERVED2.0);
        context.SetInterest(interest, interest)?;
        let grammar = context.CreateGrammar(WAKE_GRAMMAR)?;
        let mut start = SPSTATEHANDLE::default();
        grammar.GetRule(&HSTRING::from("wake"), 0, (SPRAF_TopLevel.0 | SPRAF_Active.0) as u32, true, &mut start)?;
        // sapaan → (tengah) → Zeno → selesai. Pemisah kosong: tiap entri satu kata (lafal berisi spasi).
        let mut middle = SPSTATEHANDLE::default();
        grammar.CreateNewState(start, &mut middle)?;
        let none = windows::core::PCWSTR::null();
        for word in GREETINGS {
            grammar.AddWordTransition(start, middle, &HSTRING::from(word), none, SPWT_LEXICAL, 1.0, std::ptr::null())?;
        }
        for word in NAMES {
            grammar.AddWordTransition(middle, SPSTATEHANDLE::default(), &HSTRING::from(word), none, SPWT_LEXICAL, 1.0, std::ptr::null())?;
        }
        grammar.Commit(0)?;
        grammar.SetRuleState(&HSTRING::from("wake"), std::ptr::null_mut(), SPRS_ACTIVE)?;
        let dictation = if competitor {
            let dictation = context.CreateGrammar(DICTATION_GRAMMAR)?;
            dictation.LoadDictation(windows::core::PCWSTR::null(), SPLO_STATIC)?;
            dictation.SetDictationState(SPRS_ACTIVE)?;
            Some(dictation)
        } else {
            None
        };
        Ok(Listener { _dictation: dictation, _grammar: grammar, context, _recognizer: recognizer })
    }
}

// Ambil semua kejadian yang menunggu; tiap frasa dikenali dikirim beserta tingkat keyakinannya.
unsafe fn drain(out: &Out, context: &ISpRecoContext) {
    unsafe {
        loop {
            let mut event = SPEVENT::default();
            let mut fetched = 0u32;
            if context.GetEvents(1, &mut event, &mut fetched).is_err() || fetched == 0 {
                return;
            }
            let id = event._bitfield & 0xffff;
            let lparam_type = (event._bitfield >> 16) & 0xffff;
            if lparam_type != SPET_LPARAM_IS_OBJECT.0 || event.lParam.0 == 0 {
                continue;
            }
            // lParam = objek hasil (sudah di-AddRef untuk kita): dilepas saat `result` keluar lingkup.
            let result = ISpRecoResult::from_raw(event.lParam.0 as *mut _);
            if id != SPEI_RECOGNITION.0 {
                continue;
            }
            let mut text = PWSTR::null();
            if result.GetText(u32::MAX, u32::MAX, true, &mut text, None).is_err() || text.is_null() {
                continue;
            }
            let heard = text.to_string().unwrap_or_default();
            CoTaskMemFree(Some(text.0 as _));
            let (grammar, confidence, raw) = match result.GetPhrase() {
                Ok(phrase) if !phrase.is_null() => {
                    let rule = &(*phrase).Base.Rule;
                    let level = match rule.Confidence {
                        1 => "high",
                        0 => "medium",
                        _ => "low",
                    };
                    let raw = rule.SREngineConfidence as f64;
                    let grammar = (*phrase).Base.ullGrammarID;
                    CoTaskMemFree(Some(phrase as _));
                    (grammar, level, raw)
                }
                _ => (0, "low", 0.0),
            };
            // Dikte = ucapan biasa, kecuali bunyinya memang panggilan ("OK Xeno").
            if grammar != WAKE_GRAMMAR && !dictated_wake(&heard) {
                continue;
            }
            out.send("wake", json!({ "text": heard, "confidence": confidence, "raw": raw }));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::dictated_wake;

    #[test]
    fn recognizes_wake_in_dictation() {
        assert!(dictated_wake("OK Xeno"));
        assert!(dictated_wake("Hey Zena"));
        assert!(dictated_wake("okay jeno"));
        assert!(!dictated_wake("okay zero"));
        assert!(dictated_wake("hello Zino."));
        assert!(!dictated_wake("okay so we need to go"));
        assert!(!dictated_wake("Zeno is here"));
    }
}
