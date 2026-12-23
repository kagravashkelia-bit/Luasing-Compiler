#!/usr/bin/env python3
"""Self-test for scripts/verify_asset.py.

Builds tiny synthetic PE32+ images (no compiler needed) and checks that the
verifier accepts an image whose only dependency is KERNEL32.dll and rejects a
DLL that is outside the system allowlist whether it is named in the regular
import table or only in the delay-import directory (data directory 13).

Usage: python3 scripts/test_verify_asset.py
Exit status 0 when every case behaves as expected, 1 otherwise.
Standard library only.
"""

import os
import struct
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
VERIFY = os.path.join(HERE, "verify_asset.py")

SECTION_RVA = 0x1000
SECTION_RAW = 0x200
SECTION_SIZE = 0x200


def build_pe(imports=("KERNEL32.dll",), delay=()):
    """A minimal PE32+ x86-64 image with an import table and, when `delay`
    is non-empty, a delay-import descriptor table."""
    sec = bytearray(SECTION_SIZE)
    pos = 0
    # Import descriptors: one per DLL, then the all-zero terminator.
    import_desc_off = pos
    pos += 20 * (len(imports) + 1)
    names_off = pos
    name_rvas = []
    for dll in imports:
        name_rvas.append(SECTION_RVA + pos)
        raw = dll.encode("ascii") + b"\0"
        sec[pos : pos + len(raw)] = raw
        pos += len(raw)
    for i, name_rva in enumerate(name_rvas):
        struct.pack_into(
            "<IIIII", sec, import_desc_off + i * 20, 0, 0, 0, name_rva, 0
        )
    delay_desc_off = None
    if delay:
        pos = (pos + 7) & ~7
        delay_desc_off = pos
        pos += 32 * (len(delay) + 1)
        for i, dll in enumerate(delay):
            name_rva = SECTION_RVA + pos
            raw = dll.encode("ascii") + b"\0"
            sec[pos : pos + len(raw)] = raw
            pos += len(raw)
            # Attributes = 1 (RVA-based), DllNameRVA, then six zero fields.
            struct.pack_into(
                "<8I", sec, delay_desc_off + i * 32, 1, name_rva, 0, 0, 0, 0, 0, 0
            )
    opt_size = 240
    pe_off = 0x40
    opt = pe_off + 24
    sec_off = opt + opt_size
    total = SECTION_RAW + SECTION_SIZE
    data = bytearray(total)
    data[0:2] = b"MZ"
    struct.pack_into("<I", data, 0x3C, pe_off)
    data[pe_off : pe_off + 4] = b"PE\0\0"
    struct.pack_into("<HHIIIHH", data, pe_off + 4, 0x8664, 1, 0, 0, 0, opt_size, 0x0022)
    struct.pack_into("<H", data, opt, 0x20B)
    dirs = opt + 112
    struct.pack_into(
        "<II", data, dirs + 8, SECTION_RVA + import_desc_off, 20 * (len(imports) + 1)
    )
    if delay_desc_off is not None:
        struct.pack_into(
            "<II", data, dirs + 13 * 8, SECTION_RVA + delay_desc_off, 32 * (len(delay) + 1)
        )
    struct.pack_into(
        "<8sIIIIIIHHI",
        data,
        sec_off,
        b".rdata\0\0",
        SECTION_SIZE,
        SECTION_RVA,
        SECTION_SIZE,
        SECTION_RAW,
        0,
        0,
        0,
        0,
        0,
    )
    data[SECTION_RAW : SECTION_RAW + SECTION_SIZE] = sec
    return bytes(data)


def run_verify(path):
    proc = subprocess.run(
        [sys.executable, VERIFY, path, "windows", "x86_64"],
        capture_output=True,
        text=True,
    )
    return proc.returncode, proc.stdout + proc.stderr


def main():
    cases = [
        ("kernel32 import only", dict(imports=("KERNEL32.dll",)), 0, ""),
        (
            "delay-import of a system DLL",
            dict(imports=("KERNEL32.dll",), delay=("ntdll.dll",)),
            0,
            "",
        ),
        (
            "delay-import of VCRUNTIME140",
            dict(imports=("KERNEL32.dll",), delay=("VCRUNTIME140.dll",)),
            1,
            "forbidden runtime delay-import: VCRUNTIME140.dll",
        ),
        (
            "delay-import of ucrtbase",
            dict(imports=("KERNEL32.dll",), delay=("ucrtbase.dll",)),
            1,
            "forbidden runtime delay-import: ucrtbase.dll",
        ),
        (
            "delay-import outside the allowlist",
            dict(imports=("KERNEL32.dll",), delay=("evil.dll",)),
            1,
            "delay-import outside the system allowlist: evil.dll",
        ),
        (
            "regular import outside the allowlist",
            dict(imports=("KERNEL32.dll", "evil.dll")),
            1,
            "import outside the system allowlist: evil.dll",
        ),
    ]
    failures = 0
    with tempfile.TemporaryDirectory() as tmp:
        for i, (label, kwargs, want_code, want_text) in enumerate(cases):
            path = os.path.join(tmp, "case%d.exe" % i)
            with open(path, "wb") as handle:
                handle.write(build_pe(**kwargs))
            code, text = run_verify(path)
            ok = code == want_code and want_text in text
            print("%s %s (exit %d)" % ("OK  " if ok else "FAIL", label, code))
            if not ok:
                failures += 1
                print("     want exit %d and %r, got: %s" % (want_code, want_text, text.strip()))
    if failures:
        print("verify_asset self-test: %d failure(s)" % failures)
        return 1
    print("verify_asset self-test: OK (%d cases)" % len(cases))
    return 0


if __name__ == "__main__":
    sys.exit(main())
