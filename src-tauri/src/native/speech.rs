// Suara Zeno (TTS bawaan Windows): daftar suara & teks → WAV (data URL), diputar oleh island.

use super::{winrt, Out};
use base64::Engine;
use serde_json::{json, Value};
use windows::core::{Interface, Result, HSTRING};
use windows::Media::SpeechSynthesis::SpeechSynthesizer;

pub struct Speech {
    synth: Option<SpeechSynthesizer>,
}

impl Speech {
    pub fn new() -> Self {
        Speech { synth: SpeechSynthesizer::new().ok() }
    }

    pub fn voices(&self, out: &Out) -> Result<()> {
        let voices: Vec<Value> = SpeechSynthesizer::AllVoices()?
            .into_iter()
            .map(|v| {
                json!({
                    "id": v.Id().map(|s| s.to_string()).unwrap_or_default(),
                    "name": v.DisplayName().map(|s| s.to_string()).unwrap_or_default(),
                    "lang": v.Language().map(|s| s.to_string()).unwrap_or_default(),
                    "female": v.Gender().is_ok_and(|g| g == windows::Media::SpeechSynthesis::VoiceGender::Female),
                })
            })
            .collect();
        out.send("voices", json!({ "voices": voices }));
        Ok(())
    }

    // payload = base64 JSON { text, voice?, rate?, pitch? }
    pub fn speak(&self, out: &Out, id: &str, payload: &str) -> Result<()> {
        let Some(synth) = &self.synth else { return Ok(()) };
        let Some(request) = base64::engine::general_purpose::STANDARD
            .decode(payload)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        else {
            return Ok(());
        };
        if let Some(voice_id) = request["voice"].as_str() {
            if let Some(voice) = SpeechSynthesizer::AllVoices()?.into_iter().find(|v| v.Id().is_ok_and(|i| i == voice_id)) {
                synth.SetVoice(&voice)?;
            }
        }
        let options = synth.Options()?;
        if let Some(rate) = request["rate"].as_f64() {
            options.SetSpeakingRate(rate)?;
        }
        if let Some(pitch) = request["pitch"].as_f64() {
            options.SetAudioPitch(pitch)?;
        }
        let text = request["text"].as_str().unwrap_or("");
        let stream = synth.SynthesizeTextToStreamAsync(&HSTRING::from(text))?.join()?;
        let bytes = winrt::read_all(&stream.cast()?)?;
        out.send("speech", json!({ "id": id, "data": winrt::data_url("audio/wav", &bytes) }));
        Ok(())
    }
}
