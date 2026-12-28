// Ambil teks dari gambar (OCR bawaan Windows, offline). File gambar sementara dihapus setelahnya.

use super::Out;
use serde_json::json;
use windows::core::{Result, HSTRING};
use windows::Graphics::Imaging::BitmapDecoder;
use windows::Media::Ocr::OcrEngine;
use windows::Storage::{FileAccessMode, StorageFile};

fn recognize(file: &str) -> Result<Option<(String, String)>> {
    let engine = match OcrEngine::TryCreateFromUserProfileLanguages() {
        Ok(engine) => Some(engine),
        Err(_) => match OcrEngine::AvailableRecognizerLanguages()?.into_iter().next() {
            Some(lang) => OcrEngine::TryCreateFromLanguage(&lang).ok(),
            None => None,
        },
    };
    let Some(engine) = engine else { return Ok(None) };
    let sf = StorageFile::GetFileFromPathAsync(&HSTRING::from(file))?.join()?;
    let stream = sf.OpenAsync(FileAccessMode::Read)?.join()?;
    let bitmap = BitmapDecoder::CreateAsync(&stream)?.join()?.GetSoftwareBitmapAsync()?.join()?;
    let result = engine.RecognizeAsync(&bitmap)?.join()?;
    let lines: Vec<String> = result.Lines()?.into_iter().filter_map(|l| l.Text().ok()).map(|t| t.to_string()).collect();
    let lang = engine.RecognizerLanguage()?.LanguageTag()?.to_string();
    Ok(Some((lines.join("\n"), lang)))
}

pub fn read(out: &Out, id: &str, file: &str) {
    match recognize(file) {
        Ok(Some((text, lang))) => out.send("ocr", json!({ "id": id, "text": text, "lang": lang })),
        Ok(None) => out.send("ocr", json!({ "id": id, "error": "no-language" })),
        Err(error) => out.send("ocr", json!({ "id": id, "error": error.message().to_string() })),
    }
    let _ = std::fs::remove_file(file);
}
