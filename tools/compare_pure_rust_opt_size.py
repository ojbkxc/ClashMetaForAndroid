#!/usr/bin/env python3
"""Measure two same-source unsigned pure Rust APKs; this is not release parity."""
import argparse
from contextlib import redirect_stdout
import hashlib
import importlib.util
import json
from pathlib import Path
import subprocess
import struct
import sys
from zipfile import BadZipFile, ZipFile

from build_meow_ffi import check_elf, release_profile_overrides
from geo_seed_experiment import need, verify_geo
from prepare_geo_seed_experiment import SOURCE_FILES

ROOT = Path(__file__).resolve().parents[1]
LIB = "lib/arm64-v8a/libmeow_android_ffi.so"
COMPARISONS = {
    "thin-vs-s": ("thin-lto-strip", "thin-lto-strip-s"),
    "s-vs-z": ("thin-lto-strip-s", "thin-lto-strip-z"),
}
PROFILES = ("thin-lto-strip", "thin-lto-strip-s", "thin-lto-strip-z")
MAX_MEMBER = 128 << 20
MAX_TOTAL = 256 << 20
SPEC = importlib.util.spec_from_file_location("pure_gate_size", ROOT / ".github/scripts/verify-pure-rust-apk.py")
GATE = importlib.util.module_from_spec(SPEC)
sys.modules[SPEC.name] = GATE
SPEC.loader.exec_module(GATE)


def digest_file(path):
    path = Path(path)
    value = hashlib.sha256()
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1 << 20), b""):
            value.update(block)
    return {"bytes": path.stat().st_size, "sha256": value.hexdigest()}


def compressed_sha(z, entry):
    # Hash the actual compressed payload as well as decoded bytes. Offsets
    # and local extra-field alignment may move when Meow's size changes.
    stream = z.fp
    need(stream is not None and 0 <= entry.header_offset < z.start_dir, "invalid local header")
    stream.seek(entry.header_offset)
    header = stream.read(30)
    need(len(header) == 30 and header[:4] == b"PK\x03\x04", "invalid local header")
    name_len, extra_len = struct.unpack_from("<HH", header, 26)
    start = entry.header_offset + 30 + name_len + extra_len
    need(start <= z.start_dir and 0 <= entry.compress_size <= z.start_dir - start,
         "compressed member outside local ZIP area")
    stream.seek(start)
    remaining = entry.compress_size
    value = hashlib.sha256()
    while remaining:
        block = stream.read(min(remaining, 1 << 20))
        need(block, "truncated compressed member")
        value.update(block)
        remaining -= len(block)
    return value.hexdigest()


def inventory(z):
    infos = z.infolist()
    names = [i.filename for i in infos]
    need(len(names) == len(set(names)), "duplicate ZIP paths")
    need(len(infos) <= 8192, "entry count limit")
    limit = sum(i.file_size for i in infos)
    need(0 < limit <= MAX_TOTAL, "uncompressed ZIP total limit")
    files = {}
    for info in infos:
        if info.is_dir():
            continue
        need(0 <= info.file_size <= MAX_MEMBER, "member size limit")
        value = hashlib.sha256()
        count = 0
        with z.open(info) as stream:
            for block in iter(lambda: stream.read(1 << 20), b""):
                count += len(block)
                need(count <= info.file_size, "member overflow")
                value.update(block)
        need(count == info.file_size, "truncated member")
        files[info.filename] = {
            "bytes": count, "compressed_bytes": info.compress_size,
            "compression": info.compress_type, "sha256": value.hexdigest(),
            "compressed_sha256": compressed_sha(z, info),
        }
    return files


def compare_inventories(a, b):
    need(set(a) == set(b) and LIB in a, "different APK member inventory")
    need({k for k in a if k.startswith("lib/")} == {LIB},
         "expected exactly the pure Meow library")
    need({k: v for k, v in a.items() if k != LIB}
         == {k: v for k, v in b.items() if k != LIB},
         "a non-Meow member changed")
    return a[LIB], b[LIB]


def native_stages(root):
    raw = root / "core/generated/meow/jniLibs/arm64-v8a/libmeow_android_ffi.so"
    out = {"raw": raw}
    for category in ("merged_native_libs", "stripped_native_libs"):
        candidates = [p for p in (root / "app/intermediates" / category).rglob(raw.name)
                      if p.is_file() and "alphaRelease" in p.parts and "arm64-v8a" in p.parts]
        need(len(candidates) == 1, f"expected one actual {category} Meow library")
        out[category] = candidates[0]
    return out


def verified_inventory(apk, aapt2, code, version):
    with redirect_stdout(sys.stderr):
        GATE.verify(apk, aapt2, code, version, geo_experiment=False)
    with ZipFile(apk) as z:
        geo = verify_geo(z)
        expected = {n: {"raw_bytes": size, "raw_sha256": sha} for n, (size, sha) in SOURCE_FILES.items()}
        need(geo == expected, "different raw Geo input")
        return inventory(z)


def record(args):
    expected = release_profile_overrides(args.profile)
    prefix = "Meow release profile: "
    receipts = [json.loads(line[len(prefix):])
                for line in args.build_log.read_text().splitlines() if line.startswith(prefix)]
    need(receipts == [{"name": args.profile, "overrides": expected}], "actual native build profile not proven")
    members = verified_inventory(args.apk, args.aapt2, args.version_code, args.version_name)
    stages = native_stages(args.build_root)
    values = {label: digest_file(path) for label, path in stages.items()}
    need(values["raw"] == values["merged_native_libs"], "raw/merged Meow mismatch")
    packaged = members[LIB]
    need(values["stripped_native_libs"] == {"bytes": packaged["bytes"], "sha256": packaged["sha256"]},
         "packaged/stripped Meow mismatch")
    for label, path in stages.items():
        check_elf(path, args.readelf, pure_profile=True)
        report = subprocess.check_output(
            [args.readelf, "--wide", "--file-header", "--program-headers", "--sections",
             "--dynamic", "--notes", str(path)], text=True
        )
        (args.output.parent / f"{args.profile}-{label}.readelf.txt").write_text(report)
    result = {
        "source": args.commit, "profile": args.profile, "overrides": expected,
        "input_receipt": digest_file(args.inputs), "apk": digest_file(args.apk),
        "native_stages": values, "packaged_meow": packaged,
    }
    return result


def check_profile_pair(comparison, records):
    need(comparison in COMPARISONS, "unknown size comparison")
    profiles = COMPARISONS[comparison]
    need(len(records) == 2, "expected two profile receipts")
    for record, profile in zip(records, profiles):
        need(record.get("profile") == profile and
             record.get("overrides") == release_profile_overrides(profile),
             "wrong size profile receipt")
    a, b = (r["overrides"] for r in records)
    different = {key for key in a.keys() | b.keys() if a.get(key) != b.get(key)}
    need(different == {"CARGO_PROFILE_RELEASE_OPT_LEVEL"},
         "more than one profile variable changed")
    return profiles


def compare(args):
    baseline, candidate = args.baseline, args.candidate
    members_a = verified_inventory(baseline, args.aapt2, args.version_code, args.version_name)
    members_b = verified_inventory(candidate, args.aapt2, args.version_code, args.version_name)
    libs = compare_inventories(members_a, members_b)
    records = [json.loads(path.read_text()) for path in (args.baseline_record, args.candidate_record)]
    profiles = check_profile_pair(args.comparison, records)
    for record, profile, apk, native in zip(records, profiles, (baseline, candidate), libs):
        need(record["source"] == args.commit and record["profile"] == profile, "incorrect experiment identity")
        need(record["input_receipt"] == digest_file(args.inputs), "input identity changed")
        need(record["overrides"] == release_profile_overrides(profile), "wrong profile overrides")
        need(record["apk"] == digest_file(apk) and record["packaged_meow"] == native,
             "record does not describe actual APK bytes")
        need(record["native_stages"]["raw"] == record["native_stages"]["merged_native_libs"],
             "raw/merged Meow mismatch")
        need(record["native_stages"]["stripped_native_libs"] ==
             {"bytes": native["bytes"], "sha256": native["sha256"]}, "stripped Meow mismatch")
    return {
        "comparison": args.comparison,
        "source": args.commit, "measurement_only": True, "device_verified": False,
        "performance_verified": False, "release_eligible": False,
        "identical_non_meow_members": len(members_a) - 1,
        "baseline": records[0], "candidate": records[1],
        "apk_delta_bytes": records[1]["apk"]["bytes"] - records[0]["apk"]["bytes"],
        "meow_raw_delta_bytes": records[1]["native_stages"]["raw"]["bytes"] -
                               records[0]["native_stages"]["raw"]["bytes"],
        "meow_zip_delta_bytes": libs[1]["compressed_bytes"] - libs[0]["compressed_bytes"],
    }


def main():
    p = argparse.ArgumentParser(description=__doc__)
    actions = p.add_subparsers(dest="action", required=True)
    for name in ("record", "compare"):
        q = actions.add_parser(name)
        q.add_argument("--aapt2", required=True)
        q.add_argument("--version-code", required=True, type=int)
        q.add_argument("--version-name", required=True)
        q.add_argument("--commit", required=True)
        q.add_argument("--inputs", required=True, type=Path)
        if name == "record":
            q.add_argument("--profile", choices=PROFILES, required=True)
            q.add_argument("--apk", type=Path, required=True)
            q.add_argument("--build-root", type=Path, required=True)
            q.add_argument("--build-log", type=Path, required=True)
            q.add_argument("--readelf", required=True)
            q.add_argument("--output", type=Path, required=True)
        else:
            q.add_argument("--comparison", choices=tuple(COMPARISONS), default="thin-vs-s")
            for flag in ("baseline", "candidate", "baseline-record", "candidate-record"):
                q.add_argument("--" + flag, required=True, type=Path)
    args = p.parse_args()
    try:
        if args.action == "record":
            result = record(args)
            args.output.write_text(json.dumps(result, sort_keys=True, indent=2) + "\n")
        else:
            result = compare(args)
        print(json.dumps(result, sort_keys=True, indent=2))
    except (OSError, ValueError, KeyError, TypeError, BadZipFile, subprocess.CalledProcessError) as e:
        p.exit(1, f"Pure Rust size gate failed: {e}\n")


if __name__ == "__main__":
    main()
