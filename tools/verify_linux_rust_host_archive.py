import re
import struct
import subprocess
from pathlib import Path

MACHINES = {"x86_64-unknown-linux-gnu": 62, "aarch64-unknown-linux-gnu": 183}
MAX_ARCHIVE = 128 * 1024 * 1024
MAX_MEMBERS = 4096


def verify_elf(data, machine):
    if len(data) < 64 or data[:7] != b"\x7fELF\x02\x01\x01":
        raise ValueError("expected ELF64 little-endian object")
    kind, arch, version = struct.unpack_from("<HHI", data, 16)
    entry, phoff, shoff = struct.unpack_from("<QQQ", data, 24)
    ehsize, phentsize, phnum, shentsize, shnum, shstrndx = struct.unpack_from("<6H", data, 52)
    if (kind, arch, version) != (1, machine, 1):
        raise ValueError("wrong ELF type, machine or version")
    if (entry or phoff or phnum or ehsize != 64 or shentsize != 64 or not shnum
            or shstrndx >= shnum or shoff < 64 or shoff + 64 * shnum > len(data)):
        raise ValueError("invalid relocatable ELF tables")


def verify_members(names, read_member, target):
    machine = MACHINES[target]
    if not 1 <= len(names) <= MAX_MEMBERS or len(set(names)) != len(names):
        raise ValueError("invalid archive member count/duplicates")
    if "lib.rmeta" not in names:
        raise ValueError("missing Rust metadata")
    count = 0
    for name in names:
        if not re.fullmatch(r"[A-Za-z0-9_][A-Za-z0-9_.-]{0,255}", name):
            raise ValueError("invalid archive member name")
        if name.endswith(".o"):
            count += 1
        elif name not in {"lib.rmeta", "lib.rmeta-link"}:
            raise ValueError("unexpected archive member")
        verify_elf(read_member(name), machine)
    if count == 0:
        raise ValueError("no compiled object members")
    return {"elf_machine": machine, "elf_class": 64, "endianness": "little",
            "object_count": count, "archive_members": len(names)}


def verify_archive(path, target):
    path = Path(path).resolve(strict=True)
    if not path.is_file() or not 8 < path.stat().st_size <= MAX_ARCHIVE:
        raise ValueError("invalid archive size")
    with path.open("rb") as f:
        if f.read(8) != b"!<arch>\n":
            raise ValueError("expected ordinary, non-thin archive")
    names = subprocess.check_output(["ar", "t", str(path)], encoding="ascii", timeout=15).splitlines()
    return verify_members(names, lambda name: subprocess.check_output(["ar", "p", str(path), name], timeout=15), target)
