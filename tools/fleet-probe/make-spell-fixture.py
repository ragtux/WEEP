#!/usr/bin/env python3
"""The spell scene's fixture: make-fixture.py's workspace plus three files with deliberate typos.

    make-spell-fixture.py <dir>

    notes.txt      plain text (replaces the fixture's untracked notes.txt)
    typos.md       a heading and a paragraph
    src/typos.rs   a comment, a camelCase identifier and a string literal

Standard library only; needs what make-fixture.py needs.
"""
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))

FILES = {
    "notes.txt": "Teh quick brown fox jumpd over the lazzy dog. Recieve the pacakge tomorow.\n",
    "typos.md": "# Speling notes\n\nThis paragrah has a few typoes in it, and some more wrods to chekc.\n",
    "src/typos.rs": (
        "// Thsi functoin retuns the vaule\n"
        "fn greet() -> &'static str {\n"
        "    let recievedCount = 1;\n"
        "    let _ = recievedCount;\n"
        "    \"Helo wrold\"\n"
        "}\n"
    ),
}


def main(argv):
    if len(argv) != 1:
        print(__doc__)
        return 2
    root = argv[0]
    subprocess.run([sys.executable, os.path.join(HERE, "make-fixture.py"), root], check=True,
                   stdout=subprocess.DEVNULL)
    for rel, text in FILES.items():
        with open(os.path.join(root, rel), "w", newline="\n") as fh:
            fh.write(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
