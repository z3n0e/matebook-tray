// SPDX-License-Identifier: GPL-3.0-or-later
//! matebook-tray – battery protection and Fn-Lock for Huawei MateBook.
//!
//! Runs unprivileged: write access comes from the `huawei-wmi` group set up
//! by the huawei-wmi package. The program never executes other programs,
//! never uses sudo and contains no unsafe code.

#![forbid(unsafe_code)]

mod autostart;
mod hw;
mod i18n;
mod notify;
mod tray;

use std::fs::{File, TryLockError};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use hw::{Hardware, Thresholds};

static VERBOSE: AtomicBool = AtomicBool::new(false);

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

#[macro_export]
macro_rules! info {
    ($($t:tt)*) => { if $crate::verbose() { eprintln!("matebook-tray: {}", format_args!($($t)*)) } };
}
#[macro_export]
macro_rules! warn {
    ($($t:tt)*) => { eprintln!("matebook-tray: warning: {}", format_args!($($t)*)) };
}
#[macro_export]
macro_rules! error {
    ($($t:tt)*) => { eprintln!("matebook-tray: error: {}", format_args!($($t)*)) };
}

const USAGE: &str = "\
Usage: matebook-tray [OPTIONS]

Tray icon for Huawei MateBook battery protection and Fn-Lock.
Without options it starts the tray icon.

Options:
  --status                 print the current settings and exit
  --set MODE               set battery protection and exit;
                           MODE = off | home | office | travel | START-END
  --fn-lock on|off|toggle  set Fn-Lock and exit
  --no-persist             do not save settings to /etc/default/huawei-wmi
  --interval SECONDS       how often to re-read the hardware (default 15)
  -v, --verbose            print diagnostic messages to stderr
  -h, --help               show this help
  -V, --version            show the version
";

#[derive(Debug, PartialEq)]
enum Action {
    Tray,
    Status,
    Set(Thresholds),
    FnLock(Option<bool>), // None = toggle
    Help,
    Version,
}

#[derive(Debug)]
struct Cli {
    action: Action,
    persist: bool,
    interval: Duration,
    verbose: bool,
}

fn set_action(cli: &mut Cli, a: Action) -> Result<(), String> {
    if cli.action != Action::Tray {
        return Err("only one of --status, --set, --fn-lock may be given".to_owned());
    }
    cli.action = a;
    Ok(())
}

fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Cli, String> {
    let mut cli = Cli {
        action: Action::Tray,
        persist: true,
        interval: Duration::from_secs(15),
        verbose: false,
    };
    let mut it = args.into_iter();
    while let Some(arg) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match arg.as_str() {
            "-h" | "--help" => {
                return Ok(Cli {
                    action: Action::Help,
                    ..cli
                });
            }
            "-V" | "--version" => {
                return Ok(Cli {
                    action: Action::Version,
                    ..cli
                });
            }
            "-v" | "--verbose" => cli.verbose = true,
            "--no-persist" => cli.persist = false,
            "--status" => set_action(&mut cli, Action::Status)?,
            "--set" => {
                let t = Thresholds::parse_cli(&value("--set")?).map_err(|e| e.to_string())?;
                set_action(&mut cli, Action::Set(t))?;
            }
            "--fn-lock" => {
                let v = match value("--fn-lock")?.as_str() {
                    "on" | "1" => Some(true),
                    "off" | "0" => Some(false),
                    "toggle" => None,
                    other => return Err(format!("--fn-lock expects on|off|toggle, got {other:?}")),
                };
                set_action(&mut cli, Action::FnLock(v))?;
            }
            "--interval" => {
                let secs: u64 = value("--interval")?
                    .parse()
                    .map_err(|_| "--interval expects seconds".to_owned())?;
                if !(2..=3600).contains(&secs) {
                    return Err("--interval must be between 2 and 3600 seconds".into());
                }
                cli.interval = Duration::from_secs(secs);
            }
            other => return Err(format!("unknown option {other:?}; see --help")),
        }
    }
    Ok(cli)
}

/// One tray per user session. The lock lives in $XDG_RUNTIME_DIR (a private
/// 0700 per-user tmpfs) and is released automatically when the process exits.
fn single_instance() -> Result<Option<File>, String> {
    let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
    else {
        warn!("XDG_RUNTIME_DIR not set, cannot prevent duplicate instances");
        return Ok(None);
    };
    let path = dir.join("matebook-tray.lock");
    let file = File::create(&path).map_err(|e| format!("{}: {e}", path.display()))?;
    match file.try_lock() {
        Ok(()) => Ok(Some(file)),
        Err(TryLockError::WouldBlock) => Err("matebook-tray is already running".into()),
        Err(TryLockError::Error(e)) => Err(format!("{}: {e}", path.display())),
    }
}

fn print_status(hw: &Hardware, s: &i18n::Strings) {
    let snap = hw.snapshot();
    let rw = |w: bool| if w { "writable" } else { "read-only" };
    match (&hw.thresholds, &snap.thresholds) {
        (Some(f), Some(Ok(t))) => {
            let mode = if t.is_off() {
                s.off.to_owned()
            } else {
                format!("{} ({}–{}%)", s.mode(t.mode()), t.start(), t.end())
            };
            let saved = if hw.persist_thresholds.is_some() {
                ", saved for next boot"
            } else {
                ""
            };
            println!("{}: {mode}  [{}{saved}]", s.protection, rw(f.writable));
        }
        (Some(_), Some(Err(e))) => println!("{}: {} ({e})", s.protection, s.unavailable),
        _ => println!("{}: {}", s.protection, s.unavailable),
    }
    match (&hw.fn_lock, &snap.fn_lock) {
        (Some(f), Some(Ok(on))) => {
            println!(
                "Fn-Lock: {}  [{}]",
                if *on { s.lock_on } else { s.lock_off },
                rw(f.writable)
            );
        }
        (Some(_), Some(Err(e))) => println!("Fn-Lock: {} ({e})", s.unavailable),
        _ => println!("Fn-Lock: {}", s.unavailable),
    }
    if let (Some(f), Some(Ok(v))) = (&hw.kbd_timeout, &snap.kbd_timeout) {
        println!("{}: {v} s  [{}]", s.kbd_menu, rw(f.writable));
    }
}

fn main() -> ExitCode {
    let cli = match parse_args(std::env::args().skip(1)) {
        Ok(c) => c,
        Err(e) => {
            error!("{e}");
            return ExitCode::from(2);
        }
    };
    VERBOSE.store(cli.verbose, Ordering::Relaxed);
    let s = i18n::detect();

    match cli.action {
        Action::Help => {
            print!("{USAGE}");
            return ExitCode::SUCCESS;
        }
        Action::Version => {
            println!("matebook-tray {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }

    let hw = Hardware::detect(Path::new("/"));
    info!("detected: {hw:?}");
    if hw.is_empty() {
        error!(
            "no supported Huawei WMI interface found. Is the huawei_wmi kernel module loaded \
             (lsmod | grep huawei)? Is this a Huawei/Honor laptop?"
        );
        return ExitCode::FAILURE;
    }

    let result = match cli.action {
        Action::Status => {
            print_status(&hw, s);
            Ok(())
        }
        Action::Set(t) => hw.set_thresholds(t, cli.persist).map_err(|e| e.to_string()),
        Action::FnLock(v) => {
            let target = match v {
                Some(on) => Ok(on),
                None => match hw.snapshot().fn_lock {
                    Some(Ok(on)) => Ok(!on),
                    Some(Err(e)) => Err(e),
                    None => Err("Fn-Lock not supported on this machine".into()),
                },
            };
            target.and_then(|on| hw.set_fn_lock(on).map_err(|e| e.to_string()))
        }
        Action::Tray => {
            let _lock = match single_instance() {
                Ok(l) => l,
                Err(e) => {
                    error!("{e}");
                    return ExitCode::FAILURE;
                }
            };
            tray::run(
                hw,
                s,
                &tray::Options {
                    persist: cli.persist,
                    interval: cli.interval,
                },
            )
            .map_err(|e| format!("cannot create tray icon: {e}"))
        }
        Action::Help | Action::Version => unreachable!(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            error!("{e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(a: &[&str]) -> Result<Cli, String> {
        parse_args(a.iter().map(ToString::to_string))
    }

    #[test]
    fn cli() {
        assert_eq!(args(&[]).unwrap().action, Action::Tray);
        assert_eq!(
            args(&["--set", "travel"]).unwrap().action,
            Action::Set(Thresholds::new(95, 100).unwrap())
        );
        assert_eq!(
            args(&["--fn-lock", "toggle"]).unwrap().action,
            Action::FnLock(None)
        );
        assert!(!args(&["--no-persist"]).unwrap().persist);
        assert!(args(&["--set", "90-70"]).is_err());
        assert!(args(&["--set"]).is_err());
        assert!(args(&["--status", "--set", "off"]).is_err());
        assert!(args(&["--interval", "0"]).is_err());
        assert!(args(&["--bogus"]).is_err());
    }
}
