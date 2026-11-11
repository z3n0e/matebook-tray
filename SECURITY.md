# Security policy

matebook-tray runs as an unprivileged user and writes only to the
`huawei-wmi` sysfs attributes and `/etc/default/huawei-wmi/*`. It never runs
other programs, never uses sudo and contains no `unsafe` code.

## Reporting a vulnerability

Please use GitHub's **Report a vulnerability** button (Security tab →
Advisories) to report privately. Do not open a public issue for security
problems.

Only the latest release receives fixes.
