#!/usr/bin/env python3
"""The git fixtures of the M10 git pass (docs/fleet-probe.md, "M10 pass: git").

    make-conflicts.py merge  <dir>   a merge stopped on UU, AA, DU and UD files, origin a bare repo
    make-conflicts.py rebase <dir>   a rebase of feature onto main stopped on the same four files
    make-conflicts.py branch <dir>   a clean repo with main, feature and an origin (for branches)
    make-conflicts.py hunks  <dir>   branch, one commit ahead, three unstaged changes in src/main.rs
"""
import os
import shutil
import subprocess
import sys

ENV = dict(os.environ, GIT_AUTHOR_DATE="2026-01-01T00:00:00Z", GIT_COMMITTER_DATE="2026-01-01T00:00:00Z",
           GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_SYSTEM="/dev/null")


def g(repo, *args, check=True):
    return subprocess.run(["git", "-c", "user.name=Probe", "-c", "user.email=probe@example.com",
                           "-c", "init.defaultBranch=main", "-c", "commit.gpgsign=false", *args],
                          cwd=repo, env=ENV, check=check, capture_output=True, text=True)


def write(repo, name, text):
    path = os.path.join(repo, name)
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w") as fh:
        fh.write(text)


BASE = "".join(f"    let v{i} = {i};\n" for i in range(1, 25))
MAIN_RS = "fn main() {\n" + BASE + "    println!(\"done\");\n}\n"


def lines_replace(text, repl):
    lines = text.splitlines(keepends=True)
    for idx, new in repl.items():
        lines[idx] = new
    return "".join(lines)


def base_repo(d):
    shutil.rmtree(d, ignore_errors=True)
    os.makedirs(d)
    remote = d + "-origin.git"
    shutil.rmtree(remote, ignore_errors=True)
    subprocess.run(["git", "init", "-q", "--bare", "-b", "main", remote], check=True, env=ENV)
    g(d, "init", "-q", "-b", "main")
    g(d, "config", "user.name", "Probe")          # the editors commit with the repo's own config
    g(d, "config", "user.email", "probe@example.com")
    write(d, "src/main.rs", MAIN_RS)
    write(d, "Cargo.toml", '[package]\nname = "conflicts"\nversion = "0.1.0"\nedition = "2021"\n')
    write(d, "gone_us.txt", "deleted on main, edited on feature\nline two\n")
    write(d, "gone_them.txt", "edited on main, deleted on feature\nline two\n")
    write(d, "README.md", "# Conflicts\n\nA fixture.\n")
    g(d, "add", "-A")
    g(d, "commit", "-q", "-m", "Base")
    g(d, "remote", "add", "origin", remote)
    g(d, "push", "-q", "-u", "origin", "main")
    return d


def feature(d):
    g(d, "checkout", "-q", "-b", "feature")
    write(d, "src/main.rs", lines_replace(MAIN_RS, {
        2: "    let v2 = 200; // feature\n",
        8: "    let v8 = 8; // feature only\n",
        14: "    let v14 = 1400; // feature\n    let extra = v14 + 1;\n",
    }))
    write(d, "added.txt", "added on feature\nsecond line from feature\n")
    write(d, "gone_us.txt", "deleted on main, edited on feature\nline two, edited on feature\n")
    os.remove(os.path.join(d, "gone_them.txt"))
    g(d, "add", "-A")
    g(d, "commit", "-q", "-m", "Feature changes")
    g(d, "checkout", "-q", "main")


def mainline(d):
    write(d, "src/main.rs", lines_replace(MAIN_RS, {
        2: "    let v2 = 2000; // main\n",
        20: "    let v20 = 20; // main only\n",
        14: "    let v14 = 14000; // main\n",
    }))
    write(d, "added.txt", "added on main\nsecond line from main\n")
    os.remove(os.path.join(d, "gone_us.txt"))
    write(d, "gone_them.txt", "edited on main, deleted on feature\nline two, edited on main\n")
    g(d, "add", "-A")
    g(d, "commit", "-q", "-m", "Main changes")


def main():
    kind, d = sys.argv[1], os.path.abspath(sys.argv[2])
    base_repo(d)
    if kind == "merge":
        feature(d)
        mainline(d)
        g(d, "merge", "feature", check=False)
    elif kind == "rebase":
        feature(d)
        mainline(d)
        g(d, "checkout", "-q", "feature")
        # Only main.rs conflicts in a rebase of feature onto main if the others were resolved;
        # keep the whole set: the rebase stops on the first commit.
        g(d, "rebase", "main", check=False)
    elif kind in ("branch", "hunks"):
        feature(d)
        g(d, "push", "-q", "origin", "feature")
        if kind == "hunks":   # one commit ahead of origin, then three unstaged changes
            write(d, "README.md", "# Conflicts\n\nA fixture, ahead by one.\n")
            g(d, "commit", "-q", "-am", "Local commit")
            p = os.path.join(d, "src/main.rs")
            lines = open(p).read().splitlines(keepends=True)
            lines[3] = "    let v3 = 333; // changed\n"
            lines.insert(10, "    let added_a = 1;\n    let added_b = 2;\n")
            del lines[20]
            open(p, "w").write("".join(lines))
    print(g(d, "status", "--short", "--branch").stdout)


if __name__ == "__main__":
    main()
