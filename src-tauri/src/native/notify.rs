// Notifikasi Windows (Pusat Pemberitahuan) lewat UserNotificationListener.

use super::{winrt, Out};
use serde_json::json;
use std::collections::HashSet;
use windows::core::{Interface, Result};
use windows::Foundation::Size;
use windows::UI::Notifications::Management::{UserNotificationListener, UserNotificationListenerAccessStatus};
use windows::UI::Notifications::{KnownNotificationBindings, NotificationKinds};

pub struct Notify {
    listener: Option<UserNotificationListener>,
    last_ids: Option<String>,
    sent_icons: HashSet<String>,
}

impl Notify {
    pub fn new(out: &Out) -> Self {
        let mut listener = UserNotificationListener::Current().ok();
        if let Some(l) = &listener {
            let access = l.RequestAccessAsync().and_then(|op| op.join());
            if access != Ok(UserNotificationListenerAccessStatus::Allowed) {
                let name = match access {
                    Ok(UserNotificationListenerAccessStatus::Denied) => "Denied",
                    _ => "Unspecified",
                };
                out.send("notifications", json!({ "access": name, "items": [] }));
                listener = None;
            }
        }
        Notify { listener, last_ids: None, sent_icons: HashSet::new() }
    }

    pub fn emit(&mut self, out: &Out, force: bool) -> Result<()> {
        let Some(listener) = &self.listener else { return Ok(()) };
        let list: Vec<_> = listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()?.into_iter().collect();
        let ids = list.iter().filter_map(|n| n.Id().ok()).map(|id| id.to_string()).collect::<Vec<_>>().join(",");
        if !force && self.last_ids.as_deref() == Some(ids.as_str()) {
            return Ok(());
        }
        self.last_ids = Some(ids);
        let mut items = Vec::new();
        for n in list.iter().skip(list.len().saturating_sub(30)) {
            let info = n.AppInfo()?;
            let app = info.AppUserModelId().map(|s| s.to_string()).unwrap_or_default();
            let display = info.DisplayInfo()?;
            if !app.is_empty() && self.sent_icons.insert(app.clone()) {
                let logo = display.GetLogo(Size { Width: 64.0, Height: 64.0 }).ok().and_then(|l| l.cast().ok());
                if let Some(icon) = winrt::read_image(logo) {
                    out.send("icon", json!({ "app": app, "data": icon }));
                }
            }
            let mut texts = Vec::new();
            if let Ok(binding) = n.Notification()?.Visual()?.GetBinding(&KnownNotificationBindings::ToastGeneric()?) {
                for t in binding.GetTextElements()? {
                    texts.push(t.Text()?.to_string());
                }
            }
            items.push(json!({
                "id": n.Id()?,
                "app": app,
                "appName": display.DisplayName()?.to_string(),
                "title": texts.first().cloned().unwrap_or_default(),
                "body": texts.iter().skip(1).cloned().collect::<Vec<_>>().join("\n"),
                "time": winrt::unix_ms(n.CreationTime()?),
            }));
        }
        out.send("notifications", json!({ "access": "Allowed", "items": items }));
        Ok(())
    }

    pub fn dismiss(&self, id: u32) -> Result<()> {
        if let Some(listener) = &self.listener {
            listener.RemoveNotification(id)?;
        }
        Ok(())
    }

    // ClearNotifications() kadang tidak berbuat apa-apa untuk aplikasi desktop: hapus satu per satu juga.
    pub fn clear(&mut self, out: &Out) -> Result<()> {
        let Some(listener) = &self.listener else { return Ok(()) };
        let _ = listener.ClearNotifications();
        for n in listener.GetNotificationsAsync(NotificationKinds::Toast)?.join()? {
            let _ = listener.RemoveNotification(n.Id()?);
        }
        self.emit(out, true)
    }
}
