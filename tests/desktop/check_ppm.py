#!/usr/bin/env python3
"""Verify the windesktop desktop-shell PPM render: wallpaper, windows,
taskbar, Start button, Start menu strip must have the expected colors."""
import sys

d = open(sys.argv[1], 'rb').read()
assert d.startswith(b'P6\n1024 768\n255\n'), "bad PPM header"
px = d[d.index(b'255\n') + 4:]

def rgb(x, y):
    i = (y * 1024 + x) * 3
    return px[i], px[i + 1], px[i + 2]

tb = rgb(500, 755)      # taskbar
st = rgb(40, 753)       # Start button
sm = rgb(20, 600)       # Start menu brand strip
wt = rgb(200, 95)       # window title bar
wc = rgb(200, 200)      # window client area
assert tb == (0x20, 0x24, 0x2c), ("taskbar", tb)
assert st[2] > 150 and st[0] < 80, ("start button", st)
assert sm[2] > 150, ("start menu strip", sm)
assert wt[2] > 150 and wc[0] > 200, ("window", wt, wc)
print("desktop pixels ok:", tb, st, sm, wt, wc)
