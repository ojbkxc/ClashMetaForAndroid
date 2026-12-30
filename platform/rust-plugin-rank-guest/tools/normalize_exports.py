#!/usr/bin/env python3
"""Narrow build-time export normalization for this exact optional Rust guest.

Not a WebAssembly validator or admission authority. Only removes Rust/LLD's
two known auxiliary global exports, never rewrites executable code or data.
The actual pinned Wasmi + signed isolated-worker tests must validate output.
"""
import argparse
import hashlib
from pathlib import Path

MAGIC = b"\0asm\x01\0\0\0"
MAX_BYTES = 2 * 1024 * 1024
REQUIRED = {b"memory": 2, b"lxseek_transform": 0}
AUX = {b"__data_end", b"__heap_base"}


class Reject(ValueError):
    pass


def leb(data, pos):
    value = 0
    for shift in range(0, 35, 7):
        if pos >= len(data):
            raise Reject("truncated u32")
        b = data[pos]
        pos += 1
        if shift == 28 and b & 0xf0:
            raise Reject("u32 overflow")
        value |= (b & 127) << shift
        if not b & 128:
            return value, pos
    raise Reject("u32 overflow")


def enc(value):
    if not 0 <= value <= 0xffffffff:
        raise Reject("u32 overflow")
    out = bytearray()
    while value >= 128:
        out.append((value & 127) | 128)
        value >>= 7
    out.append(value)
    return bytes(out)


def section(kind, body):
    return bytes([kind]) + enc(len(body)) + body


def exports(body):
    count, pos = leb(body, 0)
    if not 2 <= count <= 4:
        raise Reject("unexpected export count")
    seen = {}
    kept = []
    for _ in range(count):
        start = pos
        size, pos = leb(body, pos)
        end = pos + size
        if not 1 <= size <= 64 or end >= len(body):
            raise Reject("bad export name")
        name = body[pos:end]
        kind = body[end]
        index, pos = leb(body, end + 1)
        if name in seen:
            raise Reject("duplicate export")
        seen[name] = kind
        if name in REQUIRED and REQUIRED[name] == kind:
            if name == b"memory" and index != 0:
                raise Reject("unexpected memory index")
            kept.append(body[start:pos])
        elif name in AUX and kind == 3:
            pass
        else:
            raise Reject("unexpected export")
    if pos != len(body) or not REQUIRED.keys() <= seen.keys() or len(kept) != 2:
        raise Reject("incomplete exports")
    # If compiler already emits exactly the desired ABI, preserve bytes.
    return body if count == 2 else enc(2) + b"".join(kept)


def normalize(data):
    if not len(MAGIC) < len(data) <= MAX_BYTES or not data.startswith(MAGIC):
        raise Reject("invalid core wasm header/size")
    result = bytearray(MAGIC)
    seen = set()
    pos = len(MAGIC)
    while pos < len(data):
        start = pos
        kind = data[pos]
        size, pos = leb(data, pos + 1)
        end = pos + size
        if end > len(data):
            raise Reject("truncated section")
        body = data[pos:end]
        if kind:
            if kind in seen or kind > 12 or kind == 8:
                raise Reject("duplicate/unsupported/start section")
            seen.add(kind)
        if kind == 2:
            count, offset = leb(body, 0)
            if count or offset != len(body):
                raise Reject("imports forbidden")
        if kind == 5:
            count, offset = leb(body, 0)
            flags, offset = leb(body, offset)
            minimum, offset = leb(body, offset)
            maximum, offset = leb(body, offset)
            if (count, flags, minimum, maximum, offset) != (1, 1, 2, 8, len(body)):
                raise Reject("unexpected memory; require one unshared wasm32 2..8 pages")
        if kind == 7:
            changed = exports(body)
            result.extend(section(kind, changed) if changed != body else data[start:end])
        else:
            result.extend(data[start:end])
        pos = end
    if not {1, 3, 5, 7, 10} <= seen:
        raise Reject("missing core sections")
    return bytes(result)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("input", type=Path)
    parser.add_argument("output", type=Path)
    args = parser.parse_args()
    with args.input.open("rb") as f:
        data = f.read(MAX_BYTES + 1)
    result = normalize(data)
    if normalize(result) != result:
        raise Reject("non-idempotent normalization")
    # Never overwrite the compiler file or another artifact.
    with args.output.open("xb") as f:
        f.write(result)
    print(f"compiler_bytes={len(data)} compiler_sha256={hashlib.sha256(data).hexdigest()}")
    print(f"candidate_bytes={len(result)} candidate_sha256={hashlib.sha256(result).hexdigest()}")
    print("build-only candidate; actual pinned Wasmi/signed-worker verification required")


if __name__ == "__main__":
    main()
