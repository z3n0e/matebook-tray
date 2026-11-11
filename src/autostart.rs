// SPDX-License-Identifier: GPL-3.0-or-later
//! Login autostart via the freedesktop "Desktop Application Autostart"
//! specification: `$XDG_CONFIG_HOME/autostart/<id>.desktop`. This is the same
//! mechanism Cinnamon's "Startup Applications" uses.

use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

const FILE_NAME: &str = "matebook-tray.desktop";

fn autostart_dir() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))?;
    Some(base.join("autostart"))
}

pub fn path() -> Option<PathBuf> {
    autostart_dir().map(|d| d.join(FILE_NAME))
}

/// Enabled when the file exists and is not disabled by `Hidden=true` or by
/// `X-GNOME-Autostart-enabled=false` (written by Cinnamon's settings panel).
pub fn is_enabled() -> bool {
    let Some(p) = path() else { return false };
    let Ok(content) = fs::read_to_string(p) else {
        return false;
    };
    is_enabled_content(&content)
}

fn is_enabled_content(content: &str) -> bool {
    !content.lines().map(str::trim).any(|l| {
        l.eq_ignore_ascii_case("Hidden=true")
            || l.eq_ignore_ascii_case("X-GNOME-Autostart-enabled=false")
    })
}

/// Only allow executable paths that need no quoting in a desktop file Exec key.
fn exec_safe(p: &Path) -> Option<&str> {
    let s = p.to_str()?;
    let ok = p.is_absolute()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"/._-+".contains(&b));
    ok.then_some(s)
}

pub fn enable(exe: &Path) -> io::Result<()> {
    let dir = autostart_dir().ok_or_else(|| io::Error::other("HOME is not set"))?;
    let exe = exec_safe(exe).ok_or_else(|| {
        io::Error::other(format!(
            "refusing to autostart unusual path {}",
            exe.display()
        ))
    })?;
    fs::create_dir_all(&dir)?;
    let content = format!(
        "[Desktop Entry]\n\
         Type=Application\n\
         Name=MateBook Tray\n\
         Comment=Battery protection and Fn-Lock for Huawei MateBook\n\
         Exec={exe}\n\
         Icon=matebook-tray\n\
         Terminal=false\n\
         X-GNOME-Autostart-enabled=true\n\
         X-GNOME-Autostart-Delay=3\n"
    );
    // Atomic replace: write a temp file in the same directory, then rename.
    let tmp = dir.join(format!(".{FILE_NAME}.{}", std::process::id()));
    let res = (|| {
        let mut f = fs::File::create(&tmp)?;
        f.write_all(content.as_bytes())?;
        f.sync_all()?;
        fs::rename(&tmp, dir.join(FILE_NAME))
    })();
    if res.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    res
}

pub fn disable() -> io::Result<()> {
    match path().map(fs::remove_file) {
        Some(Err(e)) if e.kind() != io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn enabled_parsing() {
        assert!(is_enabled_content("[Desktop Entry]\nExec=/usr/bin/x\n"));
        assert!(!is_enabled_content("[Desktop Entry]\nHidden=true\n"));
        assert!(!is_enabled_content(
            "[Desktop Entry]\nX-GNOME-Autostart-enabled=false\n"
        ));
    }

    #[test]
    fn exec_path_check() {
        assert!(exec_safe(Path::new("/usr/bin/matebook-tray")).is_some());
        assert!(exec_safe(Path::new("relative/bin")).is_none());
        assert!(exec_safe(Path::new("/tmp/a b")).is_none());
        assert!(exec_safe(Path::new("/tmp/$(x)")).is_none());
    }
}
