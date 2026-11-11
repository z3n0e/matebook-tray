// SPDX-License-Identifier: GPL-3.0-or-later
//! StatusNotifierItem tray icon.
//!
//! Threading model (fixes the data races of the Go applet):
//! * the ksni service thread owns `App` and only *reads* the hardware;
//! * a single worker thread (the caller of [`run`]) performs every write,
//!   so slow driver calls (up to ~1 s with the battery_reset quirk) never
//!   freeze the menu, and writes are naturally serialised;
//! * the worker also polls the hardware so changes made elsewhere (Fn+Esc,
//!   TLP, the boot-time reinstate service) show up without a click.

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::Duration;

use ksni::blocking::TrayMethods;
use ksni::menu::{CheckmarkItem, RadioGroup, RadioItem, StandardItem, SubMenu};
use ksni::{Category, MenuItem, OfflineReason, Status, ToolTip};

use crate::hw::{Hardware, MAX_KBD_TIMEOUT, Mode, Snapshot, Thresholds};
use crate::i18n::Strings;
use crate::notify::Notifier;
use crate::{autostart, error, info, warn};

const ICON_ON: &str = "matebook-tray-symbolic";
const ICON_OFF: &str = "matebook-tray-off-symbolic";
/// Standard freedesktop names used when our icons are not installed.
const FALLBACK_ON: &str = "battery-good-charging-symbolic";
const FALLBACK_OFF: &str = "battery-full-symbolic";
const KBD_PRESETS: [u32; 6] = [0, 10, 30, 60, 300, 600];

enum Cmd {
    Thresholds(Thresholds),
    FnLock(bool),
    KbdTimeout(u32),
    Autostart(bool),
    Quit,
}

pub struct Options {
    pub persist: bool,
    pub interval: Duration,
}

struct App {
    s: &'static Strings,
    hw: Arc<Hardware>,
    snap: Snapshot,
    busy: bool,
    autostart: bool,
    persist: bool,
    icons_installed: bool,
    tx: mpsc::Sender<Cmd>,
}

impl App {
    fn send(&mut self, cmd: Cmd) {
        if !matches!(cmd, Cmd::Quit | Cmd::Autostart(_)) {
            self.busy = true;
        }
        let _ = self.tx.send(cmd);
    }

    fn thresholds_label(&self) -> Option<String> {
        let s = self.s;
        let th = self.snap.thresholds.as_ref()?;
        Some(match th {
            Ok(t) if t.is_off() => format!("{}: {}", s.protection, s.off),
            Ok(t) => format!(
                "{}: {} ({}–{}%)",
                s.protection,
                s.mode(t.mode()),
                t.start(),
                t.end()
            ),
            Err(_) => format!("{}: {}", s.protection, s.unavailable),
        })
    }

    fn fn_lock_label(&self) -> Option<String> {
        let s = self.s;
        Some(match self.snap.fn_lock.as_ref()? {
            Ok(true) => format!("Fn-Lock: {}", s.lock_on),
            Ok(false) => format!("Fn-Lock: {}", s.lock_off),
            Err(_) => format!("Fn-Lock: {}", s.unavailable),
        })
    }

    fn battery_menu(&self, m: &mut Vec<MenuItem<Self>>) {
        let s = self.s;
        let Some(th) = &self.snap.thresholds else {
            return;
        };
        let writable = self.hw.thresholds.as_ref().is_some_and(|f| f.writable);
        let enabled = writable && !self.busy;
        let label = if self.busy {
            s.applying.to_owned()
        } else {
            self.thresholds_label().unwrap_or_default()
        };
        m.push(info_item(label));

        let current = th.as_ref().ok().copied();
        let custom_idx = Thresholds::PRESETS.len();
        let selected = match current {
            Some(t) => Thresholds::PRESETS
                .iter()
                .position(|(_, p)| *p == t)
                .unwrap_or(custom_idx),
            None => usize::MAX, // nothing selected
        };
        let mut options: Vec<RadioItem> = Thresholds::PRESETS
            .iter()
            .map(|(mode, t)| RadioItem {
                label: match mode {
                    Mode::Off => s.off.to_owned(),
                    _ => format!("{} ({}–{}%)", s.mode(*mode), t.start(), t.end()),
                },
                enabled,
                ..Default::default()
            })
            .collect();
        options.push(RadioItem {
            label: current.map_or_else(
                || s.custom.to_owned(),
                |t| format!("{} ({}–{}%)", s.custom, t.start(), t.end()),
            ),
            enabled: false,
            visible: selected == custom_idx,
            ..Default::default()
        });
        m.push(
            RadioGroup {
                selected,
                select: Box::new(|app: &mut Self, i| {
                    if let Some((_, t)) = Thresholds::PRESETS.get(i) {
                        app.send(Cmd::Thresholds(*t));
                    }
                }),
                options,
            }
            .into(),
        );

        if let Some(t) = current {
            m.push(
                SubMenu {
                    label: s.custom_menu.into(),
                    enabled,
                    submenu: vec![
                        threshold_submenu(s.start_menu, t, true),
                        threshold_submenu(s.end_menu, t, false),
                    ],
                    ..Default::default()
                }
                .into(),
            );
        }
        if !writable {
            m.push(info_item(s.read_only.into()));
        } else if self.persist && self.hw.persist_thresholds.is_none() {
            m.push(info_item(s.not_persistent.into()));
        }
        m.push(MenuItem::Separator);
    }

    fn fn_lock_menu(&self, m: &mut Vec<MenuItem<Self>>) {
        let Some(fl) = &self.snap.fn_lock else { return };
        let writable = self.hw.fn_lock.as_ref().is_some_and(|f| f.writable);
        match fl {
            Ok(on) => m.push(
                CheckmarkItem {
                    label: self.s.fn_lock.into(),
                    checked: *on,
                    enabled: writable && !self.busy,
                    activate: Box::new(|app: &mut Self| {
                        if let Some(Ok(on)) = app.snap.fn_lock {
                            app.send(Cmd::FnLock(!on));
                        }
                    }),
                    ..Default::default()
                }
                .into(),
            ),
            Err(_) => m.push(info_item(self.fn_lock_label().unwrap_or_default())),
        }
    }

    fn kbd_menu(&self, m: &mut Vec<MenuItem<Self>>) {
        let s = self.s;
        let Some(Ok(cur)) = self.snap.kbd_timeout else {
            return;
        };
        let writable = self.hw.kbd_timeout.as_ref().is_some_and(|f| f.writable);
        let mut values = KBD_PRESETS.to_vec();
        if !values.contains(&cur) {
            values.push(cur);
            values.sort_unstable();
        }
        let selected = values.iter().position(|v| *v == cur).unwrap_or(usize::MAX);
        let options = values
            .iter()
            .map(|v| RadioItem {
                label: if *v == 0 {
                    s.always_on.into()
                } else {
                    format!("{v} s")
                },
                ..Default::default()
            })
            .collect();
        m.push(
            SubMenu {
                label: s.kbd_menu.into(),
                enabled: writable && !self.busy,
                submenu: vec![
                    RadioGroup {
                        selected,
                        select: Box::new(move |app: &mut Self, i| {
                            if let Some(v) = values.get(i).filter(|v| **v <= MAX_KBD_TIMEOUT) {
                                app.send(Cmd::KbdTimeout(*v));
                            }
                        }),
                        options,
                    }
                    .into(),
                ],
                ..Default::default()
            }
            .into(),
        );
    }
}

/// The SNI spec allows basic markup in tooltips and Cinnamon parses it as
/// Pango markup, so plain text must be escaped.
fn markup_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn info_item<T>(label: String) -> MenuItem<T> {
    StandardItem {
        label,
        enabled: false,
        ..Default::default()
    }
    .into()
}

/// Radio list of 5 % steps for the start (or end) threshold. Values that
/// would make the pair invalid are shown but disabled.
fn threshold_submenu(label: &str, t: Thresholds, is_start: bool) -> MenuItem<App> {
    let current = if is_start { t.start() } else { t.end() };
    // Useful ranges only (Off is a preset): keeps the submenus short.
    let range = if is_start { 20..=95 } else { 50..=100 };
    let mut values: Vec<u8> = range.step_by(5).collect();
    if !values.contains(&current) {
        values.push(current);
        values.sort_unstable();
    }
    let pair = move |v: u8| {
        if is_start {
            Thresholds::new(v.into(), t.end().into())
        } else {
            Thresholds::new(t.start().into(), v.into())
        }
    };
    let options = values
        .iter()
        .map(|v| RadioItem {
            label: format!("{v}%"),
            enabled: pair(*v).is_ok(),
            ..Default::default()
        })
        .collect();
    let selected = values
        .iter()
        .position(|v| *v == current)
        .unwrap_or(usize::MAX);
    SubMenu {
        label: label.into(),
        submenu: vec![
            RadioGroup {
                selected,
                select: Box::new(move |app: &mut App, i| {
                    if let Some(Ok(new)) = values.get(i).map(|v| pair(*v)) {
                        app.send(Cmd::Thresholds(new));
                    }
                }),
                options,
            }
            .into(),
        ],
        ..Default::default()
    }
    .into()
}

impl ksni::Tray for App {
    // Left click opens the menu, like other Cinnamon status icons.
    const MENU_ON_ACTIVATE: bool = true;

    fn id(&self) -> String {
        env!("CARGO_PKG_NAME").into()
    }

    fn title(&self) -> String {
        self.s.app_name.into()
    }

    fn category(&self) -> Category {
        Category::Hardware
    }

    fn status(&self) -> Status {
        Status::Active
    }

    fn icon_name(&self) -> String {
        let on = matches!(self.snap.thresholds, Some(Ok(t)) if !t.is_off());
        match (self.icons_installed, on) {
            (true, true) => ICON_ON,
            (true, false) => ICON_OFF,
            (false, true) => FALLBACK_ON,
            (false, false) => FALLBACK_OFF,
        }
        .into()
    }

    fn tool_tip(&self) -> ToolTip {
        let lines: Vec<String> = [self.thresholds_label(), self.fn_lock_label()]
            .into_iter()
            .flatten()
            .collect();
        ToolTip {
            icon_name: "matebook-tray".into(),
            title: markup_escape(self.s.app_name),
            description: markup_escape(&lines.join("\n")),
            ..Default::default()
        }
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        let mut m = Vec::new();
        self.battery_menu(&mut m);
        let before = m.len();
        self.fn_lock_menu(&mut m);
        self.kbd_menu(&mut m);
        if m.len() > before {
            m.push(MenuItem::Separator);
        }
        m.push(
            CheckmarkItem {
                label: self.s.autostart.into(),
                checked: self.autostart,
                activate: Box::new(|app: &mut Self| {
                    let want = !app.autostart;
                    app.send(Cmd::Autostart(want));
                }),
                ..Default::default()
            }
            .into(),
        );
        m.push(
            StandardItem {
                label: self.s.quit.into(),
                icon_name: "application-exit".into(),
                activate: Box::new(|app: &mut Self| app.send(Cmd::Quit)),
                ..Default::default()
            }
            .into(),
        );
        m
    }

    /// Fresh values every time the menu opens (cheap sysfs reads).
    fn menu_about_to_show(&mut self) {
        if !self.busy {
            self.snap = self.hw.snapshot();
        }
    }

    fn watcher_offline(&self, reason: OfflineReason) -> bool {
        // Keep running: the panel (xapp-sn-watcher) may restart, e.g. on
        // Cinnamon restart; ksni re-registers when it comes back.
        warn!("tray host went offline ({reason:?}); waiting for it to come back");
        true
    }

    fn watcher_online(&self) {
        info!("tray host is back online");
    }
}

/// Looks for our icons in the XDG data dirs (icon theme spec locations).
fn icons_installed() -> bool {
    let home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".local/share")));
    let dirs =
        std::env::var("XDG_DATA_DIRS").unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
    home.into_iter()
        .chain(dirs.split(':').filter(|d| !d.is_empty()).map(PathBuf::from))
        .any(|d| {
            d.join("icons/hicolor/scalable/apps")
                .join(format!("{ICON_ON}.svg"))
                .is_file()
        })
}

fn apply(hw: &Hardware, cmd: &Cmd, persist: bool) -> Result<(), String> {
    match cmd {
        Cmd::Thresholds(t) => hw.set_thresholds(*t, persist).map_err(|e| e.to_string()),
        Cmd::FnLock(on) => hw.set_fn_lock(*on).map_err(|e| e.to_string()),
        Cmd::KbdTimeout(v) => hw.set_kbd_timeout(*v, persist).map_err(|e| e.to_string()),
        Cmd::Autostart(true) => std::env::current_exe()
            .and_then(|exe| autostart::enable(&exe))
            .map_err(|e| e.to_string()),
        Cmd::Autostart(false) => autostart::disable().map_err(|e| e.to_string()),
        Cmd::Quit => Ok(()),
    }
}

/// Runs the tray until the user picks "Quit".
pub fn run(hw: Hardware, s: &'static Strings, opts: &Options) -> Result<(), ksni::Error> {
    let hw = Arc::new(hw);
    let (tx, rx) = mpsc::channel();
    let mut last = hw.snapshot();
    let app = App {
        s,
        hw: Arc::clone(&hw),
        snap: last.clone(),
        busy: false,
        autostart: autostart::is_enabled(),
        persist: opts.persist,
        icons_installed: icons_installed(),
        tx,
    };
    if !app.icons_installed {
        warn!("matebook-tray icons not installed, using generic battery icons");
    }
    // Do not fail if the panel is not up yet (early autostart): ksni will
    // register as soon as a StatusNotifierWatcher appears.
    let handle = app.assume_sni_available(true).spawn()?;
    info!("tray started");

    let mut notifier = Notifier::default();
    loop {
        match rx.recv_timeout(opts.interval) {
            Ok(Cmd::Quit) => {
                eprintln!("matebook-tray: quit requested from the menu");
                // Give ksni a moment to send the D-Bus reply for the click
                // before the service shuts down.
                std::thread::sleep(Duration::from_millis(150));
                break;
            }
            Err(mpsc::RecvTimeoutError::Disconnected) => {
                error!("tray service stopped unexpectedly");
                break;
            }
            Ok(cmd) => {
                let result = apply(&hw, &cmd, opts.persist);
                last = hw.snapshot();
                let snap = last.clone();
                let auto = autostart::is_enabled();
                handle.update(|a| {
                    a.busy = false;
                    a.snap = snap;
                    a.autostart = auto;
                });
                if let Err(e) = result {
                    error!("{e}");
                    notifier.error(s.error_title, &e);
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {
                let snap = hw.snapshot();
                if snap != last {
                    info!("state changed outside the app: {snap:?}");
                    last = snap.clone();
                    handle.update(|a| {
                        if !a.busy {
                            a.snap = snap;
                        }
                    });
                }
            }
        }
        if handle.is_closed() {
            error!("tray service stopped unexpectedly");
            break;
        }
    }
    handle.shutdown().wait();
    info!("tray stopped");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::markup_escape;

    #[test]
    fn escapes_markup() {
        assert_eq!(markup_escape("A & B <i>"), "A &amp; B &lt;i&gt;");
    }
}
