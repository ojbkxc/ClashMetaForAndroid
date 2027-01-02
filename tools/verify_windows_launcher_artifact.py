"""Offline exact same-run archive + launcher receipt check before native startup."""
from pathlib import Path
import sys
from package_rust_desktop import verify_packaged_manifest, parse_sidecar, sha256_file

def verify(archive: Path, version: str, source: str):
    exe = archive.with_suffix(".exe")
    files = (archive, exe)
    if {p.name for p in archive.parent.iterdir()} != {p.name for p in files} | {p.name+".sha256" for p in files}:
        raise ValueError("Windows artifact inventory differs")
    for p in files:
        if parse_sidecar(p.with_name(p.name+".sha256"), p.name) != sha256_file(p):
            raise ValueError("Windows artifact checksum mismatch")
    manifest = verify_packaged_manifest(archive, version, source)
    if manifest["target"] != "aarch64-pc-windows-msvc" or manifest.get("native_smoke_executed") is not False or "standalone_launcher" not in manifest:
        raise ValueError("Windows ARM64 role/architecture mismatch")

if __name__ == "__main__":
    verify(Path(sys.argv[1]), sys.argv[2], sys.argv[3])
