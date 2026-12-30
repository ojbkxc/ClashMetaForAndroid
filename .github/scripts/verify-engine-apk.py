#!/usr/bin/env python3
"""Verify the packaged (not checkout) identity, ABI and native payload."""
import argparse
import importlib.util
import os
from collections import Counter
from pathlib import Path
import re
import subprocess
from zipfile import ZipFile

ENGINE_KEY = "com.lxseek.alpha.CORE_ENGINE"
ABI = "arm64-v8a"
NATIVE = "lib/" + ABI + "/"
MEOW = NATIVE + "libmeow_android_ffi.so"
GEO = ("assets/geoip.metadb", "assets/geosite.dat")
NOTICES = ("assets/licenses/LICENSE.meow-rs", "assets/licenses/LICENSE.meow-android")


def verify_payload(apk, engine):
    if engine not in ("go", "rust"):
        raise ValueError("unrecognized engine")
    with ZipFile(apk) as f:
        names = Counter(entry.filename for entry in f.infolist() if not entry.is_dir())
        libs = [n for n in names if n.startswith("lib/")]
        for n in libs:
            if names[n] != 1 or not n.startswith(NATIVE) or not n.endswith(".so"):
                raise ValueError(f"unexpected/duplicate ABI member: {n}")
            with f.open(n) as so:
                header = so.read(64)
            # ELFCLASS64, little endian, shared object, EM_AARCH64.
            if (len(header) != 64 or header[:7] != b"\x7fELF\x02\x01\x01" or
                    header[16:20] != b"\x03\x00\xb7\x00"):
                raise ValueError(f"non-arm64 shared object: {n}")
        for n in (NATIVE + "libclash.so", NATIVE + "libbridge.so"):
            if names[n] != 1:
                raise ValueError(f"missing {n}")
        for n in GEO:
            if names[n] != 1 or f.getinfo(n).file_size == 0:
                raise ValueError(f"missing/empty offline rules: {n}")
        for n in (MEOW, *NOTICES):
            if names[n] != (1 if engine == "rust" else 0):
                raise ValueError(f"{engine} engine payload mismatch: {n}")
        if engine == "rust":
            for n in NOTICES:
                notice = Path(__file__).resolve().parents[2] / "core/src/rust" / n.rsplit("/", 1)[1]
                if f.read(n) != notice.read_bytes():
                    raise ValueError(f"license differs from pinned source: {n}")


def verify_manifest(badging, tree, engine):
    if not re.search(r"^package: name='com\.lxseek\.alpha' ", badging, re.M):
        raise ValueError("application ID mismatch")
    if not re.search(r"^native-code: 'arm64-v8a'\s*$", badging, re.M):
        raise ValueError("manifest/package contains unexpected ABI")
    # Dump XML by element; never accept a matching value on another tag.
    meta = [element for element in re.split(r"(?m)^\s*E: ", tree)
            if element.startswith("meta-data ") and
            re.search(r'A: android:name\([^)]*\)="' + re.escape(ENGINE_KEY) + '"', element)]
    if len(meta) != 1 or not re.search(r'A: android:value\([^)]*\)="' + engine + '"', meta[0]):
        raise ValueError(f"expected exactly one {ENGINE_KEY}={engine} in APK")


def footprint(apk, engine):
    report = [f"## {engine} APK footprint",
              f"APK total: {Path(apk).stat().st_size:,} bytes.",
              "", "| Native component | APK bytes | Extracted bytes |", "|---|---:|---:|"]
    with ZipFile(apk) as z:
        for name, role in (("libclash.so", "Mihomo config helper" if engine == "rust" else "Mihomo runtime"),
                           ("libbridge.so", "Go JNI bridge"), ("libmeow_android_ffi.so", "Meow runtime + JNI")):
            if engine == "go" and name == "libmeow_android_ffi.so":
                continue
            item = z.getinfo(NATIVE + name)
            report.append(f"| {role} (`{name}`) | {item.compress_size:,} | {item.file_size:,} |")
    return "\n".join(report) + "\n"


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--engine", choices=("go", "rust"), required=True)
    parser.add_argument("--aapt", required=True)
    parser.add_argument("--require-purpose-policy", action="store_true")
    parser.add_argument("apk")
    args = parser.parse_args()
    verify_payload(args.apk, args.engine)
    spec = importlib.util.spec_from_file_location(
        "connection_jni_gate", Path(__file__).with_name("verify-connection-jni.py")
    )
    connection_jni = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(connection_jni)
    connection_jni.verify(args.apk, args.engine, args.require_purpose_policy, require_history=True)
    def dump(*args_):
        return subprocess.check_output([args.aapt, "dump", *args_], text=True)
    verify_manifest(dump("badging", args.apk), dump("xmltree", args.apk, "AndroidManifest.xml"), args.engine)
    measured = footprint(args.apk, args.engine)
    print(measured)
    if summary := os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(summary, "a", encoding="utf-8") as stream:
            stream.write(measured)
    print(f"Verified {args.engine}: {ABI}, packaged manifest marker, native libraries and notices.")
