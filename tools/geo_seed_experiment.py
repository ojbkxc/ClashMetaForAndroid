"""Offline verifier for *experimental* APK Geo seed alternatives. Not a runtime receipt."""
import ctypes
import ctypes.util
import hashlib
import json
import re
from zipfile import ZIP_STORED

RAW = ("country.mmdb", "geosite.dat")
PREFIX = "assets/geo-seed-experiment/"
MANIFEST = PREFIX + "manifest.json"
LIMIT = 32 << 20
EXPECTED = {MANIFEST, *(PREFIX + n + ".zst" for n in RAW)}
RAW_PATHS = {"assets/" + n for n in RAW}


def need(ok, message):
    if not ok:
        raise ValueError(message)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def exact_object(pairs):
    result = {}
    for k, v in pairs:
        need(k not in result, "duplicate JSON member")
        result[k] = v
    return result


def bounded_single_zstd(encoded, expected_size):
    """Use independent host libzstd, strict one-frame compressed size and fixed output buffer."""
    need(type(expected_size) is int and 0 < expected_size <= LIMIT and 0 < len(encoded) <= LIMIT,
         "Geo zstd size exceeds bound")
    need(encoded.startswith(b"\x28\xb5\x2f\xfd"), "Geo payload is not a normal zstd frame")
    need(len(encoded) >= 5 and encoded[4] & 4, "missing zstd frame checksum")
    name = ctypes.util.find_library("zstd")
    need(name, "host libzstd unavailable")
    lib = ctypes.CDLL(name)
    pointer, size = ctypes.c_void_p, ctypes.c_size_t
    for symbol, args, result in (
        ("ZSTD_getFrameContentSize", [pointer, size], ctypes.c_ulonglong),
        ("ZSTD_findFrameCompressedSize", [pointer, size], size),
        ("ZSTD_getDictID_fromFrame", [pointer, size], ctypes.c_uint),
        ("ZSTD_isError", [size], ctypes.c_uint),
        ("ZSTD_decompress", [pointer, size, pointer, size], size),
    ):
        fn = getattr(lib, symbol)
        fn.argtypes, fn.restype = args, result
    src = ctypes.create_string_buffer(encoded)
    need(lib.ZSTD_getFrameContentSize(src, len(encoded)) == expected_size,
         "Geo frame content size absent or does not match")
    frame = lib.ZSTD_findFrameCompressedSize(src, len(encoded))
    need(not lib.ZSTD_isError(frame) and frame == len(encoded),
         "Geo zstd trailing/multiple/truncated frame")
    need(lib.ZSTD_getDictID_fromFrame(src, len(encoded)) == 0, "Geo zstd unexpected dictionary")
    dst = ctypes.create_string_buffer(expected_size)
    result = lib.ZSTD_decompress(dst, expected_size, src, len(encoded))
    need(not lib.ZSTD_isError(result) and result == expected_size, "Geo zstd decode length/error")
    return dst.raw


def receipt(raw, encoded=None):
    result = {"raw_bytes": len(raw), "raw_sha256": sha(raw)}
    if encoded is not None:
        result.update(encoded_bytes=len(encoded), encoded_sha256=sha(encoded))
    return result


def verify_geo(z, *, compressed=False):
    names = z.namelist()
    need(len(names) == len(set(names)), "duplicate ZIP paths")
    exp_names = {n for n in names if n.startswith(PREFIX)}
    raw_names = {n for n in names if n in RAW_PATHS}
    if not compressed:
        need(not exp_names and raw_names == RAW_PATHS, "missing raw Geo or unexpected experimental members")
        out = {}
        for n in RAW:
            info = z.getinfo("assets/" + n)
            need(0 < info.file_size <= LIMIT, "raw Geo size exceeds bound")
            out[n] = receipt(z.read(info))
        return out

    need(not raw_names and exp_names == EXPECTED, "compressed Geo inventory mismatch (raw duplicate or missing/extra member)")
    manifest_info = z.getinfo(MANIFEST)
    need(0 < manifest_info.file_size <= 4096, "Geo manifest size exceeds bound")
    manifest_bytes = z.read(manifest_info)
    manifest = json.loads(manifest_bytes.decode("utf-8"), object_pairs_hook=exact_object)
    need(type(manifest) is dict and set(manifest) == {"schema_version", "codec", "files"}
         and type(manifest["schema_version"]) is int and manifest["schema_version"] == 1
         and manifest["codec"] == "zstd" and type(manifest["files"]) is dict
         and set(manifest["files"]) == set(RAW), "invalid Geo manifest schema")
    canonical = json.dumps(manifest, sort_keys=True, separators=(",",":"), ensure_ascii=False).encode("utf-8")
    need(manifest_bytes in (canonical, canonical+b"\n"), "Geo manifest is not canonical")
    for n in RAW:
        row = manifest["files"][n]
        need(type(row) is dict and set(row) == {"raw_bytes", "raw_sha256", "encoded_bytes", "encoded_sha256"}
             and all(type(row[k]) is int and 0 < row[k] <= LIMIT for k in ("raw_bytes", "encoded_bytes"))
             and all(type(row[k]) is str and re.fullmatch("[0-9a-f]{64}", row[k]) for k in ("raw_sha256", "encoded_sha256")),
             "invalid Geo receipt row")
        entry = z.getinfo(PREFIX + n + ".zst")
        need(entry.compress_type == ZIP_STORED and entry.file_size == entry.compress_size == row["encoded_bytes"],
             "encoded Geo entry must be STORED with exact size")
        encoded = z.read(entry)
        need(sha(encoded) == row["encoded_sha256"], "encoded Geo SHA mismatch")
        raw = bounded_single_zstd(encoded, row["raw_bytes"])
        need(receipt(raw, encoded) == row, "decoded Geo receipt mismatch")
    return manifest["files"]


def compare_geo(baseline, candidate):
    before, after = verify_geo(baseline), verify_geo(candidate, compressed=True)
    for n in RAW:
        need(all(after[n][k] == v for k, v in before[n].items()), "raw Geo contents differ from baseline")
    def non_geo(z):
        return {i.filename: (i.file_size, i.compress_size, i.compress_type,
                             sha(z.read(i))) for i in z.infolist()
                if not i.is_dir() and i.filename not in RAW_PATHS and not i.filename.startswith(PREFIX)}
    need(non_geo(baseline) == non_geo(candidate), "non-Geo APK members differ")
    return {"baseline_geo_compressed_bytes": sum(baseline.getinfo(n).compress_size for n in RAW_PATHS),
            "candidate_geo_compressed_bytes": sum(candidate.getinfo(n).compress_size for n in EXPECTED),
            "files": after}
