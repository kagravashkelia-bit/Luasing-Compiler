#!/usr/bin/env python3
"""Static checks for a published Luasing (lsgc) release asset.

Usage:
    python3 scripts/verify_asset.py <asset> <windows|linux> <x86_64|arm64>

Windows assets must be PE32+ images for the expected machine whose import
table names only Windows system DLLs: no VCRUNTIME140, no UCRT
(UCRTBase/api-ms-win-crt-*), no MSVC runtime, and nothing outside the
system allowlist below. The delay-import directory (data directory 13) is
parsed too and checked against the same allowlist: a DLL that is only
delay-loaded is still a runtime dependency. Linux assets must be static ELF64 executables
(ET_EXEC, or ET_DYN for a static-PIE image) for the expected machine: no
PT_INTERP and no DT_NEEDED entry, so the binary has no shared-library or
glibc dependency.

Exit status is 0 when every check passes and 1 with a message on stderr
otherwise. Standard library only: no third-party modules.
"""

import struct
import sys
from pathlib import Path

# DLLs a crt-static MSVC build of lsgc is allowed to import. Anything else
# (and in particular any CRT redistributable) fails the check.
ALLOWED_DLLS = {
    "kernel32.dll",
    "ntdll.dll",
    "bcryptprimitives.dll",
}
ALLOWED_DLL_PREFIXES = ("api-ms-win-core-",)
FORBIDDEN_HINTS = (
    "vcruntime",
    "ucrtbase",
    "api-ms-win-crt-",
    "msvcp",
    "msvcr",
    "concrt",
    "vccorlib",
)

PE_MACHINES = {"x86_64": 0x8664, "arm64": 0xAA64}
ELF_MACHINES = {"x86_64": 62, "arm64": 183}


def fail(message):
    print("verify_asset: " + message, file=sys.stderr)
    sys.exit(1)


def rva_to_offset(rva, sections):
    for vaddr, vsize, rawptr, rawsize in sections:
        span = max(vsize, rawsize)
        if vaddr <= rva < vaddr + span:
            off = rawptr + (rva - vaddr)
            if off < rawptr or off >= rawptr + rawsize:
                fail("RVA 0x%x maps outside its section's raw data" % rva)
            return off
    fail("RVA 0x%x is not inside any section" % rva)


def c_string(data, off):
    end = data.find(b"\0", off)
    if end < 0:
        fail("unterminated string at offset 0x%x" % off)
    return data[off:end].decode("ascii", "replace")


def check_pe(data, arch):
    if len(data) < 0x40 or data[:2] != b"MZ":
        fail("not a PE image (missing MZ header)")
    pe_off = struct.unpack_from("<I", data, 0x3C)[0]
    if data[pe_off : pe_off + 4] != b"PE\0\0":
        fail("not a PE image (missing PE signature)")
    coff = pe_off + 4
    machine, nsec = struct.unpack_from("<HH", data, coff)
    opt_size = struct.unpack_from("<H", data, coff + 16)[0]
    want = PE_MACHINES[arch]
    if machine != want:
        fail("PE machine 0x%x, expected 0x%x for %s" % (machine, want, arch))
    opt = coff + 20
    magic = struct.unpack_from("<H", data, opt)[0]
    if magic != 0x20B:
        fail("PE optional header magic 0x%x is not PE32+ (0x20b)" % magic)
    # Data directories start at optional header offset 112 for PE32+.
    dirs = opt + 112
    import_rva, import_size = struct.unpack_from("<II", data, dirs + 8)
    if import_rva == 0 or import_size == 0:
        fail("PE image has no import directory")
    # Data directory 13 is the delay-import descriptor table. A DLL named
    # there is loaded on first use, so it is a runtime dependency just like a
    # regular import and must pass the same allowlist.
    delay_rva, delay_size = struct.unpack_from("<II", data, dirs + 13 * 8)
    sec_off = opt + opt_size
    sections = []
    for i in range(nsec):
        base = sec_off + i * 40
        vsize, vaddr, rawsize, rawptr = struct.unpack_from("<IIII", data, base + 8)
        sections.append((vaddr, vsize, rawptr, rawsize))
    dlls = []
    desc = rva_to_offset(import_rva, sections)
    while True:
        fields = struct.unpack_from("<IIIII", data, desc)
        if not any(fields):
            break
        name_rva = fields[3]
        if name_rva:
            dlls.append(c_string(data, rva_to_offset(name_rva, sections)))
        desc += 20
    if not dlls:
        fail("PE import table is empty; cannot confirm the runtime dependencies")
    print("imports: " + ", ".join(dlls))
    check_dlls(dlls, "import")
    if delay_rva != 0 and delay_size != 0:
        delayed = []
        desc = rva_to_offset(delay_rva, sections)
        # IMAGE_DELAYLOAD_DESCRIPTOR is 32 bytes: attributes, DllNameRVA,
        # then six more RVAs/handles. The list ends at an all-zero entry.
        while True:
            fields = struct.unpack_from("<8I", data, desc)
            if not any(fields):
                break
            name_rva = fields[1]
            if name_rva:
                delayed.append(c_string(data, rva_to_offset(name_rva, sections)))
            desc += 32
        if delayed:
            print("delay-imports: " + ", ".join(delayed))
            check_dlls(delayed, "delay-import")
    if machine == 0x8664 and not any(d == "kernel32.dll" for d in (x.lower() for x in dlls)):
        fail("x86-64 PE image does not import KERNEL32.dll; unexpected import table")


def check_dlls(dlls, what):
    """Every DLL an image loads, normally or delayed, must be a Windows system
    DLL from the allowlist; any CRT redistributable is rejected."""
    for dll in dlls:
        low = dll.lower()
        for hint in FORBIDDEN_HINTS:
            if hint in low:
                fail("forbidden runtime %s: %s" % (what, dll))
        allowed = low in ALLOWED_DLLS or low.startswith(ALLOWED_DLL_PREFIXES)
        if not allowed:
            fail("%s outside the system allowlist: %s" % (what, dll))


def check_elf(data, arch):
    if len(data) < 64 or data[:4] != b"\x7fELF":
        fail("not an ELF image")
    if data[4] != 2 or data[5] != 1:
        fail("not a 64-bit little-endian ELF (class=%d data=%d)" % (data[4], data[5]))
    e_type, e_machine = struct.unpack_from("<HH", data, 16)
    want = ELF_MACHINES[arch]
    if e_machine != want:
        fail("ELF machine %d, expected %d for %s" % (e_machine, want, arch))
    # ET_EXEC (2) or ET_DYN (3, a static-PIE image): what makes the binary
    # static is the absence of PT_INTERP and PT_DYNAMIC below, not e_type.
    if e_type not in (2, 3):
        fail("ELF type %d is neither ET_EXEC nor ET_DYN" % e_type)
    phoff = struct.unpack_from("<Q", data, 32)[0]
    phentsize, phnum = struct.unpack_from("<HH", data, 54)
    if phoff == 0 or phnum == 0:
        fail("ELF image has no program headers")
    dynamic = None
    for i in range(phnum):
        base = phoff + i * phentsize
        if base + 56 > len(data):
            fail("ELF program header table is truncated")
        p_type, _flags, p_offset, _vaddr, _paddr, p_filesz = struct.unpack_from(
            "<IIQQQQ", data, base
        )
        if p_type == 3:
            fail("ELF image has PT_INTERP (needs a dynamic loader; not static)")
        if p_type == 2:
            dynamic = (p_offset, p_filesz)
    needed = []
    if dynamic is not None:
        # A static-PIE musl binary keeps a PT_DYNAMIC segment for its own
        # relocations but must not name any shared library (DT_NEEDED = 1).
        off, size = dynamic
        for pos in range(off, off + size - 15, 16):
            tag, value = struct.unpack_from("<qQ", data, pos)
            if tag == 0:
                break
            if tag == 1:
                needed.append(value)
        if needed:
            fail(
                "ELF image has %d DT_NEEDED entries (links shared libraries; not static)"
                % len(needed)
            )
    print(
        "ELF: %s, no PT_INTERP, no DT_NEEDED"
        % ("ET_EXEC" if e_type == 2 else "ET_DYN (static PIE)")
    )


def main(argv):
    if len(argv) != 4:
        print(__doc__.strip().splitlines()[0], file=sys.stderr)
        print("usage: verify_asset.py <asset> <windows|linux> <x86_64|arm64>", file=sys.stderr)
        return 2
    system, arch = argv[2], argv[3]
    if system not in ("windows", "linux") or arch not in ("x86_64", "arm64"):
        print("unknown system/arch: %s/%s" % (system, arch), file=sys.stderr)
        return 2
    path = Path(argv[1]).resolve()
    if not path.is_file():
        print("not a readable file: %s" % argv[1], file=sys.stderr)
        return 2
    with open(path, "rb") as handle:
        data = handle.read()
    if len(data) < 1024:
        fail("asset is too small to be a compiler binary (%d bytes)" % len(data))
    if system == "windows":
        check_pe(data, arch)
    else:
        check_elf(data, arch)
    print("verify_asset: OK %s %s (%d bytes)" % (system, arch, len(data)))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
