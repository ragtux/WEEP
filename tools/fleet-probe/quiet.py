#!/usr/bin/env python3
"""The quiet test of a phase 2 milestone (`docs/roadmap.md`, "When a phase 2 milestone ends"):
every scene played on WEEP through `xprobe.py` on the Fleet fixture, the programs WEEP starts
meanwhile recorded, and each shot compared with Fleet's through `compare.py`.

    quiet.py [--weep EXE[,EXE2]] [--fleet-shots DIR[,DIR...]] [--displays FIRST] [--jobs N]
             [--scenes a,b,...] <out dir>

    --weep         WEEP binaries to play (default target/release/weep); with two, each scene
                   is played on both (displays FIRST.. and FIRST+20..) and their results set
                   side by side, so a difference names the build that made it.
    --fleet-shots  folders holding Fleet's shots (`<scene>-fleet-<shot>.png`); of several
                   with the same name the newest is taken. Without it no comparison is made.
    --displays     the first X display number (default 171); one per job and binary.
    --jobs         scenes at once per binary (default 6).
    --scenes       only these (default: every scene file with WEEP steps).
    --compare-only play nothing: compare the shots and procs.json an earlier run left in
                   the out dir.

Run it inside the repo's nix-shell (gpui's libraries). With Pillow importable (inside that,
`nix-shell -p python3Packages.pillow strace`) the shots are compared in this process' Python;
without it each comparison goes through its own `nix-shell -p python3Packages.pillow`, which
is slow (seconds a shot). Each scene gets a fixture made anew under the out dir:
`make-conflicts.py hunks` for `hunks` and `confirm-check` (and `--hide
cargo,rust-analyzer,rustup`, as M10's pass ran them), `make-fixture.py` with the error line of
`problems-forms` appended for that scene, `make-fixture.py` for the rest.

The process record: with `strace` on PATH (`nix-shell -p strace`) WEEP is started under
`strace -f --seccomp-bpf --kill-on-exit -e trace=execve`, so every program it or its children
execute is in `<out>/<build>/<scene>.execve`, however short-lived; without strace every process
descended from WEEP is sampled from /proc every 0.2 s, which misses short ones.
`<out>/<build>/procs.json` lists, per scene, each program's name with its first arguments. `<out>/report.txt` sums it up: the programs per build, those
one build starts and the other does not, and per shot compare.py's verdict (and, with two
builds, whether the two builds' shots are equal to the pixel).

XPROBE's own isolation applies (scratch config and XDG folders, stand-in openers, no session
bus). Add `XDG_CACHE_HOME` and `npm_config_cache` of your own to the environment when a
JavaScript server may start.
"""
import concurrent.futures as cf
import glob
import json
import os
import re
import shutil
import subprocess
import sys
import threading
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.abspath(os.path.join(HERE, "..", ".."))
FIXTURE = "probe-fixture-with-a-deliberately-long-workspace-name"
PROBLEMS_LINE = ('fn extra() -> u32 { let value: u32 = "a string that is certainly not a '
                 'number of any kind"; value }\n')
HUNKS = ("hunks", "confirm-check")
DRIVER = {"Xvfb", "openbox", "xdotool", "import", "python3", "nix-shell"}


def children_map():
    kids = {}
    for d in os.listdir("/proc"):
        if not d.isdigit():
            continue
        try:
            with open(f"/proc/{d}/stat") as fh:
                stat = fh.read()
            ppid = int(stat[stat.rindex(")") + 2:].split()[1])
            kids.setdefault(ppid, []).append(int(d))
        except (OSError, ValueError):
            pass
    return kids


def describe(pid):
    try:
        with open(f"/proc/{pid}/cmdline", "rb") as fh:
            argv = [a.decode(errors="replace") for a in fh.read().split(b"\0") if a]
        exe = os.path.basename(os.readlink(f"/proc/{pid}/exe"))
    except OSError:
        return None
    if not argv:
        return None
    return f"{exe}: {' '.join([os.path.basename(argv[0])] + argv[1:3])[:160]}"


def sample(root_pid, weep_exe, seen, stop):
    """Descendants of the WEEP process under root_pid, until stop is set."""
    real = os.path.realpath(weep_exe)
    while not stop.is_set():
        kids = children_map()
        todo, weeps = [root_pid], []
        while todo:
            p = todo.pop()
            for c in kids.get(p, []):
                try:
                    if os.path.realpath(f"/proc/{c}/exe") == real:
                        weeps.append(c)
                        continue
                except OSError:
                    pass
                todo.append(c)
        todo = list(weeps)
        while todo:
            p = todo.pop()
            for c in kids.get(p, []):
                d = describe(c)
                if d:
                    seen.add(d)
                todo.append(c)
        time.sleep(0.2)


def make_fixture(scene, base):
    os.makedirs(base, exist_ok=True)
    subprocess.run(["rm", "-rf", base], check=True)
    os.makedirs(base)
    if scene in HUNKS:
        ws = os.path.join(base, "hunks")
        subprocess.run([sys.executable, os.path.join(HERE, "make-conflicts.py"), "hunks", ws],
                       check=True, stdout=subprocess.DEVNULL)
        return ws
    ws = os.path.join(base, FIXTURE)
    subprocess.run([sys.executable, os.path.join(HERE, "make-fixture.py"), ws], check=True,
                   stdout=subprocess.DEVNULL)
    if scene == "problems-forms":
        with open(os.path.join(ws, "src", "main.rs"), "a") as fh:
            fh.write(PROBLEMS_LINE)
    return ws


def traced(exe, out, tag, scene):
    """A wrapper that starts exe under strace, or exe itself without strace."""
    strace = shutil.which("strace")
    if not strace:
        return exe, None
    log = os.path.join(out, tag, f"{scene}.execve")
    wrap = os.path.join(out, tag, f"{scene}.sh")
    with open(wrap, "w") as fh:
        fh.write(f'#!/bin/sh\nexec {strace} -f -qq -s 256 --seccomp-bpf --kill-on-exit -e trace=execve '
                 f'-e signal=none -o {log} {exe} "$@"\n')
    os.chmod(wrap, 0o755)
    return wrap, log


def execs(log, exe):
    seen = set()
    real = os.path.realpath(exe)
    try:
        lines = open(log, errors="replace").read().splitlines()
    except OSError:
        return seen
    for line in lines:
        m = re.search(r'execve\("([^"]*)", \[(.*?)\]', line)
        if not m or line.rstrip().endswith("= -1 ENOENT (No such file or directory)") or " = -1 " in line:
            continue
        if os.path.realpath(m.group(1)) == real:
            continue
        argv = re.findall(r'"((?:[^"\\]|\\.)*)"', m.group(2))
        name = os.path.basename(m.group(1))
        seen.add(f"{name}: {' '.join([os.path.basename(argv[0]) if argv else name] + argv[1:3])[:160]}")
    return seen


def play(scene, exe, display, out, tag):
    ws = make_fixture(scene, os.path.join(out, "fx", f"{tag}-{display}"))
    shots = os.path.join(out, tag)
    cmd = [sys.executable, os.path.join(HERE, "xprobe.py"), "--display", str(display),
           "--scratch", os.path.join(out, "x")]
    if scene in HUNKS:
        cmd += ["--hide", "cargo,rust-analyzer,rustup"]
    cmd += ["run", os.path.join(HERE, "scenes", f"{scene}.json"), "weep", ws, shots]
    run_exe, log = traced(exe, out, tag, scene)
    env = dict(os.environ, WEEP_EXE=run_exe)
    seen, stop = set(), threading.Event()
    t0 = time.time()
    proc = subprocess.Popen(cmd, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    th = threading.Thread(target=sample, args=(proc.pid, exe, seen, stop), daemon=True)
    if not log:
        th.start()
    text, _ = proc.communicate()
    stop.set()
    if log:
        seen = execs(log, exe)
    else:
        th.join()
    with open(os.path.join(out, tag, f"{scene}.log"), "w") as fh:
        fh.write(text)
    return scene, proc.returncode, sorted(seen), round(time.time() - t0)


def newest_fleet(dirs):
    best = {}
    for d in dirs:
        for p in glob.glob(os.path.join(d, "**", "*-fleet-*.png"), recursive=True):
            n = os.path.basename(p)
            if n not in best or os.path.getmtime(p) > os.path.getmtime(best[n]):
                best[n] = p
    return best


try:
    from PIL import Image, ImageChops
    HAVE_PIL = True
except ImportError:
    HAVE_PIL = False


def pixels_apart(a, b):
    """How many pixels two shots differ in (-1 when their sizes differ)."""
    if not HAVE_PIL:
        r = subprocess.run(["nix-shell", "-p", "imagemagick", "--run",
                            f"magick compare -metric AE {a} {b} null:"], capture_output=True, text=True)
        return (r.stderr.strip().split() or ["?"])[0]
    ia, ib = Image.open(a).convert("RGB"), Image.open(b).convert("RGB")
    if ia.size != ib.size:
        return -1
    diff = ImageChops.difference(ia, ib).convert("L").point(lambda v: 255 if v else 0)
    return diff.histogram()[255]


def compare_all(scenes, out, tags, fleet):
    rows = []
    for scene in scenes:
        path = os.path.join(HERE, "scenes", f"{scene}.json")
        with open(path) as fh:
            has_scans = bool(json.load(fh).get("scans"))
        names = sorted({os.path.basename(p).split(f"{scene}-weep-", 1)[1]
                        for t in tags for p in glob.glob(os.path.join(out, t, f"{scene}-weep-*.png"))})
        for shot in names:
            row = {"scene": scene, "shot": shot[:-4]}
            f = fleet.get(f"{scene}-fleet-{shot}")
            for t in tags:
                w = os.path.join(out, t, f"{scene}-weep-{shot}")
                if not os.path.exists(w):
                    row[t] = "missing"
                elif not f or not has_scans:
                    row[t] = "no fleet shot" if not f else "no scans"
                else:
                    script = os.path.join(HERE, "compare.py")
                    r = subprocess.run([sys.executable, script, path, f, w] if HAVE_PIL else
                                       ["nix-shell", "-p", "python3Packages.pillow", "--run",
                                        f"python3 {script} {path} {f} {w}"],
                                       capture_output=True, text=True)
                    with open(os.path.join(out, t, f"{scene}-{shot[:-4]}.cmp"), "w") as fh:
                        fh.write(r.stdout + r.stderr)
                    row[t] = "pass" if r.returncode == 0 else "differs"
            if len(tags) == 2:
                a, b = (os.path.join(out, t, f"{scene}-weep-{shot}") for t in tags)
                if os.path.exists(a) and os.path.exists(b):
                    row["pixels"] = str(pixels_apart(a, b))
            rows.append(row)
    return rows


def main(argv):
    opts = {"--weep": os.path.join(REPO, "target", "release", "weep"), "--fleet-shots": "",
            "--displays": "171", "--jobs": "6", "--scenes": ""}
    args, it, compare_only = [], iter(argv), False
    for a in it:
        if a == "--compare-only":
            compare_only = True
        elif a in opts:
            opts[a] = next(it)
        else:
            args.append(a)
    if len(args) != 1:
        print(__doc__)
        return 2
    out = os.path.abspath(args[0])
    exes = opts["--weep"].split(",")
    tags = [os.path.basename(e) for e in exes]
    if len(set(tags)) != len(tags):
        tags = [f"b{i}" for i in range(len(exes))]
    scenes = [s for s in opts["--scenes"].split(",") if s] or sorted(
        os.path.basename(p)[:-5] for p in glob.glob(os.path.join(HERE, "scenes", "*.json"))
        if any(k.startswith("weep") or k == "both" for k in json.load(open(p)).get("steps", {})))
    jobs, first = int(opts["--jobs"]), int(opts["--displays"])
    procs = {t: {} for t in tags}
    if compare_only:
        for t in tags:
            with open(os.path.join(out, t, "procs.json")) as fh:
                procs[t] = json.load(fh)
        scenes = [s for s in scenes if all(s in procs[t] for t in tags)]
    # A pool per build, each with its own displays: the builds play side by side.
    pools, futs = [], []
    for bi, (exe, tag) in enumerate(zip(exes, tags) if not compare_only else []):
        os.makedirs(os.path.join(out, tag), exist_ok=True)
        free = [first + 20 * bi + k for k in range(jobs)]
        lock = threading.Lock()

        def job(scene, exe=exe, tag=tag, free=free, lock=lock):
            with lock:
                d = free.pop(0)
            try:
                return tag, play(scene, exe, d, out, tag)
            finally:
                with lock:
                    free.append(d)
        pools.append(cf.ThreadPoolExecutor(jobs))
        futs += [pools[-1].submit(job, s) for s in scenes]
    for f in cf.as_completed(futs):
        tag, (scene, code, seen, secs) = f.result()
        procs[tag][scene] = {"exit": code, "seconds": secs, "programs": seen}
        print(f"{tag} {scene}: exit {code}, {secs} s, {len(seen)} programs", flush=True)
    for p in pools:
        p.shutdown()
    for t in tags if not compare_only else []:
        with open(os.path.join(out, t, "procs.json"), "w") as fh:
            json.dump(procs[t], fh, indent=1, sort_keys=True)
    fleet = newest_fleet([d for d in opts["--fleet-shots"].split(",") if d])
    rows = compare_all(scenes, out, tags, fleet) if fleet else []
    rep = []
    progs = {t: sorted({p.split(":")[0] for s in procs[t].values() for p in s["programs"]}) for t in tags}
    for t in tags:
        rep.append(f"programs started by {t}: {', '.join(progs[t]) or 'none'}")
    if len(tags) == 2:
        a, b = (set(progs[t]) for t in tags)
        rep.append(f"only {tags[0]}: {sorted(a - b)}; only {tags[1]}: {sorted(b - a)}")
        for s in scenes:
            pa = {p.split(":")[0] for p in procs[tags[0]].get(s, {}).get("programs", [])}
            pb = {p.split(":")[0] for p in procs[tags[1]].get(s, {}).get("programs", [])}
            if pa != pb:
                rep.append(f"  {s}: only {tags[0]} {sorted(pa - pb)}, only {tags[1]} {sorted(pb - pa)}")
    for t in tags:
        bad = [s for s, v in procs[t].items() if v["exit"]]
        if bad:
            rep.append(f"{t}: driver failed on {', '.join(sorted(bad))}")
    for r in rows:
        rep.append("\t".join([r["scene"], r["shot"]] + [r[t] for t in tags] + ([r.get("pixels", "")] if len(tags) == 2 else [])))
    with open(os.path.join(out, "report.txt"), "w") as fh:
        fh.write("\n".join(rep) + "\n")
    print("\n".join(rep))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
