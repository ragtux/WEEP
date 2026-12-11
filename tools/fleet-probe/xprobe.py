#!/usr/bin/env python3
"""Linux driver for the probe: winprobe.py's counterpart on a virtual X display, unattended.

    xprobe.py [options] run <scene.json> fleet|weep <workspace> <out dir>
    xprobe.py [options] open fleet|weep <workspace> [-- <extra args>]   start and leave running
    xprobe.py [options] key|type|move|click|drag|hover|wheel|wait|shot|pixel|focus ...
                                                                    one step into what `open` started
    xprobe.py [options] close                                       stop what `open` started
    xprobe.py [options] seed                                        only prepare Fleet's scratch home

    --display N    the X display the run owns (default 81). One run per number; runs on
                   different numbers go at once.
    --scale S      device pixels per logical pixel (default 2), given to WEEP as
                   GPUI_X11_SCALE_FACTOR and to Fleet's Java runtime as sun.java2d.uiScale;
                   zoom stays 1.0.
    --scratch DIR  where the run keeps everything (default $XPROBE_SCRATCH, else
                   /tmp/weep-xprobe-<uid>); a folder d<N> per display.
    --online       leave Fleet its network. Without it Fleet runs in a network namespace with
                   only loopback, so it can neither download nor report anything.
    --hide NAMES   programs (comma separated, e.g. cargo,rustc) the editor must not find on
                   PATH: it gets a PATH of one folder of links to everything else. Fleet's
                   rust-analyzer is its own copy in the cache, not PATH's: to see Fleet without
                   it, remove d<N>/fleet-home/.cache/JetBrains/Fleet/language_server and
                   download-api after `seed` (they are copied again only when both are gone
                   and `seed` runs, so keep an empty folder of each name in place).
    --trust        answer Fleet's Trust dialog beforehand: the workspace is written into the
                   scratch profile's trusted list, so Smart Mode comes up by itself.
    --fleet-settings FILE
                   with `open`: a JSON file written as Fleet's user settings.json for the run
                   (a scene's `fleet_settings` does the same for `run`). Fleet does not apply
                   every key live: `git.enable3WayDiffView` changed in a running Fleet did not
                   change an open merge, so such keys go in at the start.

The editor runs on its own Xvfb with openbox (windows undecorated, so the window is the client
area) and never sees the desktop: DISPLAY is the run's own, WAYLAND_DISPLAY is unset. Input is
`xdotool` (XTEST) on that display, a shot is ImageMagick's `import` of the root window cropped to
the editor's window. Coordinates in a scene are window-relative logical pixels; shots are device
pixels, and compare.py reads the scale off the image width.

WEEP draws through Mesa's software Vulkan (lavapipe) and gets a fresh WEEP_CONFIG_DIR and fresh
XDG_CONFIG_HOME, XDG_DATA_HOME and XDG_CACHE_HOME per launch, and a runtime folder of its own
(XDG_RUNTIME_DIR) with no session bus in it (DBUS_SESSION_BUS_ADDRESS names a socket that does not
exist): gpui hands a URL to the desktop portal over D-Bus when `xdg-open` fails, and that must
reach nothing outside. XPROBE_BUS=<address> gives WEEP a session bus the caller started for the
run instead (a scratch Secret Service on it, to see the keyring); the user's own is refused. XPROBE_NO_OPENER=1 (for every step, not only `open`) leaves the
stand-ins for the six openers (OPENERS) out and hides the system's, to see what WEEP does with no
opener. Run the driver inside the repo's nix-shell, which
supplies the libraries gpui dlopens.

A click is a press, a hold of XPROBE_CLICK_HOLD_MS (default 100) and a release: gpui's
InteractiveText drops a click whose press and release land in one frame, as xdotool's own does.

Fleet (`jetbrains-fleet` on PATH, or FLEET_EXE) runs inside bubblewrap with a scratch folder
mounted over the user's home and another over XDG_RUNTIME_DIR, in its own pid namespace: the
real profile cannot be reached, and stopping the run stops every process Fleet started. What
Fleet can no longer download is copied once from the user's own Fleet cache (FLEET_SEED below);
the config folder is made new for every run. A stand-in `xdg-open` (and one for each of gpui's
fallback openers) only records its arguments in d<N>/xdg-open.log.

A scene's chords are written as on Windows. Fleet's keymap gives Windows and Linux the same
chord for every action WEEP binds, so they are sent as written; a chord bound on Windows only is
reported. A scene may carry `steps` for `fleet_linux` / `weep_linux` to override the shared ones.

The X tools (Xvfb, xdotool, import, openbox) are taken from PATH; when one is missing they
are resolved once through `nix-shell -p` and remembered in <scratch>/tools.path.
"""
import json
import os
import shutil
import signal
import subprocess
import sys
import time

HERE = os.path.dirname(os.path.abspath(__file__))
# Under every WEEP run's settings, a scene's `weep-settings` over it.
WEEP_SETTINGS = {"weep.showFrameRate": False}
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
TOOLS = ("Xvfb", "xdotool", "import", "openbox")
NIX_PACKAGES = "xvfb xdotool imagemagick openbox"
LAVAPIPE = "/run/opengl-driver/share/vulkan/icd.d/lvp_icd.x86_64.json"
REAL_HOME = os.path.expanduser("~")
# Copied from the user's ~/.cache/JetBrains/Fleet into the scratch home when missing there
# (read only; nothing is written back). JetBrains stopped Fleet in December 2025, so what is
# not on the disk may not be downloadable any more: the bundled rust-analyzer (Smart Mode for
# Rust), the terminal's shell integration and the embedded browser (Markdown preview).
FLEET_SEED = ("language_server", "download-api")
FLEET_SEED_GLOBS = ("fleet-jcef-",)
# Carried over from the user's ~/.config/JetBrains/Fleet/localStorage: the licence agreement the
# user accepted for this Fleet version (without it Fleet opens on the agreement, which a probe
# must not answer for the user).
FLEET_CONFIG_SEED = ("license-agreement-submission.0.json",)
# Written into the workspace's `.fleet/settings.json` for a Fleet run unless the workspace has
# its own (see macprobe.py: the bundled rust-analyzer is older than the toolchain's proc-macro
# server, and its toast would sit over the editor's corner).
FLEET_WORKSPACE_SETTINGS = {"rust-analyzer.procMacro.enable": False}

# What a program may hand a URL or a file to: `xdg-open`, then the `open` crate's fallbacks
# (gpui's open_url tries them in this order, then the desktop portal over D-Bus). Each gets a
# recording stand-in; with XPROBE_NO_OPENER all are hidden. Without the stand-ins a WEEP link
# click once reached `gio`/`kde-open`, which started the desktop's real browser.
OPENERS = ("xdg-open", "gio", "gnome-open", "kde-open6", "kde-open5", "kde-open")

XKEYS = {
    "ctrl": "ctrl", "control": "ctrl", "alt": "alt", "shift": "shift", "win": "super", "cmd": "super",
    "meta": "super", "escape": "Escape", "esc": "Escape", "enter": "Return", "return": "Return",
    "tab": "Tab", "space": "space", "backspace": "BackSpace", "delete": "Delete", "insert": "Insert",
    "home": "Home", "end": "End", "pageup": "Prior", "pagedown": "Next", "up": "Up", "down": "Down",
    "left": "Left", "right": "Right", "menu": "Menu", "graveaccent": "grave", "backquote": "grave",
    "comma": "comma", "period": "period", "minus": "minus", "equals": "equal", "plus": "plus",
    "slash": "slash", "backslash": "backslash", "semicolon": "semicolon", "quote": "apostrophe", "apostrophe": "apostrophe",
    "openbracket": "bracketleft", "closebracket": "bracketright", "numpadenter": "KP_Enter",
    "numpaddivide": "KP_Divide", "numpadmultiply": "KP_Multiply", "numpadadd": "KP_Add",
    "numpadsubtract": "KP_Subtract", ",": "comma", ".": "period", "/": "slash", "\\": "backslash",
    ";": "semicolon", "'": "apostrophe", "[": "bracketleft", "]": "bracketright", "`": "grave",
    "=": "equal",
}


def die(msg):
    raise SystemExit(f"xprobe: {msg}")


# --- the run's folder, tools and environment --------------------------------------------------

class Run:
    def __init__(self, display, scale, scratch, online=False, trust=False, hide=()):
        self.display, self.scale, self.online, self.trust = display, scale, online, trust
        self.hide = [h for h in hide if h]
        self.scratch = os.path.abspath(scratch)
        self.root = os.path.join(self.scratch, f"d{display}")
        self.state_path = os.path.join(self.root, "state.json")
        self.state = {}
        os.makedirs(self.root, exist_ok=True)
        self.path = self.tool_path()

    def tool_path(self):
        """PATH with the openers' stand-ins first and the X tools on it."""
        bindir = os.path.join(self.root, "bin")
        os.makedirs(bindir, exist_ok=True)
        no_opener = bool(os.environ.get("XPROBE_NO_OPENER"))
        for name in OPENERS:
            stand_in = os.path.join(bindir, name)
            if no_opener:
                # No opener at all: the stand-ins gone and the system's hidden.
                if name not in self.hide:
                    self.hide.append(name)
                try:
                    os.remove(stand_in)
                except OSError:
                    pass
                continue
            with open(stand_in, "w") as fh:
                fh.write("#!/bin/sh\n# xprobe's stand-in: records what was to be opened, opens nothing.\n"
                         f"echo \"$(date +%FT%T) {'' if name == 'xdg-open' else name + ' '}$*\" "
                         f">> '{self.root}/xdg-open.log'\n")
            os.chmod(stand_in, 0o755)
        path = os.environ.get("PATH", "")
        if not all(shutil.which(t, path=path) for t in TOOLS):
            cache = os.path.join(self.scratch, "tools.path")
            if not os.path.exists(cache):
                line = "for t in %s; do dirname \"$(command -v $t)\"; done" % " ".join(TOOLS)
                r = subprocess.run(["nix-shell", "-p", *NIX_PACKAGES.split(), "--run", line],
                                   capture_output=True, text=True)
                dirs = sorted({d for d in r.stdout.split() if d.startswith("/")})
                if r.returncode != 0 or not dirs:
                    die(f"need {', '.join(TOOLS)} on PATH (nixpkgs: {NIX_PACKAGES})\n{r.stderr[-400:]}")
                with open(cache, "w") as fh:
                    fh.write(":".join(dirs))
            path = open(cache).read().strip() + ":" + path
            missing = [t for t in TOOLS if not shutil.which(t, path=path)]
            if missing:
                die(f"not found: {', '.join(missing)} (remove {cache} to resolve again)")
        if self.hide:
            path = self.path_without(path)
        return bindir + ":" + path

    def path_without(self, path):
        """One folder of links to every program on `path` but the hidden ones."""
        shadow = os.path.join(self.root, "path")
        shutil.rmtree(shadow, ignore_errors=True)
        os.makedirs(shadow)
        for folder in path.split(":"):
            try:
                names = os.listdir(folder)
            except OSError:
                continue
            for name in names:
                link = os.path.join(shadow, name)
                if name not in self.hide and not os.path.lexists(link):
                    os.symlink(os.path.join(folder, name), link)
        return shadow

    def env(self, **more):
        """The environment of everything the run starts: its own display, no Wayland."""
        e = dict(os.environ)
        for k in ("WAYLAND_DISPLAY", "WAYLAND_SOCKET", "XAUTHORITY", "DBUS_SESSION_BUS_ADDRESS",
                  "DESKTOP_STARTUP_ID", "XDG_ACTIVATION_TOKEN"):
            e.pop(k, None)
        e.update(DISPLAY=f":{self.display}", XDG_SESSION_TYPE="x11", PATH=self.path)
        if os.environ.get("XPROBE_NO_OPENER"):
            e.pop("BROWSER", None)
        else:
            e["BROWSER"] = os.path.join(self.root, "bin", "xdg-open")
        # The helpers write too (openbox its log, libX11 its compose cache): into the run's folder.
        for var, name in (("XDG_CONFIG_HOME", "config"), ("XDG_DATA_HOME", "data"),
                          ("XDG_CACHE_HOME", "cache"), ("XCOMPOSECACHE", "compose")):
            e[var] = os.path.join(self.root, "xdg", name)
            os.makedirs(e[var], exist_ok=True)
        e.update(more)
        return e

    def x(self, *args, check=True, stdin=None):
        r = subprocess.run([str(a) for a in args], env=self.env(), capture_output=True, text=True,
                           input=stdin)
        if check and r.returncode != 0:
            die(f"{' '.join(map(str, args))}: {r.stderr.strip() or r.stdout.strip()}")
        return r.stdout.strip()

    def spawn(self, name, cmd, env):
        log = open(os.path.join(self.root, f"{name}.log"), "w")
        return subprocess.Popen(cmd, env=env, stdin=subprocess.DEVNULL, stdout=log,
                                stderr=subprocess.STDOUT, start_new_session=True)

    def save(self):
        with open(self.state_path, "w") as fh:
            json.dump(self.state, fh)

    def load(self):
        if not os.path.exists(self.state_path):
            die(f"nothing is open on display :{self.display} (no {self.state_path})")
        self.state = json.load(open(self.state_path))
        return self.state


# --- the display ------------------------------------------------------------------------------

def start_display(run, size, pos):
    sock = f"/tmp/.X11-unix/X{run.display}"
    if os.path.exists(sock) and not listening(sock):
        clear_display(run)          # a killed server's socket
    if os.path.exists(sock):
        die(f"display :{run.display} is in use ({sock} exists); pick another --display, or "
            f"`xprobe.py --display {run.display} close` if an earlier run of yours left it")
    w = int((pos[0] + size[0]) * run.scale) + 40
    h = int((pos[1] + size[1]) * run.scale) + 40
    xvfb = run.spawn("xvfb", ["Xvfb", f":{run.display}", "-screen", "0", f"{w}x{h}x24",
                              "-nolisten", "tcp", "-dpi", str(round(96 * run.scale))], run.env())
    run.state = {"xvfb": xvfb.pid, "screen": [w, h], "scale": run.scale}
    run.save()
    deadline = time.time() + 10
    while not os.path.exists(sock):
        if xvfb.poll() is not None or time.time() > deadline:
            die(f"Xvfb did not come up on :{run.display}: see {run.root}/xvfb.log")
        time.sleep(0.1)
    # No decorations and no placement policy: the window is the client area, where it is put.
    rc = os.path.join(run.root, "openbox.xml")
    with open(rc, "w") as fh:
        fh.write('<?xml version="1.0"?>\n<openbox_config xmlns="http://openbox.org/3.4/rc">\n'
                 '<focus><focusNew>yes</focusNew><followMouse>no</followMouse></focus>\n'
                 '<applications><application class="*"><decor>no</decor><focus>yes</focus>'
                 '</application></applications>\n</openbox_config>\n')
    ob = run.spawn("openbox", ["openbox", "--config-file", rc, "--sm-disable"], run.env())
    run.state["openbox"] = ob.pid
    run.save()
    time.sleep(0.8)


def listening(sock):
    import socket
    probe = socket.socket(socket.AF_UNIX)
    try:
        probe.connect(sock)
        return True
    except OSError:
        return False
    finally:
        probe.close()


def clear_display(run):
    for path in (f"/tmp/.X11-unix/X{run.display}", f"/tmp/.X{run.display}-lock"):
        try:
            os.remove(path)
        except OSError:
            pass


def stop(run):
    """Stop the editor, the window manager and the display, whatever state they are in."""
    s = run.state
    for key in ("editor", "openbox", "xvfb"):
        pid = s.get(key)
        if not pid:
            continue
        # SIGKILL goes to the whole group even when the leader is gone: Fleet's sandbox has a
        # second bwrap (the init of its pid namespace) that ignores SIGTERM and, started by
        # `open` without --die-with-parent, outlived the first.
        for sig, wait in ((signal.SIGTERM, 5), (signal.SIGKILL, 2)):
            try:
                os.killpg(pid, sig)
            except ProcessLookupError:
                break
            deadline = time.time() + wait
            while time.time() < deadline and group_alive(pid):
                time.sleep(0.1)
    if s.get("xvfb"):
        clear_display(run)
    for path in (run.state_path, s.get("written")):
        try:
            os.remove(path)
        except (OSError, TypeError):
            pass
    run.state = {}


def group_alive(pgid):
    """Whether any process is left in the group (zombies of ours are reaped first)."""
    alive(pgid)
    try:
        os.killpg(pgid, 0)
        return True
    except ProcessLookupError:
        return False
    except PermissionError:
        return True


def alive(pid):
    try:
        os.waitpid(pid, os.WNOHANG)
    except (ChildProcessError, OSError):
        pass
    try:
        with open(f"/proc/{pid}/stat") as fh:
            return fh.read().rsplit(")", 1)[1].split()[0] != "Z"
    except OSError:
        return False


# --- windows ----------------------------------------------------------------------------------

def geometry(run, wid):
    out = run.x("xdotool", "getwindowgeometry", "--shell", wid, check=False)
    g = dict(line.split("=", 1) for line in out.splitlines() if "=" in line)
    try:
        return int(g["X"]), int(g["Y"]), int(g["WIDTH"]), int(g["HEIGHT"])
    except KeyError:
        return None


def editor_window(run, min_size=(400, 300)):
    """The largest visible window with a class (a client, not the window manager's frame around
    it) on the display: it holds nothing but the editor."""
    best = None
    for wid in run.x("xdotool", "search", "--maxdepth", "2", "--onlyvisible", "--class", ".", check=False).split():
        g = geometry(run, wid)
        if not g or g[2] < min_size[0] or g[3] < min_size[1] or g[2:] == tuple(run.state["screen"]):
            continue
        if best is None or g[2] * g[3] > best[1][2] * best[1][3]:
            best = (wid, g)
    return best


def wait_for_window(run, timeout, name):
    deadline = time.time() + timeout
    seen, since = None, 0
    while time.time() < deadline:
        if not alive(run.state["editor"]):
            die(f"{name} ended before it showed a window:\n{log_tail(run, name)}")
        w = editor_window(run)
        if w and seen == w[0]:
            if time.time() - since > 1.0:       # the same window for a second: not a splash
                return w
        elif w:
            seen, since = w[0], time.time()
        time.sleep(0.25)
    die(f"no window from {name} within {timeout}s:\n{log_tail(run, name)}")


def log_tail(run, name, lines=15):
    try:
        with open(os.path.join(run.root, f"{name}.log"), errors="replace") as fh:
            return "".join(fh.readlines()[-lines:])
    except OSError:
        return ""


def place(run, size, pos):
    s = run.state
    k = run.scale
    want = (round(pos[0] * k), round(pos[1] * k), round(size[0] * k), round(size[1] * k))
    for _ in range(5):
        run.x("xdotool", "windowsize", s["window"], want[2], want[3])
        run.x("xdotool", "windowmove", s["window"], want[0], want[1])
        time.sleep(0.5)
        g = geometry(run, s["window"])
        if g and g[2:] == want[2:]:     # the position is off by the window manager's 1 px border
            break
    else:
        print(f"xprobe: the window is {g}, wanted {want}", file=sys.stderr)
    s["bounds"] = list(g)
    run.save()


def refresh(run):
    g = geometry(run, run.state["window"])
    if g:
        run.state["bounds"] = list(g)
    return run.state["bounds"]


def focus(run):
    run.x("xdotool", "windowactivate", run.state["window"], check=False)


def at(run, x, y):
    """Window-relative logical pixels to screen pixels."""
    b = run.state["bounds"]
    return b[0] + round(float(x) * run.scale), b[1] + round(float(y) * run.scale)


def shot(run, out):
    b = refresh(run)
    os.makedirs(os.path.dirname(os.path.abspath(out)), exist_ok=True)
    run.x("import", "-window", "root", "-crop", f"{b[2]}x{b[3]}+{b[0]}+{b[1]}", "+repage", out)
    return out


# --- launching --------------------------------------------------------------------------------

def find_weep():
    for c in [os.environ.get("WEEP_EXE"),
              os.path.join(os.environ.get("CARGO_TARGET_DIR", ""), "release", "weep"),
              os.path.join(REPO, "target", "release", "weep")]:
        if c and os.path.isfile(c):
            return c
    die("weep not found: `nix-shell --run 'cargo build --release -p weep'`, or set WEEP_EXE")


def fresh(path):
    shutil.rmtree(path, ignore_errors=True)
    os.makedirs(path)
    return path


def weep_command(run, workspace, extra):
    # XPROBE_KEEP_CONFIG=1 keeps the previous launch's config and XDG folders (session restore,
    # recent workspaces), Fleet's config folder too; a workspace of `-` starts either editor
    # with no argument (the start page, or what it restores).
    made = (lambda p: (os.makedirs(p, exist_ok=True), p)[1]) if os.environ.get("XPROBE_KEEP_CONFIG") else fresh
    # Its own runtime folder, as Fleet's sandbox has, and no session bus: gpui falls back to the
    # desktop portal over D-Bus when xdg-open fails, which must not reach the user's session.
    runtime = os.path.join(run.root, "weep-run")
    os.makedirs(runtime, mode=0o700, exist_ok=True)
    # XPROBE_BUS names a session bus the caller made for the run (a scratch Secret Service on
    # it, for the keyring); never the user's own.
    bus = os.environ.get("XPROBE_BUS") or f"unix:path={os.path.join(runtime, 'no-bus')}"
    own = (os.environ.get("DBUS_SESSION_BUS_ADDRESS"), f"unix:path=/run/user/{os.getuid()}/bus")
    if bus in own or f"/run/user/{os.getuid()}/" in bus:
        die("XPROBE_BUS is the user's own session bus: make one for the run")
    env = run.env(XDG_RUNTIME_DIR=runtime,
                  DBUS_SESSION_BUS_ADDRESS=bus,
                  WEEP_CONFIG_DIR=made(os.path.join(run.root, "weep-config")),
                  XDG_CONFIG_HOME=made(os.path.join(run.root, "weep-xdg", "config")),
                  XDG_DATA_HOME=made(os.path.join(run.root, "weep-xdg", "data")),
                  XDG_CACHE_HOME=made(os.path.join(run.root, "weep-xdg", "cache")),
                  GPUI_X11_SCALE_FACTOR=f"{run.scale:g}")
    if os.path.exists(LAVAPIPE):
        env.update(VK_DRIVER_FILES=LAVAPIPE, VK_ICD_FILENAMES=LAVAPIPE)
    run.state["weep_config"] = env["WEEP_CONFIG_DIR"]
    # The frame rate counter is on by default and draws the window again in every frame: a
    # probe measures without it unless it asks (a kept config keeps its file).
    settings = os.path.join(env["WEEP_CONFIG_DIR"], "settings.json")
    if not os.path.exists(settings):
        with open(settings, "w") as fh:
            json.dump(WEEP_SETTINGS, fh)
    return [find_weep(), *([] if workspace == "-" else [workspace]), *extra], env


def fleet_home(run):
    return os.path.join(run.root, "fleet-home")


def seed_fleet_home(run, workspace=None, settings=None):
    """The scratch home Fleet runs in: the cache kept between runs (seeded from the user's own
    on first use, read only), the config folder made new each time."""
    home = fleet_home(run)
    cache = os.path.join(home, ".cache", "JetBrains", "Fleet")
    real_cache = os.path.join(REAL_HOME, ".cache", "JetBrains", "Fleet")
    os.makedirs(cache, exist_ok=True)
    virgin = bool(os.environ.get("XPROBE_VIRGIN"))      # nothing of the user's: Fleet's first start
    names = [] if virgin else list(FLEET_SEED)
    if os.path.isdir(real_cache) and not virgin:
        names += [n for n in os.listdir(real_cache) if n.startswith(FLEET_SEED_GLOBS)]
    for name in names:
        src, dst = os.path.join(real_cache, name), os.path.join(cache, name)
        if os.path.isdir(src) and not os.path.exists(dst):
            shutil.copytree(src, dst + ".part", symlinks=True)
            os.rename(dst + ".part", dst)
        elif not os.path.exists(dst):
            print(f"xprobe: {src} is missing: Fleet will want to download it", file=sys.stderr)
    config = os.path.join(home, ".config", "JetBrains", "Fleet")
    if os.environ.get("XPROBE_KEEP_CONFIG") and os.path.isdir(config):
        # As for WEEP: the previous launch's config stays (what Fleet restores at its start).
        return home
    config = fresh(config)
    storage = os.path.join(config, "localStorage")
    os.makedirs(storage)
    real_storage = os.path.join(REAL_HOME, ".config", "JetBrains", "Fleet", "localStorage")
    for name in () if virgin else FLEET_CONFIG_SEED:
        src = os.path.join(real_storage, name)
        if os.path.isfile(src):
            shutil.copy(src, os.path.join(storage, name))
        else:
            print(f"xprobe: {src} is missing: Fleet will open on its licence agreement",
                  file=sys.stderr)
    with open(os.path.join(config, "settings.json"), "w") as fh:
        json.dump(settings or {}, fh, indent=2)
    if run.trust and workspace:
        # What "Trust and Open" leaves behind: the folder in the trusted list, under the host
        # id of the profile (Fleet makes one up on a first start; here it is given).
        host = "xprobe00000000000000"
        with open(os.path.join(storage, "host_identity.1.json"), "w") as fh:
            json.dump({"hostId": host, "userId": "xprobe00000000000001"}, fh)
        path = {"root": {"type": "/"}, "components": [c for c in workspace.split("/") if c]}
        os.makedirs(os.path.join(storage, "trusted"))
        with open(os.path.join(storage, "trusted", "fileAddresses.1.json"), "w") as fh:
            json.dump({"smartModeOn": [{"fsdId": host, "path": path}], "smartModeOff": []}, fh)
    for name in (".local/share", "run"):
        os.makedirs(os.path.join(home, name), exist_ok=True)
    return home


def find_bwrap(fleet):
    found = shutil.which("bwrap")
    if found:
        return found
    try:        # the nixpkgs wrapper names the one it uses
        for word in open(fleet, errors="replace").read().split():
            if word.endswith("/bin/bwrap") and os.path.isfile(word):
                return word
    except OSError:
        pass
    die("bubblewrap (bwrap) not found: Fleet is only run with the real home out of reach")


def fleet_command(run, workspace, settings, hold=True):
    fleet = shutil.which(os.environ.get("FLEET_EXE", "jetbrains-fleet"))
    if not fleet:
        die("Fleet not found: `jetbrains-fleet` on PATH, or set FLEET_EXE")
    home = seed_fleet_home(run, None if workspace == "-" else workspace, settings)
    run.state["written"] = None if workspace == "-" else with_workspace_settings(workspace)
    runtime = os.environ.get("XDG_RUNTIME_DIR")
    cmd = [find_bwrap(fleet), "--dev-bind", "/", "/", "--proc", "/proc",
           "--bind", home, REAL_HOME, "--unshare-pid"]
    if hold:
        cmd += ["--die-with-parent"]       # a killed driver takes Fleet with it
    if runtime and os.path.isdir(runtime):
        cmd += ["--bind", os.path.join(home, "run"), runtime]
    if not run.online:
        cmd += ["--unshare-net"]
    if workspace != "-" and os.path.commonpath([workspace, REAL_HOME]) == REAL_HOME:
        cmd += ["--bind", workspace, workspace]     # a workspace under the home stays in reach
    # A workspace of `-` starts Fleet with no argument (what it restores, or its startup page).
    cmd += ["--chdir", "/", "--", fleet, *([] if workspace == "-" else [workspace])]
    env = run.env(HOME=REAL_HOME, XDG_CONFIG_HOME=os.path.join(REAL_HOME, ".config"),
                  XDG_DATA_HOME=os.path.join(REAL_HOME, ".local", "share"),
                  XDG_CACHE_HOME=os.path.join(REAL_HOME, ".cache"),
                  JAVA_TOOL_OPTIONS=f"-Dsun.java2d.uiScale={run.scale:g}")
    src = rust_src()
    if src:
        env.setdefault("RUST_SRC_PATH", src)
    return cmd, env


def rust_src():
    """The standard library's source for Fleet's bundled rust-analyzer. A nixpkgs rustc has no
    rust-src in its sysroot; the rust-analyzer on PATH is a wrapper naming the path it uses."""
    try:
        text = open(shutil.which("rust-analyzer") or "", errors="replace").read(20000)
    except OSError:
        return None
    for word in text.replace("'", " ").replace('"', " ").replace("}", " ").split():
        if word.startswith("/") and "rust-lib-src" in word and os.path.isdir(word):
            return word
    return None


def launch(run, editor, workspace, size, pos, extra=(), settings=None, hold=True):
    start_display(run, size, pos)
    if editor == "fleet":
        cmd, env = fleet_command(run, workspace, settings, hold)
        timeout = 180
    elif editor == "weep":
        cmd, env = weep_command(run, workspace, list(extra))
        timeout = 60
    else:
        die(f"unknown editor {editor!r}")
    proc = run.spawn(editor, cmd, env)
    run.state.update(editor=proc.pid, name=editor)
    run.save()
    wid, _ = wait_for_window(run, timeout, editor)
    run.state["window"] = wid
    time.sleep(1.0)
    focus(run)
    place(run, size, pos)
    # Park the pointer on the empty middle of the status bar (as macprobe.py): over the text
    # Smart Mode's hover card would open and leak into the shots.
    run.x("xdotool", "mousemove", *at(run, size[0] / 2, size[1] - 8))
    return run.state


def with_workspace_settings(workspace):
    path = os.path.join(workspace, ".fleet", "settings.json")
    if os.path.exists(path):
        return None
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as fh:
        json.dump(FLEET_WORKSPACE_SETTINGS, fh, indent=2)
    return path


# --- steps ------------------------------------------------------------------------------------

def windows_only_chords():
    with open(os.path.join(REPO, "crates", "weep", "assets", "keymap", "default.json")) as fh:
        rows = json.load(fh)["keymap"]
    return {r["win"]: r.get("linux", r.get("key")) for r in rows
            if r.get("win") and r.get("win") != r.get("linux", r.get("key"))}


WINDOWS_ONLY = None


def xkey(chord):
    """A scene's chord (`ctrl+shift+k`, `escape`) in xdotool's spelling."""
    global WINDOWS_ONLY
    if WINDOWS_ONLY is None:
        WINDOWS_ONLY = windows_only_chords()
    spelled = chord.lower().replace("+", "-") if chord not in ("+", "-") else chord
    if spelled in WINDOWS_ONLY:
        other = WINDOWS_ONLY[spelled]
        print(f"xprobe: {chord} is the Windows chord; Linux has {other or 'none'}", file=sys.stderr)
        if other:
            spelled = other
    parts = spelled.split("-") if spelled not in ("+", "-") else [spelled]
    out = []
    for p in parts:
        if p.startswith("digit"):
            p = p[5:]
        if p in XKEYS:
            out.append(XKEYS[p])
        elif len(p) > 1 and p[0] == "f" and p[1:].isdigit() and 1 <= int(p[1:]) <= 12:
            # By keycode (evdev's, which Xvfb has): asked for the keysym F2, xdotool holds
            # Alt for it (the server's keymap has a VT switch on the key's upper levels and
            # xdotool picks a level it reaches with Alt), so the editor got Alt+F2.
            n = int(p[1:])
            out.append(str(66 + n if n <= 10 else 84 + n))
        elif len(p) == 1:
            out.append(p)
        else:
            die(f"no X key for {p!r} in chord {chord!r}")
    return "+".join(out)


INPUT_STEPS = ("key", "keyheld", "type", "move", "click", "drag", "hover", "mousedown", "mouseup",
               "wheel", "keydown", "keyup")


def do(run, step, out_dir=".", prefix="shot"):
    op, *a = step
    x = run.x
    if op in INPUT_STEPS:
        refresh(run)
    if op == "key":
        for chord in a:
            for stroke in chord.split():        # `ctrl+k ctrl+s` is two strokes
                x("xdotool", "key", "--clearmodifiers", xkey(stroke))
                time.sleep(0.05)
    elif op == "keyheld":
        # A key while a `mousedown` holds a button (Escape in a drag). `key` cannot: xdotool's
        # --clearmodifiers counts held buttons as modifiers, so it releases the button, sends
        # the key and presses the button again, and the editor sees a drop before the key.
        for chord in a:
            for stroke in chord.split():
                x("xdotool", "key", xkey(stroke))
                time.sleep(0.05)
    elif op in ("keydown", "keyup"):
        # ["keydown", "ctrl"]: a key held across later steps (Ctrl through Ctrl+Tab's
        # Tabs), let go by ["keyup", "ctrl"].
        for name in a:
            x("xdotool", op, XKEYS.get(name, name))
    elif op == "type":
        x("xdotool", "type", "--delay", "25", a[0])
    elif op in ("move", "hover"):
        x("xdotool", "mousemove", *at(run, a[0], a[1]))
        if op == "hover":
            time.sleep(float(a[2]) / 1000)
    elif op == "click":
        # ["click", kind, mods]: kind left, right or double; mods such as "alt" or "alt+shift".
        kind = a[0] if a else "left"
        mods = [XKEYS[m] for m in a[1].split("+")] if len(a) > 1 else []
        for m in mods:
            x("xdotool", "keydown", m)
        if kind == "double":
            x("xdotool", "click", "--repeat", "2", "--delay", "60", "1")
        else:
            # Press, a frame or more, release: gpui's InteractiveText (the Markdown preview's
            # links) drops a click whose press and release land in one frame.
            button = "3" if kind == "right" else "1"
            x("xdotool", "mousedown", button)
            time.sleep(float(os.environ.get("XPROBE_CLICK_HOLD_MS", "100")) / 1000)
            x("xdotool", "mouseup", button)
        for m in reversed(mods):
            x("xdotool", "keyup", m)
    elif op == "drag":
        x1, y1, x2, y2 = map(float, a[:4])
        x("xdotool", "mousemove", *at(run, x1, y1))
        x("xdotool", "mousedown", "1")
        for k in range(1, 11):
            x("xdotool", "mousemove", *at(run, x1 + (x2 - x1) * k / 10, y1 + (y2 - y1) * k / 10))
            time.sleep(0.02)
        x("xdotool", "mouseup", "1")
    elif op == "mousedown":
        x("xdotool", "mousedown", "1")
    elif op == "mouseup":
        x("xdotool", "mouseup", "1")
    elif op == "wheel":
        # As winprobe: one notch per unit, positive scrolls up (X button 4, down is 5);
        # ["wheel", n, mods] holds mods such as "ctrl" or "ctrl+alt" meanwhile, as `click`.
        n = int(a[0])
        mods = [XKEYS[m] for m in a[1].split("+")] if len(a) > 1 else []
        for m in mods:
            x("xdotool", "keydown", m)
        x("xdotool", "click", "--repeat", abs(n), "--delay", "50", "4" if n > 0 else "5")
        for m in reversed(mods):
            x("xdotool", "keyup", m)
    elif op == "weep-settings":
        config = run.state.get("weep_config")
        if not config:
            die("weep-settings needs a WEEP launch")
        with open(os.path.join(config, "settings.json"), "w") as fh:
            json.dump({**WEEP_SETTINGS, **a[0]}, fh)
    elif op == "wait":
        time.sleep(float(a[0]) / 1000)
    elif op == "shot":
        out = a[0] if a[0].endswith(".png") else os.path.join(out_dir, f"{prefix}-{a[0]}.png")
        print(shot(run, out))
    elif op == "pixel":
        px, py = at(run, a[0], a[1])
        txt = x("import", "-window", "root", "-crop", f"1x1+{px}+{py}", "+repage", "-depth", "8", "txt:-")
        print(next((w for w in txt.split() if w.startswith("#") and len(w) >= 7), txt)[:7].lower())
    elif op in ("maximize", "restore"):
        flag = "--add" if op == "maximize" else "--remove"
        for state in ("MAXIMIZED_VERT", "MAXIMIZED_HORZ"):
            x("xdotool", "windowstate", flag, state, run.state["window"])
        time.sleep(0.5)
        refresh(run)
    elif op == "place":
        place(run, a[0], a[1])
    elif op == "focus":
        focus(run)
    else:
        die(f"unknown step {step!r}")
    if op in ("key", "keyheld", "type", "click", "drag", "wheel", "mousedown", "mouseup"):
        time.sleep(0.05)


def steps_for(scene, editor):
    steps = scene.get("steps", {})
    return steps.get(f"{editor}_linux", steps.get(editor, steps.get("both", [])))


def run_scene(run, scene_path, editor, workspace, out_dir):
    with open(scene_path) as fh:
        scene = json.load(fh)
    name = os.path.splitext(os.path.basename(scene_path))[0]
    size = tuple(scene.get("size", [1280, 800]))
    pos = tuple(scene.get("pos", [100, 100]))
    extra = [a.replace("{workspace}", workspace) for a in scene.get(f"{editor}_args", [])]
    try:
        launch(run, editor, workspace, size, pos, extra, scene.get("fleet_settings"))
        time.sleep(scene.get("settle_ms", 4000) / 1000)
        focus(run)
        for step in steps_for(scene, editor):
            do(run, step, out_dir, f"{name}-{editor}")
    finally:
        stop(run)


# --- cli --------------------------------------------------------------------------------------

def main(argv):
    opts = {"--display": "81", "--scale": "2", "--hide": "", "--scratch": os.environ.get(
        "XPROBE_SCRATCH", f"/tmp/weep-xprobe-{os.getuid()}"), "--fleet-settings": None}
    flags, args = set(), []
    it = iter(argv)
    for a in it:
        if a in opts:
            opts[a] = next(it)
        elif a in ("--online", "--trust"):
            flags.add(a)
        elif a == "--":
            args.append(a)
            args.extend(it)
        else:
            args.append(a)
    if not args:
        print(__doc__)
        return 2
    display = int(opts["--display"])
    if display < 2:
        die("displays :0 and :1 are a desktop's; pick a number of your own")
    run = Run(display, float(opts["--scale"]), opts["--scratch"], "--online" in flags, "--trust" in flags,
              opts["--hide"].split(","))
    cmd, args = args[0], args[1:]
    if cmd == "run" and len(args) == 4:
        run_scene(run, args[0], args[1], os.path.abspath(args[2]), args[3])
    elif cmd == "open" and len(args) >= 2:
        extra = args[args.index("--") + 1:] if "--" in args else []
        try:
            settings = None
            if opts["--fleet-settings"]:
                with open(opts["--fleet-settings"]) as fh:
                    settings = json.load(fh)
            print(json.dumps(launch(run, args[0], args[1] if args[1] == "-" else os.path.abspath(args[1]), (1280, 800), (100, 100), extra,
                                    settings=settings, hold=False)))
        except BaseException:
            stop(run)
            raise
    elif cmd == "close":
        if os.path.exists(run.state_path):
            run.load()
        stop(run)
    elif cmd == "seed":
        print(seed_fleet_home(run))
    elif cmd == "windows":
        # The editor's windows on the display; `windows N` makes the N-th (largest first)
        # the one later steps go to and places it as `open` does.
        run.load()
        found = []
        for wid in run.x("xdotool", "search", "--maxdepth", "2", "--onlyvisible", "--class", ".",
                         check=False).split():
            g = geometry(run, wid)
            if g and g[2] >= 400 and g[3] >= 300 and g[2:] != tuple(run.state["screen"]):
                found.append((wid, g))
        found.sort(key=lambda w: -w[1][2] * w[1][3])
        for i, (wid, g) in enumerate(found):
            print(i, wid, g, "*" if wid == run.state.get("window") else "")
        if args and found:
            run.state["window"] = found[int(args[0])][0]
            run.save()
            focus(run)
            place(run, (1280, 800), (100, 100))
    elif cmd in (*INPUT_STEPS, "wait", "shot", "pixel", "focus", "maximize", "restore"):
        run.load()
        step = [cmd, *args]
        if cmd == "shot" and args and not args[0].endswith(".png"):
            step = [cmd, args[0] + ".png"]
        do(run, step)
    else:
        print(__doc__)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
