#!/usr/bin/env python3
"""Offline structural verification of a review-only ZIP, never installability or origin authentication."""
import argparse
import hashlib
import json
import re
import stat
import struct
import zipfile
import zlib
from dataclasses import dataclass

MODULE_ID = "lxseek-rust"
ABI = "arm64-v8a"
API = 21
MODES = {"module.prop": "0644", "manifest.json": "0644", "LICENSE": "0644", "NOTICE": "0644", "bin/meow": "0755"}
LIMITS = {"module.prop": 4096, "manifest.json": 16384, "LICENSE": 262144, "NOTICE": 262144, "bin/meow": 96 << 20}
MAX_ARCHIVE = 100 << 20
LIBS = {b"libc.so", b"libdl.so", b"libm.so", b"liblog.so", b"libandroid.so", b"libz.so"}

class Invalid(ValueError):
    pass

def check(ok, code):
    if not ok:
        raise Invalid(code)

@dataclass(frozen=True)
class Expected:
    version_name: str
    version_code: int
    source_commit: str
    core_commit: str

def integer(x, low, high):
    return type(x) is int and low <= x <= high

def hexid(x, length):
    return isinstance(x, str) and re.fullmatch(f"[0-9a-f]{{{length}}}", x) is not None and any(c != "0" for c in x)

def version(x):
    return isinstance(x, str) and re.fullmatch(r"(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})", x) is not None

def expected_valid(e):
    check(version(e.version_name) and integer(e.version_code, 1, 2147483647) and hexid(e.source_commit, 40) and hexid(e.core_commit, 40), "expected_identity")

def no_dups(pairs):
    result = {}
    for key, val in pairs:
        check(key not in result, "duplicate_json_key")
        result[key] = val
    return result

def bad_constant(_):
    raise Invalid("json_constant")

def manifest(data, e):
    try:
        m = json.loads(data.decode("utf-8", "strict"), object_pairs_hook=no_dups, parse_constant=bad_constant)
    except (UnicodeError, json.JSONDecodeError, RecursionError):
        raise Invalid("manifest_json") from None
    keys = {"schemaVersion", "moduleId", "versionName", "versionCode", "engine", "abi", "sourceCommit", "coreCommit", "minAndroidApi", "files"}
    check(isinstance(m, dict) and set(m) == keys, "manifest_schema")
    check(integer(m["schemaVersion"], 1, 1) and m["moduleId"] == MODULE_ID and m["engine"] == "rust" and m["abi"] == ABI and integer(m["minAndroidApi"], API, API), "manifest_platform")
    check(version(m["versionName"]) and m["versionName"] == e.version_name and integer(m["versionCode"], 1, 2147483647) and m["versionCode"] == e.version_code and m["sourceCommit"] == e.source_commit and m["coreCommit"] == e.core_commit, "manifest_identity")
    files = m["files"]
    check(isinstance(files, list) and len(files) == len(MODES)-1, "manifest_inventory")
    out = {}
    for row in files:
        check(isinstance(row, dict) and set(row) == {"path", "sha256", "size", "mode"}, "manifest_entry")
        path = row["path"]
        check(isinstance(path, str) and path in MODES and path != "manifest.json" and path not in out, "manifest_path")
        check(isinstance(row["sha256"], str) and re.fullmatch(r"[0-9a-f]{64}", row["sha256"]) is not None and integer(row["size"], 1, LIMITS[path]) and row["mode"] == MODES[path], "manifest_entry")
        out[path] = row
    check(set(out) == set(MODES)-{"manifest.json"}, "manifest_inventory")
    return out

def prop(data, e):
    try:
        s = data.decode("utf-8", "strict")
    except UnicodeError:
        raise Invalid("module_prop") from None
    out = {}
    for line in s.split("\n"):
        if line == "":
            continue
        key, sep, val = line.partition("=")
        check(sep and re.fullmatch(r"[A-Za-z][A-Za-z0-9]*", key) and key not in out and val and val == val.strip() and all(ord(c) >= 32 and not 0x7f <= ord(c) <= 0x9f for c in val), "module_prop")
        out[key] = val
    check(set(out) == {"id", "name", "version", "versionCode", "author", "description"}, "module_prop_schema")
    check(out["id"] == MODULE_ID and out["version"] == e.version_name and out["versionCode"] == str(e.version_code), "module_prop_identity")

def read_exact(fp, n):
    b = fp.read(n)
    check(len(b) == n, "truncated_zip")
    return b

def local_inventory(fp, z, cd_off):
    infos = z.infolist()
    check(len(infos) == len(MODES) and not z.comment, "zip_inventory")
    by_name = {}
    for info in infos:
        name = info.filename
        check(info.orig_filename == name and name in MODES and name not in by_name, "zip_path")
        mode = info.external_attr >> 16
        check(info.create_system == 3 and stat.S_IFMT(mode) == stat.S_IFREG and stat.S_IMODE(mode) == int(MODES[name], 8) and not info.is_dir() and not info.external_attr & 0x10, "zip_mode")
        check(not info.extra and not info.comment and info.compress_type in (zipfile.ZIP_STORED, zipfile.ZIP_DEFLATED), "zip_metadata")
        allowed_flags = 0x800 | (6 if info.compress_type == zipfile.ZIP_DEFLATED else 0)
        check(info.flag_bits & ~allowed_flags == 0, "zip_flags")
        check(integer(info.file_size, 1, LIMITS[name]) and integer(info.compress_size, 1, MAX_ARCHIVE), "zip_size")
        by_name[name] = info
    check(set(by_name) == set(MODES), "zip_inventory")
    offsets = {}
    cursor = 0
    for info in sorted(infos, key=lambda i: i.header_offset):
        check(info.header_offset == cursor, "zip_layout")
        fp.seek(cursor)
        sig, _ver, flags, method, _tm, _dt, crc, packed, size, nlen, xlen = struct.unpack("<4s5H3I2H", read_exact(fp, 30))
        encoded = info.filename.encode("ascii")
        check(sig == b"PK\x03\x04" and flags == info.flag_bits and method == info.compress_type and crc == info.CRC and packed == info.compress_size and size == info.file_size and nlen == len(encoded) and xlen == 0, "zip_local_header")
        check(read_exact(fp, nlen) == encoded, "zip_local_name")
        start = fp.tell()
        cursor = start + packed
        check(cursor <= cd_off, "zip_overlap")
        offsets[info.filename] = start
    check(cursor == cd_off, "zip_layout")
    return by_name, offsets

def member(fp, info, start):
    """Bounded decompression; exact complete stream and CRC are required."""
    fp.seek(start)
    remaining = info.compress_size
    out = bytearray()
    decoder = zlib.decompressobj(-15) if info.compress_type == zipfile.ZIP_DEFLATED else None
    while remaining:
        n = min(65536, remaining)
        chunk = read_exact(fp, n)
        remaining -= n
        try:
            data = decoder.decompress(chunk, info.file_size - len(out) + 1) if decoder else chunk
        except zlib.error:
            raise Invalid("zip_deflate") from None
        out.extend(data)
        check(len(out) <= info.file_size, "zip_inflated_size")
        if decoder:
            check(not decoder.unconsumed_tail and not decoder.unused_data and (not decoder.eof or remaining == 0), "zip_deflate")
    check(not decoder or decoder.eof, "zip_deflate")
    check(len(out) == info.file_size and (zlib.crc32(out) & 0xffffffff) == info.CRC, "zip_crc_or_size")
    return out

def elf(data, *, expected_api=API):
    check(type(expected_api) is int and expected_api in (API, 24), "elf_expected_api")
    check(len(data) >= 64, "elf_header")
    ident, typ, machine, ver, entry, phoff, _shoff, _flags, ehsize, phsize, phnum, *_ = struct.unpack_from("<16sHHIQQQIHHHHHH", data)
    check(ident[:7] == b"\x7fELF\x02\x01\x01" and ident[7] in (0, 3) and typ == 3 and machine == 183 and ver == 1 and ehsize == 64 and phsize == 56 and 1 <= phnum <= 128 and entry > 0 and phoff >= 64 and phoff + 56 * phnum <= len(data), "elf_header")
    segments = []
    for i in range(phnum):
        kind, flags, off, addr, _pa, filesz, memsz, align = struct.unpack_from("<IIQQQQQQ", data, phoff+56*i)
        check(off <= len(data) and filesz <= len(data)-off and addr+memsz <= (1<<64), "elf_segment")
        segments.append((kind, flags, off, addr, filesz, memsz, align))
    loads = [p for p in segments if p[0] == 1]
    check(bool(loads), "elf_load")
    for _, flags, off, addr, filesz, memsz, align in loads:
        check(filesz <= memsz and align >= 16384 and align & (align-1) == 0 and (addr-off) % align == 0 and flags & 3 != 3, "elf_load")
    check(any(p[1] & 1 and p[3] <= entry < p[3]+p[4] for p in loads), "elf_entry")
    interp = [p for p in segments if p[0] == 3]
    check(len(interp) == 1 and data[interp[0][2]:interp[0][2]+interp[0][4]] == b"/system/bin/linker64\x00", "elf_interp")
    stacks = [p for p in segments if p[0] == 0x6474e551]
    check(len(stacks) == 1 and not stacks[0][1] & 1, "elf_stack")
    versions = []
    for _, _, off, _, size, _, _ in (p for p in segments if p[0] == 4):
        end = off+size
        while off < end:
            check(end-off >= 12, "elf_note")
            ns, ds, nt = struct.unpack_from("<III", data, off)
            off += 12
            name_end = off+ns
            desc = off+((ns+3)&~3)
            desc_end = desc+ds
            nxt = desc+((ds+3)&~3)
            check(nxt <= end, "elf_note")
            if nt == 1 and data[off:name_end] == b"Android\x00":
                check(ds >= 4, "elf_android_note")
                versions.append(struct.unpack_from("<I", data, desc)[0])
            off = nxt
    check(versions == [expected_api], "elf_android_api")
    dyn = [p for p in segments if p[0] == 2]
    check(len(dyn) == 1 and 16 <= dyn[0][4] <= 65536 and dyn[0][4] % 16 == 0, "elf_dynamic")
    _, _, off, addr, size, _, _ = dyn[0]
    def map_virtual(addr, count):
        matches = [p[2]+addr-p[3] for p in loads if p[3] <= addr and addr+count <= p[3]+p[4]]
        check(len(matches) == 1, "elf_virtual")
        return matches[0]
    check(map_virtual(addr, size) == off, "elf_dynamic")
    values, needed = {}, []
    terminated = False
    for pos in range(off, off+size, 16):
        tag, val = struct.unpack_from("<qQ", data, pos)
        if tag == 0:
            check(val == 0, "elf_dynamic")
            terminated = True
            break
        check(tag not in (15, 22, 29), "elf_dynamic_path_or_textrel")
        if tag == 1:
            needed.append(val)
        elif tag in (5, 10, 30, 0x6ffffffb):
            check(tag not in values, "elf_dynamic")
            values[tag] = val
    check(terminated and values.get(0x6ffffffb, 0) & 0x08000000 and not values.get(30, 0) & 4, "elf_pie")
    check(5 in values and 10 in values and 0 < values[10] <= (16 << 20) and 0 < len(needed) <= len(LIBS), "elf_dependencies")
    st = map_virtual(values[5], values[10])
    end = st+values[10]
    names = []
    for idx in needed:
        check(idx < values[10], "elf_dependency")
        stop = data.find(b"\x00", st+idx, min(end, st+idx+128))
        check(stop >= 0, "elf_dependency")
        name = bytes(data[st+idx:stop])
        check(name in LIBS and name not in names, "elf_dependency")
        names.append(name)
    check(b"libc.so" in names, "elf_dependency")
    return sorted(name.decode("ascii") for name in names)

def verify(fp, e):
    """Validate seekable review-only archive without extracting or executing anything."""
    expected_valid(e)
    fp.seek(0, 2)
    length = fp.tell()
    check(22 <= length <= MAX_ARCHIVE, "archive_size")
    fp.seek(length-22)
    sig, disk, cdisk, count, total, cd_size, cd_off, comment = struct.unpack("<4s4H2IH", read_exact(fp, 22))
    check(sig == b"PK\x05\x06" and disk == cdisk == comment == 0 and count == total == len(MODES) and 0 < cd_size <= 4096 and cd_off+cd_size == length-22, "zip_eocd")
    check(cd_size == sum(46+len(name) for name in MODES), "zip_central_size")
    fp.seek(0)
    try:
        with zipfile.ZipFile(fp, "r") as z:
            infos, offsets = local_inventory(fp, z, cd_off)
    except (zipfile.BadZipFile, NotImplementedError, UnicodeError, struct.error):
        raise Invalid("zip_invalid") from None
    recs = manifest(member(fp, infos["manifest.json"], offsets["manifest.json"]), e)
    for name, rec in recs.items():
        info = infos[name]
        check(rec["size"] == info.file_size, "manifest_file_size")
        data = member(fp, info, offsets[name])
        check(hashlib.sha256(data).hexdigest() == rec["sha256"], "manifest_hash")
        if name == "module.prop":
            prop(data, e)
        elif name == "bin/meow":
            elf(data)
        elif name in ("LICENSE", "NOTICE"):
            try:
                check(bool(data.decode("utf-8", "strict").strip()), "license_empty")
            except UnicodeError:
                raise Invalid("license_invalid") from None
    return True

def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("zip")
    p.add_argument("--version-name", required=True)
    p.add_argument("--version-code", required=True, type=int)
    p.add_argument("--source-commit", required=True)
    p.add_argument("--core-commit", required=True)
    a = p.parse_args()
    try:
        with open(a.zip, "rb") as fp:
            verify(fp, Expected(a.version_name, a.version_code, a.source_commit, a.core_commit))
    except Invalid as err:
        print(f"REJECTED: {err}")
        return 1
    except (OSError, ValueError, struct.error, OverflowError, UnicodeError):
        print("REJECTED: invalid_archive")
        return 1
    print("PASS: review-only structure and internal digests; not installable, not authenticated, not device verified")
    return 0

if __name__ == "__main__":
    raise SystemExit(main())
