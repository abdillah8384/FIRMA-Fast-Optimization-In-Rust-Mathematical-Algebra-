"""Shared helpers of the MATPOWER exporters: the data blocks of a model, and the final layout.

The exporters write the model skeleton in the FIRMA 2 layout (still read by FIRMA) and then
`tidy()` re-prints each file with `firmac fmt -w`, which gives the current textbook layout
(`model ... sets / params / vars / minimize / subject to ... end`).
"""
import os
import re
import shutil
import subprocess

_HERE = os.path.dirname(os.path.abspath(__file__))


def find_firmac():
    """firmac from the repository build, the MPC package or the PATH (None if not found)."""
    for rel in ("../target/release/firmac.exe", "../target/release/firmac", "../bin/firmac.exe"):
        p = os.path.normpath(os.path.join(_HERE, rel))
        if os.path.exists(p):
            return p
    return shutil.which("firmac")


def tidy(path):
    """Re-prints a written .frm file in the current FIRMA layout; keeps it unchanged if firmac is missing."""
    exe = find_firmac()
    if exe:
        subprocess.run([exe, "fmt", "-w", path], capture_output=True)


def split_decls(decls):
    """Turns a declaration list into the `index` (sets) and `given` (params) blocks.

    Each entry is `set NAME = ...;`, `param NAME[D] = ...;`, `... from "file" column "c";`
    (optionally followed by `// comment`), a `// comment` line or a blank line. Comments and
    blank lines stay with the block of the declaration that follows them.
    """
    index, given, pending = [], [], []
    for item in decls:
        st = item.strip()
        note = ""
        m = re.search(r";(\s*//.*)$", st)
        if m:
            note, st = "   " + m.group(1).strip(), st[: m.start()] + ";"
        m = re.match(r'(set|param)\s+(.+?)\s+from\s+"([^"]+)"\s+column\s+"([^"]+)";$', st, re.S)
        if m:
            kind, text = m.group(1), f'{m.group(2)} = csv("{m.group(3)}", "{m.group(4)}")'
        elif st.startswith(("set ", "param ")):
            kind, text = st.split(" ", 1)
            head, _, value = text.rstrip(";").partition("=")
            head, value = head.strip(), value.strip()
            if "\n" in value:
                flat = " ".join(x.strip() for x in value.split("\n"))
                flat = flat.replace("[ ", "[").replace(" ]", "]").replace("{ ", "{").replace(" }", "}")
                if len(head) + len(flat) < 92:
                    value = flat
                else:
                    lines = [x.strip() for x in value.split("\n")]
                    value = lines[0] + "".join("\n            " + x for x in lines[1:-1]) + "\n        " + lines[-1]
            text = f"{head} = {value}"
        else:
            pending.append(st)
            continue
        block = index if kind == "set" else given
        block += ["        " + c if c else "" for c in pending]
        pending = []
        block.append("        " + text + note)
    for block in (index, given):
        while block and block[0] == "":
            block.pop(0)
    return "\n".join(index), "\n".join(given)
