#!/usr/bin/env python3
"""Timing on an xprobe display: the colours at a few pixels, sampled thousands of times a second.

    xsample.py <display> <libX11.so.6> <tools.path> <secs> "x,y[;x,y...]" [action ...]

For what a screenshot every 150 ms cannot show: a fade, a delay, how long something lingers
(docs/fleet-probe.md, "The scrollbar under the pointer"). The editor is one `xprobe.py open`
left on <display>; the pixels are read with XGetImage through ctypes (standard library only),
so a line is printed at each change with its time. Coordinates are the screen's device pixels:
the window's origin (`bounds` in xprobe's state.json, 200,200 by default) plus the window's.

    <libX11.so.6>   the library's path (NixOS: /nix/store/*-libx11-*/lib/libX11.so.6)
    <tools.path>    xprobe's `<scratch>/tools.path` (where xdotool is)
    action          "t,move,x,y" warps the pointer at t seconds; "t,down" and "t,up" press and
                    release the left button; "t,wheel,4" (up) or "t,wheel,5" one notch

Both editors draw about 110 ms after the input on Xvfb (software rendering), Fleet a frame
every 37 ms: a time is read as the gap between two changes, never from the action.
"""
import ctypes, os, subprocess, sys, time
d, lib, tp, secs = sys.argv[1], sys.argv[2], sys.argv[3], float(sys.argv[4])
pts = [tuple(map(int, p.split(","))) for p in sys.argv[5].split(";")]
acts = sorted((float(a.split(",")[0]), a.split(",")[1:]) for a in sys.argv[6:])
env = dict(os.environ, DISPLAY=":" + d, PATH=open(tp).read().strip() + ":" + os.environ["PATH"])
for k in ("WAYLAND_DISPLAY", "XAUTHORITY"): env.pop(k, None)
os.environ.pop("XAUTHORITY", None)
X = ctypes.CDLL(lib)
X.XOpenDisplay.restype = ctypes.c_void_p; X.XOpenDisplay.argtypes = [ctypes.c_char_p]
X.XDefaultRootWindow.restype = ctypes.c_ulong; X.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
class XImage(ctypes.Structure):
    _fields_ = [("width", ctypes.c_int), ("height", ctypes.c_int), ("xoffset", ctypes.c_int), ("format", ctypes.c_int),
                ("data", ctypes.POINTER(ctypes.c_ubyte)), ("byte_order", ctypes.c_int), ("bitmap_unit", ctypes.c_int),
                ("bitmap_bit_order", ctypes.c_int), ("bitmap_pad", ctypes.c_int), ("depth", ctypes.c_int),
                ("bytes_per_line", ctypes.c_int), ("bits_per_pixel", ctypes.c_int)]
X.XGetImage.restype = ctypes.POINTER(XImage)
X.XGetImage.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_uint, ctypes.c_uint, ctypes.c_ulong, ctypes.c_int]
X.XFree.argtypes = [ctypes.c_void_p]
X.XWarpPointer.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.c_ulong, ctypes.c_int, ctypes.c_int, ctypes.c_uint, ctypes.c_uint, ctypes.c_int, ctypes.c_int]
X.XFlush.argtypes = [ctypes.c_void_p]
dpy = X.XOpenDisplay((":" + d).encode()); root = X.XDefaultRootWindow(dpy)
def px(x, y):
    im = X.XGetImage(dpy, root, x, y, 1, 1, 0xFFFFFFFF, 2)
    b = im.contents.data; c = "#%02X%02X%02X" % (b[2], b[1], b[0])
    X.XFree(im.contents.data); X.XFree(im)  # what XDestroyImage does
    return c
t0 = time.time(); prev = None; n = 0
while True:
    t = time.time() - t0
    if t > secs: break
    while acts and acts[0][0] <= t:
        _, a = acts.pop(0)
        if a[0] == "move":
            X.XWarpPointer(dpy, 0, root, 0, 0, 0, 0, int(a[1]), int(a[2])); X.XFlush(dpy)
        else:
            subprocess.Popen(["xdotool", "click", a[1]] if a[0] == "wheel" else ["xdotool", "mouse" + a[0], "1"], env=env)
        print(f"{(time.time()-t0)*1000:7.0f} ms  -> {' '.join(a)}")
    c = " ".join(px(*p) for p in pts); n += 1
    if c != prev:
        print(f"{t*1000:7.0f} ms  {c}"); prev = c
print(f"{n} samples in {secs} s")
