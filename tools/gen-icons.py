#!/usr/bin/env python3
# Usage: python3 tools/gen-icons.py data/icons
"""Generate matebook-tray icons (fills only, GTK symbolic compatible)."""
import sys, os
out = sys.argv[1]
# Base heart (cubic), box x 4.8..11.2, y 5.6..12.2, centre x 8.
BASE = [("M", (8, 12.2)),
        ("C", (6.4, 10.9), (4.8, 9.6), (4.8, 7.7)),
        ("C", (4.8, 6.5), (5.7, 5.6), (6.8, 5.6)),
        ("C", (7.4, 5.6), (7.8, 5.9), (8, 6.3)),
        ("C", (8.2, 5.9), (8.6, 5.6), (9.2, 5.6)),
        ("C", (10.3, 5.6), (11.2, 6.5), (11.2, 7.7)),
        ("C", (11.2, 9.6), (9.6, 10.9), (8, 12.2))]
def f(v): return ("%.2f" % v).rstrip("0").rstrip(".")
def heart(cx, top, w, reverse=False):
    s = w / 6.4
    pts = lambda p: (cx + (p[0] - 8) * s, top + (p[1] - 5.6) * s)
    segs = BASE
    d = []
    for seg in segs:
        op, *ps = seg
        d.append(op + " ".join(f"{f(x)} {f(y)}" for x, y in map(pts, ps)))
    return "".join(d) + "Z"
def battery(cx, top, w, h, cap_w, cap_h, r, rc=None):
    """Battery outline as ONE contour (cap + body), so even-odd holes work."""
    rc = min(r, cap_w / 4) if rc is None else rc
    x0, x1 = cx - w / 2, cx + w / 2
    c0, c1 = cx - cap_w / 2, cx + cap_w / 2
    yt, yb, ye = top, top + cap_h, top + cap_h + h
    return (f"M{f(x0+r)} {f(yb)}H{f(c0)}V{f(yt+rc)}A{f(rc)} {f(rc)} 0 0 1 {f(c0+rc)} {f(yt)}"
            f"H{f(c1-rc)}A{f(rc)} {f(rc)} 0 0 1 {f(c1)} {f(yt+rc)}V{f(yb)}H{f(x1-r)}"
            f"A{f(r)} {f(r)} 0 0 1 {f(x1)} {f(yb+r)}V{f(ye-r)}A{f(r)} {f(r)} 0 0 1 {f(x1-r)} {f(ye)}"
            f"H{f(x0+r)}A{f(r)} {f(r)} 0 0 1 {f(x0)} {f(ye-r)}V{f(yb+r)}A{f(r)} {f(r)} 0 0 1 {f(x0+r)} {f(yb)}Z")
def svg(size, body):
    return (f'<svg xmlns="http://www.w3.org/2000/svg" width="{size}" height="{size}" viewBox="0 0 {size} {size}">\n'
            f'{body}\n</svg>\n')
G = 'fill="#bebebe"'
# ON: solid heart, battery cut out (evenodd).
outer = heart(8, 0.55, 14.6)   # 0.7..15.3 x 0.55..15.6
bat_hole = battery(8, 3.6, 5.0, 6.8, 2.4, 1.2, 1.0)
on = svg(16, f'  <path {G} fill-rule="evenodd" d="{outer}{bat_hole}"/>')
# OFF: hollow heart (ring) with a small solid battery inside.
inner = heart(8, 2.45, 10.6)
bat_small = battery(8, 4.7, 3.6, 4.8, 1.6, 0.9, 0.7)
off = svg(16, f'  <path {G} fill-rule="evenodd" d="{outer}{inner}"/>\n  <path {G} d="{bat_small}"/>')
# Full-colour app icon (64 px).
app = svg(64, "\n".join([
    '  <defs><linearGradient id="g" x1="0" y1="0" x2="0" y2="1">'
    '<stop offset="0" stop-color="#5cbf7b"/><stop offset="1" stop-color="#2f8a51"/></linearGradient></defs>',
    '  <rect x="3" y="3" width="58" height="58" rx="14" fill="url(#g)"/>',
    '  <rect x="3" y="3" width="58" height="58" rx="14" fill="none" stroke="#1d5c35" stroke-opacity=".35" stroke-width="1"/>',
    f'  <path fill="#000" fill-opacity=".18" d="{heart(32, 13.5, 40)}"/>',
    f'  <path fill="#fff" fill-rule="evenodd" d="{heart(32, 11.5, 40)}{battery(32, 19.5, 13, 19, 6, 3, 2.5)}"/>',
    f'  <path fill="#ffd54a" d="M33.6 23.5 27.5 31.8h4.2l-1.4 6 6.2-8.4h-4.3z"/>',
]))
for name, content in [("matebook-tray-symbolic.svg", on), ("matebook-tray-off-symbolic.svg", off), ("matebook-tray.svg", app)]:
    open(os.path.join(out, name), "w").write(content)
print("written")
