#!/usr/bin/env python3
"""Fetch/verify only the exact Maven JVM fixture dependencies, before isolation."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile

MAVEN = "https://repo.maven.apache.org/maven2"
ARTIFACTS = (
    ("org.jetbrains.kotlin", "kotlin-compiler-embeddable", "2.1.0", "c1b139a6f251c3b99e92befa326cb75d93a001d74c3ac601155a8cdb0d253783"),
    ("org.jetbrains.kotlin", "kotlin-daemon-embeddable", "2.1.0", "6aa581bd53c3500e380e4bb6b2407f6d233910012f425349c2ed5a8ddbe29eac"),
    ("org.jetbrains.kotlin", "kotlin-reflect", "1.6.10", "3277ac102ae17aad10a55abec75ff5696c8d109790396434b496e75087854203"),
    ("org.jetbrains.kotlin", "kotlin-script-runtime", "2.1.0", "15a2b82119e9f145ea028029bd31166584648a419157c20948c124fa33d40e50"),
    ("org.jetbrains.kotlin", "kotlin-stdlib", "2.1.0", "d6f91b7b0f306cca299fec74fb7c34e4874d6f5ec5b925a0b4de21901e119c3f"),
    ("org.jetbrains.kotlinx", "kotlinx-coroutines-core-jvm", "1.6.4", "c24c8bb27bb320c4a93871501a7e5e0c61607638907b197aef675513d4c820be"),
    ("org.jetbrains.intellij.deps", "trove4j", "1.0.20200330", "c5fd725bffab51846bf3c77db1383c60aaaebfe1b7fe2f00d23fe1b7df0a439d"),
    ("org.jetbrains", "annotations", "13.0", "ace2a10dc8e2d5fd34925ecac03e4988b2c0f851650c94b8cef49ba1bd111478"),
    ("org.jetbrains.kotlinx", "kotlinx-serialization-core-jvm", "1.3.3", "7ef62d1a0114052608d0f541c17b25f1faac17a270d5e26217ac4329ea164752"),
    ("org.jetbrains.kotlinx", "kotlinx-serialization-json-jvm", "1.3.3", "2a0dd7c162c3cc6d713610b81d809bd5976a140dc9efb1eb7152caf093509965"),
)
RUNTIME_NAMES = {"kotlin-stdlib", "annotations", "kotlinx-serialization-core-jvm", "kotlinx-serialization-json-jvm"}
MAX_JAR = 128 * 1024 * 1024


def verified_jar(path, expected):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= MAX_JAR:
        raise RuntimeError(f"missing/invalid pinned artifact: {path.name}")
    digest = hashlib.sha256()
    length = 0
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            length += len(block)
            if length > MAX_JAR:
                raise RuntimeError("pinned artifact too large")
            digest.update(block)
    if digest.hexdigest() != expected:
        raise RuntimeError(f"pinned Maven SHA256 mismatch: {path.name}")
    return path


def verified_paths(root):
    root = root.resolve(strict=True)
    compiler, runtime = [], []
    for group, name, version, digest in ARTIFACTS:
        jar = verified_jar(root / f"{name}-{version}.jar", digest)
        if not name.startswith("kotlinx-serialization-"):
            compiler.append(jar)
        if name in RUNTIME_NAMES:
            runtime.append(jar)
    return compiler, runtime


def fetch(root):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    root = root.resolve(strict=True)
    for group, name, version, digest in ARTIFACTS:
        filename = f"{name}-{version}.jar"
        dest = root / filename
        if dest.exists() or dest.is_symlink():
            verified_jar(dest, digest)
            continue
        url = f"{MAVEN}/{group.replace('.', '/')}/{name}/{version}/{filename}"
        with tempfile.TemporaryDirectory(prefix="maven-pinned-", dir=root) as tmp:
            staged = Path(tmp) / filename
            # HTTPS exact Maven coordinates, no redirect/provider substitute.
            subprocess.run(["curl", "-q", "--fail", "--silent", "--show-error", "--proto", "=https",
                            "--tlsv1.2", "--max-redirs", "0", "--max-time", "180",
                            "--max-filesize", str(MAX_JAR), "--output", str(staged), url], check=True)
            verified_jar(staged, digest)
            staged.replace(dest)
    verified_paths(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--fetch", action="store_true", help="public dependency setup only, before isolation")
    args = parser.parse_args()
    if args.fetch:
        fetch(args.directory)
    compiler, runtime = verified_paths(args.directory)
    print(f"PINNED_JVM_ARTIFACTS_OK: {len(ARTIFACTS)} exact SHA256, {len(compiler)} compiler, {len(runtime)} runtime")
