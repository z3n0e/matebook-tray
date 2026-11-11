// SPDX-License-Identifier: GPL-3.0-or-later
//! Hardware access through the mainline `huawei-wmi` kernel driver.
//!
//! Interfaces used (see linux/drivers/platform/x86/huawei-wmi.c):
//! * `/sys/devices/platform/huawei-wmi/charge_control_thresholds` – "START END"
//! * `/sys/class/power_supply/BAT*/charge_control_{start,end}_threshold`
//!   (standard power_supply ABI, used as fallback)
//! * `/sys/devices/platform/huawei-wmi/fn_lock_state` – "0" or "1"
//! * `/sys/devices/platform/huawei-wmi/kbdlight_timeout` – only provided by the
//!   old out-of-tree driver; supported when present.
//!
//! Persistence uses the files in `/etc/default/huawei-wmi/` that the
//! `huawei-wmi` package (https://github.com/qu1x/huawei-wmi) restores at boot.
//!
//! Design rules:
//! * nothing is ever written just to probe for permissions (writability is
//!   checked by opening the file for writing, which does not call the driver);
//! * every value is validated before it is written and after it is read;
//! * reads are size-bounded; persistence files must be regular files.

use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

/// sysfs attributes we use are a few bytes long; anything bigger is bogus.
const MAX_ATTR_LEN: u64 = 64;
/// Upper bound accepted for the keyboard backlight timeout (24 h).
pub const MAX_KBD_TIMEOUT: u32 = 24 * 60 * 60;

#[derive(Debug)]
pub enum Error {
    Io {
        path: PathBuf,
        source: io::Error,
    },
    Invalid(String),
    /// The hardware was changed but the value could not be saved for next boot.
    NotSaved {
        path: PathBuf,
        source: Box<Error>,
    },
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Io { path, source } => write!(f, "{}: {source}", path.display()),
            Error::Invalid(msg) => f.write_str(msg),
            Error::NotSaved { path, source } => {
                write!(f, "applied, but not saved to {}: {source}", path.display())
            }
        }
    }
}

impl std::error::Error for Error {}

fn io_err(path: &Path) -> impl FnOnce(io::Error) -> Error + '_ {
    move |source| Error::Io {
        path: path.to_owned(),
        source,
    }
}

// ---------------------------------------------------------------------------
// Thresholds
// ---------------------------------------------------------------------------

/// Validated battery charge thresholds: `start < end`, both within 0..=100.
/// `0..100` means "battery protection off" (always charge to full).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Thresholds {
    start: u8,
    end: u8,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Home,
    Office,
    Travel,
    Custom,
}

impl Thresholds {
    pub const OFF: Self = Self { start: 0, end: 100 };
    /// Same presets as Huawei PC Manager.
    pub const PRESETS: [(Mode, Self); 4] = [
        (Mode::Off, Self::OFF),
        (Mode::Home, Self { start: 40, end: 70 }),
        (Mode::Office, Self { start: 70, end: 90 }),
        (
            Mode::Travel,
            Self {
                start: 95,
                end: 100,
            },
        ),
    ];

    pub fn new(start: u32, end: u32) -> Result<Self, Error> {
        if end > 100 || start >= end {
            return Err(Error::Invalid(format!(
                "invalid thresholds {start}-{end}: need 0 <= start < end <= 100"
            )));
        }
        // Cannot fail: end <= 100 and start < end.
        let to_u8 =
            |v: u32| u8::try_from(v).map_err(|_| Error::Invalid(format!("{v} out of range")));
        Ok(Self {
            start: to_u8(start)?,
            end: to_u8(end)?,
        })
    }

    /// Interpret values read back from the driver. Some models report `0 0`
    /// when protection is off (see the `battery_reset` quirk in the driver).
    fn from_driver(start: u32, end: u32) -> Result<Self, Error> {
        if start == 0 && end == 0 {
            return Ok(Self::OFF);
        }
        Self::new(start, end)
    }

    pub fn start(self) -> u8 {
        self.start
    }

    pub fn end(self) -> u8 {
        self.end
    }

    pub fn is_off(self) -> bool {
        self == Self::OFF
    }

    pub fn mode(self) -> Mode {
        Self::PRESETS
            .iter()
            .find(|(_, t)| *t == self)
            .map_or(Mode::Custom, |(m, _)| *m)
    }

    /// Parses `off|home|office|travel|START-END` (as used on the command line).
    pub fn parse_cli(s: &str) -> Result<Self, Error> {
        let preset = match s.to_ascii_lowercase().as_str() {
            "off" => Some(Mode::Off),
            "home" => Some(Mode::Home),
            "office" => Some(Mode::Office),
            "travel" => Some(Mode::Travel),
            _ => None,
        };
        if let Some(mode) = preset {
            return Ok(Self::PRESETS.iter().find(|(m, _)| *m == mode).unwrap().1);
        }
        let (a, b) = s.split_once('-').ok_or_else(|| {
            Error::Invalid(format!(
                "expected off|home|office|travel|START-END, got {s:?}"
            ))
        })?;
        Self::new(parse_u32(a)?, parse_u32(b)?)
    }
}

fn parse_u32(s: &str) -> Result<u32, Error> {
    s.trim()
        .parse()
        .map_err(|_| Error::Invalid(format!("not a number: {s:?}")))
}

/// Parses "START END" exactly (two non-negative integers).
fn parse_pair(s: &str) -> Result<(u32, u32), Error> {
    let mut it = s.split_ascii_whitespace();
    match (it.next(), it.next(), it.next()) {
        (Some(a), Some(b), None) => Ok((parse_u32(a)?, parse_u32(b)?)),
        _ => Err(Error::Invalid(format!("expected \"START END\", got {s:?}"))),
    }
}

// ---------------------------------------------------------------------------
// Low level file helpers
// ---------------------------------------------------------------------------

fn read_attr(path: &Path) -> Result<String, Error> {
    let mut buf = String::new();
    File::open(path)
        .and_then(|f| f.take(MAX_ATTR_LEN + 1).read_to_string(&mut buf))
        .map_err(io_err(path))?;
    if buf.len() as u64 > MAX_ATTR_LEN {
        return Err(Error::Invalid(format!(
            "{}: value too long",
            path.display()
        )));
    }
    Ok(buf.trim().to_owned())
}

/// Writes a sysfs attribute in a single `write(2)`, like `echo VALUE > attr`
/// (O_TRUNC is ignored by sysfs; the file is never created).
fn write_attr(path: &Path, value: &str) -> Result<(), Error> {
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .and_then(|mut f| f.write_all(value.as_bytes()))
        .map_err(io_err(path))
}

/// Writes a persistence file. It must already exist and be a regular file
/// (never follow a symlink planted in its place).
fn write_config(path: &Path, value: &str) -> Result<(), Error> {
    let meta = fs::symlink_metadata(path).map_err(io_err(path))?;
    if !meta.file_type().is_file() {
        return Err(Error::Invalid(format!(
            "{} is not a regular file",
            path.display()
        )));
    }
    OpenOptions::new()
        .write(true)
        .truncate(true)
        .open(path)
        .and_then(|mut f| {
            f.write_all(value.as_bytes())?;
            f.sync_all()
        })
        .map_err(io_err(path))
}

/// True if the current user may write `path`. Opening for writing performs
/// the kernel permission check but does not invoke the sysfs store handler,
/// so – unlike the original Go applet – no value is written to the hardware.
fn is_writable(path: &Path) -> bool {
    OpenOptions::new().write(true).open(path).is_ok()
}

fn is_regular_writable(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_file()) && is_writable(path)
}

// ---------------------------------------------------------------------------
// Endpoints
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreshEndpoint {
    /// huawei-wmi platform attribute holding "START END".
    Pair(PathBuf),
    /// power_supply class attributes, one value each.
    Split { start: PathBuf, end: PathBuf },
}

impl ThreshEndpoint {
    fn read(&self) -> Result<Thresholds, Error> {
        let (start, end) = match self {
            ThreshEndpoint::Pair(p) => parse_pair(&read_attr(p)?)?,
            ThreshEndpoint::Split { start, end } => {
                (parse_u32(&read_attr(start)?)?, parse_u32(&read_attr(end)?)?)
            }
        };
        Thresholds::from_driver(start, end)
    }

    fn write(&self, t: Thresholds) -> Result<(), Error> {
        match self {
            ThreshEndpoint::Pair(p) => write_attr(p, &format!("{} {}\n", t.start, t.end)),
            ThreshEndpoint::Split { start, end } => {
                // Order the two writes so that every intermediate state is
                // valid (start < end) and protection is never switched off
                // in between – the Go applet wrote "0 100" first.
                let cur_end = parse_u32(&read_attr(end)?)?;
                if u32::from(t.start) < cur_end {
                    write_attr(start, &format!("{}\n", t.start))?;
                    write_attr(end, &format!("{}\n", t.end))
                } else {
                    write_attr(end, &format!("{}\n", t.end))?;
                    write_attr(start, &format!("{}\n", t.start))
                }
            }
        }
    }

    fn is_writable(&self) -> bool {
        match self {
            ThreshEndpoint::Pair(p) => is_writable(p),
            ThreshEndpoint::Split { start, end } => is_writable(start) && is_writable(end),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Feature<E> {
    pub endpoint: E,
    pub writable: bool,
}

/// Paths discovered at start-up. Immutable afterwards, so it can be shared
/// between threads without locking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Hardware {
    pub thresholds: Option<Feature<ThreshEndpoint>>,
    pub fn_lock: Option<Feature<PathBuf>>,
    pub kbd_timeout: Option<Feature<PathBuf>>,
    pub persist_thresholds: Option<PathBuf>,
    pub persist_kbd_timeout: Option<PathBuf>,
}

/// Current values. `None` = feature not present, `Err` = could not be read.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub thresholds: Option<Result<Thresholds, String>>,
    pub fn_lock: Option<Result<bool, String>>,
    pub kbd_timeout: Option<Result<u32, String>>,
}

const WMI_DIR: &str = "sys/devices/platform/huawei-wmi";
const POWER_SUPPLY_DIR: &str = "sys/class/power_supply";
const PERSIST_DIR: &str = "etc/default/huawei-wmi";
const CCT: &str = "charge_control_thresholds";
/// Name used by older huawei-wmi driver versions.
const CT: &str = "charge_thresholds";

impl Hardware {
    /// Probes the system. `root` is `/` in production and a temp dir in tests.
    pub fn detect(root: &Path) -> Self {
        let wmi = root.join(WMI_DIR);
        let persist = root.join(PERSIST_DIR);
        let mut hw = Hardware::default();

        // Battery thresholds: prefer the huawei-wmi pair attribute.
        let mut candidates: Vec<ThreshEndpoint> = [CCT, CT]
            .iter()
            .map(|n| wmi.join(n))
            .filter(|p| p.exists())
            .map(ThreshEndpoint::Pair)
            .collect();
        candidates.extend(power_supply_batteries(&root.join(POWER_SUPPLY_DIR)));
        let readable = candidates.into_iter().filter(|c| c.read().is_ok());
        let mut first_readable = None;
        for ep in readable {
            let writable = ep.is_writable();
            if writable {
                hw.thresholds = Some(Feature {
                    endpoint: ep,
                    writable,
                });
                break;
            }
            first_readable.get_or_insert(Feature {
                endpoint: ep,
                writable,
            });
        }
        if hw.thresholds.is_none() {
            hw.thresholds = first_readable;
        }

        // Persistence file name mirrors the driver attribute in use, the same
        // way /usr/lib/huawei-wmi/reinstate does.
        let persist_name = match &hw.thresholds {
            Some(Feature {
                endpoint: ThreshEndpoint::Pair(p),
                ..
            }) => p.file_name().map(PathBuf::from),
            Some(_) => Some(PathBuf::from(CCT)),
            None => None,
        };
        hw.persist_thresholds = persist_name
            .map(|n| persist.join(n))
            .filter(|p| is_regular_writable(p));

        let fls = wmi.join("fn_lock_state");
        if read_bool(&fls).is_ok() {
            hw.fn_lock = Some(Feature {
                writable: is_writable(&fls),
                endpoint: fls,
            });
        }

        let klt = wmi.join("kbdlight_timeout");
        if read_timeout(&klt).is_ok() {
            hw.kbd_timeout = Some(Feature {
                writable: is_writable(&klt),
                endpoint: klt,
            });
            hw.persist_kbd_timeout =
                Some(persist.join("kbdlight_timeout")).filter(|p| is_regular_writable(p));
        }
        hw
    }

    pub fn is_empty(&self) -> bool {
        self.thresholds.is_none() && self.fn_lock.is_none() && self.kbd_timeout.is_none()
    }

    pub fn snapshot(&self) -> Snapshot {
        let s = |e: Error| e.to_string();
        Snapshot {
            thresholds: self
                .thresholds
                .as_ref()
                .map(|f| f.endpoint.read().map_err(s)),
            fn_lock: self
                .fn_lock
                .as_ref()
                .map(|f| read_bool(&f.endpoint).map_err(s)),
            kbd_timeout: self
                .kbd_timeout
                .as_ref()
                .map(|f| read_timeout(&f.endpoint).map_err(s)),
        }
    }

    pub fn set_thresholds(&self, t: Thresholds, persist: bool) -> Result<(), Error> {
        let f = writable(self.thresholds.as_ref(), "battery thresholds")?;
        f.endpoint.write(t)?;
        if persist && let Some(p) = &self.persist_thresholds {
            write_config(p, &format!("{} {}\n", t.start, t.end)).map_err(|e| Error::NotSaved {
                path: p.clone(),
                source: Box::new(e),
            })?;
        }
        Ok(())
    }

    pub fn set_fn_lock(&self, on: bool) -> Result<(), Error> {
        let f = writable(self.fn_lock.as_ref(), "Fn-Lock")?;
        write_attr(&f.endpoint, if on { "1\n" } else { "0\n" })
    }

    pub fn set_kbd_timeout(&self, secs: u32, persist: bool) -> Result<(), Error> {
        if secs > MAX_KBD_TIMEOUT {
            return Err(Error::Invalid(format!(
                "timeout {secs}s exceeds {MAX_KBD_TIMEOUT}s"
            )));
        }
        let f = writable(self.kbd_timeout.as_ref(), "keyboard backlight timeout")?;
        write_attr(&f.endpoint, &format!("{secs}\n"))?;
        if persist && let Some(p) = &self.persist_kbd_timeout {
            write_config(p, &format!("{secs}\n")).map_err(|e| Error::NotSaved {
                path: p.clone(),
                source: Box::new(e),
            })?;
        }
        Ok(())
    }
}

fn writable<'a, E>(f: Option<&'a Feature<E>>, what: &str) -> Result<&'a Feature<E>, Error> {
    match f {
        Some(f) if f.writable => Ok(f),
        Some(_) => Err(Error::Invalid(format!(
            "{what}: permission denied (is your user in the huawei-wmi group?)"
        ))),
        None => Err(Error::Invalid(format!(
            "{what}: not supported on this machine"
        ))),
    }
}

fn read_bool(path: &Path) -> Result<bool, Error> {
    match read_attr(path)?.as_str() {
        "0" => Ok(false),
        "1" => Ok(true),
        v => Err(Error::Invalid(format!(
            "{}: unexpected value {v:?}",
            path.display()
        ))),
    }
}

fn read_timeout(path: &Path) -> Result<u32, Error> {
    let v = parse_u32(&read_attr(path)?)?;
    if v > MAX_KBD_TIMEOUT {
        return Err(Error::Invalid(format!(
            "{}: unexpected value {v}",
            path.display()
        )));
    }
    Ok(v)
}

/// power_supply entries of type "Battery" exposing both threshold attributes.
fn power_supply_batteries(dir: &Path) -> Vec<ThreshEndpoint> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = entries.filter_map(|e| e.ok().map(|e| e.path())).collect();
    dirs.sort();
    dirs.into_iter()
        .filter(|d| read_attr(&d.join("type")).is_ok_and(|t| t == "Battery"))
        .map(|d| ThreshEndpoint::Split {
            start: d.join("charge_control_start_threshold"),
            end: d.join("charge_control_end_threshold"),
        })
        .filter(|ep| matches!(ep, ThreshEndpoint::Split { start, end } if start.exists() && end.exists()))
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::atomic::{AtomicU32, Ordering};

    struct TempRoot(PathBuf);

    impl TempRoot {
        fn new() -> Self {
            static N: AtomicU32 = AtomicU32::new(0);
            let p = std::env::temp_dir().join(format!(
                "matebook-tray-test-{}-{}",
                std::process::id(),
                N.fetch_add(1, Ordering::Relaxed)
            ));
            fs::create_dir_all(&p).unwrap();
            TempRoot(p)
        }
        fn file(&self, rel: &str, content: &str) -> PathBuf {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, content).unwrap();
            p
        }
        fn read(&self, rel: &str) -> String {
            fs::read_to_string(self.0.join(rel)).unwrap()
        }
    }

    impl Drop for TempRoot {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn huawei_root() -> TempRoot {
        let r = TempRoot::new();
        r.file(
            "sys/devices/platform/huawei-wmi/charge_control_thresholds",
            "70 90\n",
        );
        r.file("sys/devices/platform/huawei-wmi/fn_lock_state", "0\n");
        r.file(
            "etc/default/huawei-wmi/charge_control_thresholds",
            "70 90\n",
        );
        r
    }

    #[test]
    fn threshold_validation() {
        assert!(Thresholds::new(0, 100).is_ok());
        assert!(Thresholds::new(95, 100).is_ok());
        assert!(Thresholds::new(70, 70).is_err());
        assert!(Thresholds::new(90, 70).is_err());
        assert!(Thresholds::new(0, 101).is_err());
        assert!(Thresholds::new(u32::MAX, 50).is_err());
        assert_eq!(Thresholds::from_driver(0, 0).unwrap(), Thresholds::OFF);
    }

    #[test]
    fn modes() {
        assert_eq!(Thresholds::new(40, 70).unwrap().mode(), Mode::Home);
        assert_eq!(Thresholds::new(70, 90).unwrap().mode(), Mode::Office);
        assert_eq!(Thresholds::new(95, 100).unwrap().mode(), Mode::Travel);
        assert_eq!(Thresholds::OFF.mode(), Mode::Off);
        assert_eq!(Thresholds::new(60, 80).unwrap().mode(), Mode::Custom);
    }

    #[test]
    fn parse() {
        assert_eq!(parse_pair("70 90\n").unwrap(), (70, 90));
        assert!(parse_pair("70").is_err());
        assert!(parse_pair("70 90 1").is_err());
        // The Go applet accepted "abc 90" as 0-90.
        assert!(parse_pair("abc 90").is_err());
        assert!(parse_pair("-1 90").is_err());
        assert_eq!(
            Thresholds::parse_cli("Office").unwrap(),
            Thresholds::new(70, 90).unwrap()
        );
        assert_eq!(
            Thresholds::parse_cli("60-80").unwrap(),
            Thresholds::new(60, 80).unwrap()
        );
        assert!(Thresholds::parse_cli("80-60").is_err());
        assert!(Thresholds::parse_cli("bogus").is_err());
    }

    #[test]
    fn detect_and_read_huawei() {
        let r = huawei_root();
        let hw = Hardware::detect(&r.0);
        let t = hw.thresholds.as_ref().unwrap();
        assert!(t.writable);
        assert!(matches!(t.endpoint, ThreshEndpoint::Pair(_)));
        assert!(hw.persist_thresholds.is_some());
        assert!(hw.kbd_timeout.is_none());
        let s = hw.snapshot();
        assert_eq!(s.thresholds, Some(Ok(Thresholds::new(70, 90).unwrap())));
        assert_eq!(s.fn_lock, Some(Ok(false)));
        assert_eq!(s.kbd_timeout, None);
    }

    #[test]
    fn detect_does_not_write() {
        let r = huawei_root();
        let p =
            r.0.join("sys/devices/platform/huawei-wmi/charge_control_thresholds");
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let _ = Hardware::detect(&r.0);
        assert_eq!(fs::metadata(&p).unwrap().modified().unwrap(), before);
    }

    #[test]
    fn set_and_persist() {
        let r = huawei_root();
        let hw = Hardware::detect(&r.0);
        hw.set_thresholds(Thresholds::new(40, 70).unwrap(), true)
            .unwrap();
        assert_eq!(
            r.read("sys/devices/platform/huawei-wmi/charge_control_thresholds"),
            "40 70\n"
        );
        assert_eq!(
            r.read("etc/default/huawei-wmi/charge_control_thresholds"),
            "40 70\n"
        );
        hw.set_thresholds(Thresholds::OFF, false).unwrap();
        assert_eq!(
            r.read("etc/default/huawei-wmi/charge_control_thresholds"),
            "40 70\n"
        );
        hw.set_fn_lock(true).unwrap();
        assert_eq!(
            r.read("sys/devices/platform/huawei-wmi/fn_lock_state"),
            "1\n"
        );
    }

    #[test]
    fn persistence_refuses_symlink() {
        let r = TempRoot::new();
        r.file(
            "sys/devices/platform/huawei-wmi/charge_control_thresholds",
            "70 90\n",
        );
        let target = r.file("elsewhere", "untouched");
        fs::create_dir_all(r.0.join("etc/default/huawei-wmi")).unwrap();
        symlink(
            &target,
            r.0.join("etc/default/huawei-wmi/charge_control_thresholds"),
        )
        .unwrap();
        let hw = Hardware::detect(&r.0);
        assert!(hw.persist_thresholds.is_none());
        hw.set_thresholds(Thresholds::new(40, 70).unwrap(), true)
            .unwrap();
        assert_eq!(r.read("elsewhere"), "untouched");
        // Even if a symlink appears after detection, write_config refuses it.
        assert!(
            write_config(
                &r.0.join("etc/default/huawei-wmi/charge_control_thresholds"),
                "1 2\n"
            )
            .is_err()
        );
    }

    #[test]
    fn read_only_is_detected() {
        let r = huawei_root();
        let p =
            r.0.join("sys/devices/platform/huawei-wmi/charge_control_thresholds");
        fs::set_permissions(&p, fs::Permissions::from_mode(0o444)).unwrap();
        let hw = Hardware::detect(&r.0);
        // Root ignores permission bits, so only check when not running as root.
        if OpenOptions::new().write(true).open(&p).is_err() {
            assert!(!hw.thresholds.as_ref().unwrap().writable);
            assert!(hw.set_thresholds(Thresholds::OFF, false).is_err());
        }
    }

    #[test]
    fn power_supply_fallback_and_write_order() {
        let r = TempRoot::new();
        r.file("sys/class/power_supply/AC/type", "Mains\n");
        r.file("sys/class/power_supply/BAT1/type", "Battery\n");
        r.file(
            "sys/class/power_supply/BAT1/charge_control_start_threshold",
            "40\n",
        );
        r.file(
            "sys/class/power_supply/BAT1/charge_control_end_threshold",
            "70\n",
        );
        let hw = Hardware::detect(&r.0);
        assert!(matches!(
            hw.thresholds.as_ref().unwrap().endpoint,
            ThreshEndpoint::Split { .. }
        ));
        assert!(hw.persist_thresholds.is_none());
        // Raising above the current end: end must be written first.
        hw.set_thresholds(Thresholds::new(95, 100).unwrap(), true)
            .unwrap();
        assert_eq!(
            hw.snapshot().thresholds,
            Some(Ok(Thresholds::new(95, 100).unwrap()))
        );
        // Lowering below the current start.
        hw.set_thresholds(Thresholds::new(20, 50).unwrap(), true)
            .unwrap();
        assert_eq!(
            hw.snapshot().thresholds,
            Some(Ok(Thresholds::new(20, 50).unwrap()))
        );
    }

    #[test]
    fn garbage_values_are_errors() {
        let r = TempRoot::new();
        r.file(
            "sys/devices/platform/huawei-wmi/charge_control_thresholds",
            "90 70\n",
        );
        r.file("sys/devices/platform/huawei-wmi/fn_lock_state", "2\n");
        let hw = Hardware::detect(&r.0);
        assert!(hw.thresholds.is_none());
        assert!(hw.fn_lock.is_none());
        let big = "1".repeat(100);
        r.file("sys/devices/platform/huawei-wmi/kbdlight_timeout", &big);
        assert!(Hardware::detect(&r.0).kbd_timeout.is_none());
    }

    #[test]
    fn kbd_timeout() {
        let r = TempRoot::new();
        r.file("sys/devices/platform/huawei-wmi/kbdlight_timeout", "30\n");
        r.file("etc/default/huawei-wmi/kbdlight_timeout", "30\n");
        let hw = Hardware::detect(&r.0);
        hw.set_kbd_timeout(60, true).unwrap();
        assert_eq!(r.read("etc/default/huawei-wmi/kbdlight_timeout"), "60\n");
        assert!(hw.set_kbd_timeout(MAX_KBD_TIMEOUT + 1, true).is_err());
    }
}
