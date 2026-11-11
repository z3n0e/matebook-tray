# matebook-tray

A small tray icon for Huawei MateBook laptops on Linux that controls:

* **Battery protection** (charge thresholds): Off, Home 40–70 %, Office 70–90 %,
  Travel 95–100 %, or a custom start (20–95 %) and stop (50–100 %) in 5 % steps;
* **Fn-Lock** (F1–F12 without holding Fn);
* **Keyboard backlight timeout**, only where the driver exposes it.

It is a from-scratch Rust replacement for
[matebook-applet](https://github.com/nekr0z/matebook-applet) by Evgeny Kuznetsov.

> **Not affiliated with or endorsed by Huawei.** "Huawei" and "MateBook" are
> trademarks of Huawei Technologies Co., Ltd. This software changes battery
> charging settings through the kernel driver; it comes with **no warranty**
> (see [LICENSE](LICENSE)).

**Tested on:** HUAWEI KPL-W0X (AMD Ryzen 5 2500U), Linux Mint 22.3 Cinnamon, kernel 7.0.
Other models supported by the mainline `huawei-wmi` driver should work; reports
are welcome.

## How it works (standard interfaces only)

| What | Standard used |
|---|---|
| Hardware | mainline kernel driver `huawei-wmi` (`/sys/devices/platform/huawei-wmi/*`), fallback to the power_supply ABI `charge_control_{start,end}_threshold` |
| Permissions | the `huawei-wmi` group created by the [huawei-wmi](https://github.com/qu1x/huawei-wmi) package; **no root, no sudo** |
| Persistence across reboots | `/etc/default/huawei-wmi/*`, restored at boot by `huawei-wmi-reinstate.service` |
| Tray icon | freedesktop/KDE **StatusNotifierItem** over D-Bus (shown by Cinnamon's *XApp Status Applet*, KDE, XFCE…) — no GTK needed |
| Error pop-ups | freedesktop **Desktop Notifications** spec |
| Start at login | freedesktop **XDG Autostart** (`~/.config/autostart/matebook-tray.desktop`, the same file Cinnamon's *Startup Applications* manages) |
| Icons | freedesktop **Icon Theme** spec (`hicolor`, symbolic icons follow the panel colour) |

## Install

1. **Permissions (once).** The driver files are root-only by default. The
   [huawei-wmi](https://github.com/qu1x/huawei-wmi) helper package creates a
   `huawei-wmi` group with write access and restores your settings at boot:

   ```sh
   git clone https://github.com/qu1x/huawei-wmi.git
   cd huawei-wmi/generic && sudo make install
   ```

   Log out and back in so that your user's new group membership applies.
   Without this step the app still runs, but in read-only mode.

2. **The app.** Download the `.deb` from the Releases page and run:

   ```sh
   sudo apt install ./matebook-tray_*_amd64.deb
   ```

   Start **MateBook Tray** from the menu and tick **Start at login**.
   After an upgrade, choose **Quit** and start it again, so that the new version runs.

On Cinnamon the icon appears in the *XApp Status Applet* (enabled by default on
Linux Mint).

## Command line

```
matebook-tray --status
matebook-tray --set office          # off | home | office | travel | START-END
matebook-tray --set 60-80
matebook-tray --fn-lock toggle      # on | off | toggle
matebook-tray -v                    # tray with diagnostic output
```

## Build

```sh
cargo test
cargo build --release
cargo install cargo-deb && cargo deb     # -> target/debian/*.deb
```

## Differences from matebook-applet (security & reliability)

* Never writes to the hardware just to check permissions; the old applet wrote values
  back to the embedded controller on every start-up, and briefly switched protection
  **off** (0–100 %) on the power_supply path.
* Validates every value read and written (`0 ≤ start < end ≤ 100`). Reads are
  size-bounded, and the persistence file is only written if it is a regular file
  (it never follows symlinks).
* No `sudo` scripts mode, and no external programs are executed at all.
  `#![forbid(unsafe_code)]`.
* All hardware writes happen on one worker thread, so there are no data races and
  slow driver calls don't freeze the menu.
* State is refreshed when the menu opens and every 15 s, so Fn+Esc and changes
  made by other tools show up.
* Survives panel restarts and early autostart, and only one instance runs at a time.
* No GTK and no libappindicator: a single binary.

## License

GPL-3.0-or-later.
