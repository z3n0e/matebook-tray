// SPDX-License-Identifier: GPL-3.0-or-later
//! Error pop-ups through the freedesktop Desktop Notifications specification
//! (`org.freedesktop.Notifications.Notify` on the session bus). Cinnamon
//! implements it natively.

use std::collections::HashMap;

use zbus::blocking::Connection;
use zbus::zvariant::Value;

#[derive(Default)]
pub struct Notifier {
    conn: Option<Connection>,
    last_id: u32,
}

impl Notifier {
    pub fn error(&mut self, summary: &str, body: &str) {
        if let Err(e) = self.send(summary, body) {
            crate::warn!("could not show notification: {e}");
        }
    }

    fn send(&mut self, summary: &str, body: &str) -> zbus::Result<()> {
        if self.conn.is_none() {
            self.conn = Some(Connection::session()?);
        }
        let conn = self.conn.as_ref().expect("connection just set");
        let hints: HashMap<&str, Value> = HashMap::from([("urgency", Value::U8(1))]);
        let reply = conn.call_method(
            Some("org.freedesktop.Notifications"),
            "/org/freedesktop/Notifications",
            Some("org.freedesktop.Notifications"),
            "Notify",
            &(
                "matebook-tray",
                self.last_id, // replace the previous error instead of stacking
                "dialog-warning",
                summary,
                body,
                Vec::<&str>::new(),
                hints,
                8000i32,
            ),
        )?;
        self.last_id = reply.body().deserialize()?;
        Ok(())
    }
}
