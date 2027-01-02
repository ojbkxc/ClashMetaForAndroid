#!/usr/bin/env python3
"""Build experiment-only Geo assets from one verified public v2.0.5 APK."""
import argparse
import hashlib
import io
import json
from pathlib import Path
import subprocess
import tempfile
import urllib.request
from zipfile import ZipFile

SOURCE_APK_BYTES = 25_610_830
SOURCE_APK_SHA256 = "6883a1703813ce1fcfe7fa20eef215c6309166d3b912bc862107b67b82e73b3a"
SOURCE_FILES = {
    "country.mmdb": (7_671_268, "939abb7b487be8b3e84cc54fadddb2e794b76b73bc548817cb66e35292cfc2f5"),
    "geosite.dat": (4_410_574, "7089e70d6c21999e7b307a088e2a53c44bdffedda82f2fd6b82c8746246c40ff"),
}
SUBDIR = "geo-seed-experiment"

def sha(data):
    return hashlib.sha256(data).hexdigest()

def download_pinned():
    # Same bytes as the reference APK, independent of release retention.
    base = "https://raw.githubusercontent.com/MetaCubeX/meta-rules-dat/c79532091ad4c0b0b6926a9b511fe1119e1fd804/"
    result = {}
    for name, (size, digest) in SOURCE_FILES.items():
        with urllib.request.urlopen(base + name, timeout=90) as stream:
            data = stream.read(size + 1)
        if len(data) != size or sha(data) != digest:
            raise ValueError("Geo seed content mismatch: " + name)
        result[name] = data
    return result


def read_sources(apk_bytes, expected_size=SOURCE_APK_BYTES, expected_sha=SOURCE_APK_SHA256,
                 expected_files=SOURCE_FILES):
    if len(apk_bytes) != expected_size or sha(apk_bytes) != expected_sha:
        raise ValueError("Geo experiment seed APK identity mismatch")
    result = {}
    with ZipFile(io.BytesIO(apk_bytes)) as archive:
        for name, (size, digest) in expected_files.items():
            entries = [item for item in archive.infolist() if item.filename == "assets/" + name]
            if len(entries) != 1 or entries[0].file_size != size:
                raise ValueError("missing/duplicate/incorrect Geo seed: " + name)
            with archive.open(entries[0]) as stream:
                raw = stream.read(size + 1)
            if len(raw) != size or sha(raw) != digest:
                raise ValueError("Geo seed content mismatch: " + name)
            result[name] = raw
    return result

def encode(raw, zstd):
    # Explicit stdin size; the host encoder adds no APK dependency.
    encoded = subprocess.run([zstd, "-q", "-19", "-T1", "--check",
                              "--stream-size=" + str(len(raw)), "-c"],
                             input=raw, capture_output=True, timeout=90, check=True).stdout
    if not encoded or len(encoded) >= len(raw):
        raise ValueError("unexpected Geo compression result")
    decoded = subprocess.run([zstd, "-q", "-d", "-c"], input=encoded,
                             capture_output=True, timeout=30, check=True).stdout
    if decoded != raw:
        raise ValueError("Geo compressed bytes failed exact round trip")
    return encoded

def asset_content(raw, mode, zstd="zstd"):
    if set(raw) != set(SOURCE_FILES):
        raise ValueError("invalid Geo seed inventory")
    if mode == "raw":
        return dict(raw)
    if mode != "zstd":
        raise ValueError("invalid Geo experiment mode")
    metadata, result = {}, {}
    for name in sorted(raw):
        encoded = encode(raw[name], zstd)
        result[SUBDIR + "/" + name + ".zst"] = encoded
        metadata[name] = {"raw_bytes": len(raw[name]), "raw_sha256": sha(raw[name]),
                          "encoded_bytes": len(encoded), "encoded_sha256": sha(encoded)}
    manifest = {"schema_version": 1, "codec": "zstd", "files": metadata}
    result[SUBDIR + "/manifest.json"] = (json.dumps(manifest, sort_keys=True,
        separators=(",", ":"), ensure_ascii=True) + "\n").encode("ascii")
    return result

def install_generated(output, content):
    if output.is_symlink():
        raise ValueError("generated Geo output is a symlink")
    if output.exists():
        if not output.is_dir():
            raise ValueError("generated Geo output is not a directory")
        if any(output.iterdir()):
            actual = {}
            for item in output.rglob("*"):
                if item.is_symlink():
                    raise ValueError("generated Geo output contains a symlink")
                if item.is_file():
                    name = item.relative_to(output).as_posix()
                    if name not in content or item.stat().st_size != len(content[name]):
                        raise ValueError("stale generated Geo output; clean experiment build only")
                    actual[name] = item.read_bytes()
            if actual != content:
                raise ValueError("stale generated Geo output; clean experiment build only")
            return
    output.parent.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix=".geo-seed-", dir=output.parent) as temp:
        stage = Path(temp) / "assets"
        for name, value in content.items():
            file = stage / name
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_bytes(value)
        stage.rename(output)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group(required=True)
    source.add_argument("--source-apk", type=Path)
    source.add_argument("--pinned", action="store_true")
    parser.add_argument("--output", required=True, type=Path)
    parser.add_argument("--mode", required=True, choices=("raw", "zstd"))
    parser.add_argument("--zstd", default="zstd")
    args = parser.parse_args()
    if args.source_apk and args.source_apk.stat().st_size != SOURCE_APK_BYTES:
        raise SystemExit("Geo experiment seed APK size mismatch")
    raw = download_pinned() if args.pinned else read_sources(args.source_apk.read_bytes())
    content = asset_content(raw, args.mode, args.zstd)
    install_generated(args.output, content)
    receipt = {"mode": args.mode, "reference_apk_sha256": SOURCE_APK_SHA256,
               "assets": {name: {"bytes": len(data), "sha256": sha(data)}
                          for name, data in sorted(content.items())}}
    if args.mode == "zstd":
        receipt["zstd"] = subprocess.check_output([args.zstd, "--version"], text=True).strip()
    print(json.dumps(receipt, sort_keys=True))

if __name__ == "__main__":
    main()
