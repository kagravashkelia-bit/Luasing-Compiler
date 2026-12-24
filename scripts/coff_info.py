#!/usr/bin/env python3
"""Print the structure of a COFF object file as key=value lines.

Used by the Windows suite to inspect `lsgc --emit-object` COFF output
without depending on dumpbin: machine, section list, relocation count and
the external / static / undefined symbol names.
"""
import struct
import sys
from pathlib import Path


def main():
    if len(sys.argv) != 2:
        print("usage: coff_info.py <file.obj>", file=sys.stderr)
        return 2
    path = Path(sys.argv[1]).resolve()
    if not path.is_file():
        print("error=not a file", file=sys.stderr)
        return 1
    with open(path, "rb") as handle:
        data = handle.read()
    if len(data) < 20:
        print("error=file too short")
        return 1
    machine, nsec, _ts, symptr, nsym, _opt, _chars = struct.unpack_from("<HHIIIHH", data, 0)
    sections = []
    relocs = 0
    for i in range(nsec):
        off = 20 + i * 40
        name = data[off:off + 8].split(b"\0", 1)[0].decode("ascii", "replace")
        nrel = struct.unpack_from("<H", data, off + 32)[0]
        sections.append(name)
        relocs += nrel
    strings = b""
    if symptr and nsym:
        stroff = symptr + nsym * 18
        if stroff + 4 <= len(data):
            strlen = struct.unpack_from("<I", data, stroff)[0]
            strings = data[stroff:stroff + strlen]
    externals, statics, undefined = [], [], []
    i = 0
    while i < nsym and symptr:
        off = symptr + i * 18
        raw = data[off:off + 8]
        value, sec, _ty, cls, naux = struct.unpack_from("<IhHBB", data, off + 8)
        if raw[:4] == b"\0\0\0\0":
            soff = struct.unpack_from("<I", raw, 4)[0]
            name = strings[soff:].split(b"\0", 1)[0].decode("ascii", "replace")
        else:
            name = raw.split(b"\0", 1)[0].decode("ascii", "replace")
        if cls == 2 and sec > 0:
            externals.append(name)
        elif cls == 2 and sec == 0:
            undefined.append(name)
        elif cls == 3 and sec > 0 and not name.startswith("."):
            statics.append(name)
        i += 1 + naux
    print("machine=%04x" % machine)
    print("sections=" + ",".join(sections))
    print("relocs=%d" % relocs)
    print("externals=" + ",".join(externals))
    print("statics=" + ",".join(statics))
    print("undefined=" + ",".join(undefined))
    return 0


if __name__ == "__main__":
    sys.exit(main())
