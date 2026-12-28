// Musik yang sedang diputar (Spotify, browser, pemutar lain) lewat Global System Media Transport Controls.

use super::{winrt, Out};
use serde_json::{json, Value};
use windows::core::Result;
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};

pub struct Media {
    manager: Option<Manager>,
    last_key: Option<String>,
    last_art: Option<String>,
    art_tries: u32,
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Closed => "Closed",
        Status::Opened => "Opened",
        Status::Changing => "Changing",
        Status::Stopped => "Stopped",
        Status::Playing => "Playing",
        Status::Paused => "Paused",
        _ => "Unknown",
    }
}

impl Media {
    pub fn new() -> Self {
        let manager = Manager::RequestAsync().and_then(|op| op.join()).ok();
        Media { manager, last_key: None, last_art: None, art_tries: 0 }
    }

    pub fn emit(&mut self, out: &Out, force: bool) -> Result<()> {
        let Some(manager) = &self.manager else { return Ok(()) };
        let Ok(session) = manager.GetCurrentSession() else {
            if force || self.last_key.as_deref() != Some("none") {
                self.last_key = Some("none".into());
                out.send("media", json!({ "playing": false, "title": null }));
            }
            return Ok(());
        };
        let props = session.TryGetMediaPropertiesAsync()?.join()?;
        let status = status_name(session.GetPlaybackInfo()?.PlaybackStatus()?);
        let timeline = session.GetTimelineProperties()?;
        let duration = (timeline.EndTime()?.Duration - timeline.StartTime()?.Duration) / 10_000;
        let app = session.SourceAppUserModelId()?.to_string();
        let (title, artist) = (props.Title()?.to_string(), props.Artist()?.to_string());
        let updated = timeline.LastUpdatedTime()?;
        let track = format!("{app}|{title}|{artist}");
        let key = format!("{track}|{status}|{}|{duration}", updated.UniversalTime);
        let same_track = self.last_key.as_ref().is_some_and(|k| k.starts_with(&format!("{track}|")));
        // Sampul kadang baru tersedia beberapa detik setelah lagu berganti: coba lagi beberapa kali.
        let retry_art = same_track && self.last_art.is_none() && self.art_tries < 6;
        if !force && Some(&key) == self.last_key.as_ref() && !retry_art {
            return Ok(());
        }
        if !same_track || force || retry_art {
            self.art_tries = if same_track { self.art_tries + 1 } else { 0 };
            self.last_art = winrt::read_image(props.Thumbnail().ok());
            if retry_art && !force && Some(&key) == self.last_key.as_ref() && self.last_art.is_none() {
                return Ok(());
            }
        }
        self.last_key = Some(key);
        let timed = |v: Value| if duration > 0 { v } else { Value::Null };
        out.send(
            "media",
            json!({
                "app": app,
                "title": title,
                "artist": artist,
                "playing": status == "Playing",
                "status": status,
                "art": self.last_art,
                "duration": timed(json!(duration)),
                "position": timed(json!(timeline.Position()?.Duration / 10_000)),
                "positionAt": timed(json!(winrt::unix_ms(updated))),
            }),
        );
        Ok(())
    }

    pub fn command(&mut self, out: &Out, cmd: &str, arg: &str) -> Result<()> {
        let Some(manager) = &self.manager else { return Ok(()) };
        let Ok(session) = manager.GetCurrentSession() else { return Ok(()) };
        match cmd {
            "toggle" => {
                session.TryTogglePlayPauseAsync()?.join()?;
            }
            "next" => {
                session.TrySkipNextAsync()?.join()?;
            }
            "prev" => {
                session.TrySkipPreviousAsync()?.join()?;
            }
            "seek" => {
                let ms: i64 = arg.parse().unwrap_or(0);
                session.TryChangePlaybackPositionAsync(ms * 10_000)?.join()?;
                std::thread::sleep(std::time::Duration::from_millis(150));
                self.emit(out, true)?;
            }
            _ => {}
        }
        Ok(())
    }
}
