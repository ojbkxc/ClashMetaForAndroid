#!/usr/bin/env python3
"""Build-only evidence envelope; never a Magisk module, signer, or installer."""
import argparse
from dataclasses import dataclass
import hashlib
from io import BytesIO
import json
from pathlib import Path
import re
import stat
import subprocess
from zipfile import BadZipFile, ZipFile, ZipInfo, ZIP_STORED, ZIP_DEFLATED

from verify_magisk_candidate import Invalid, check, integer, hexid, version, no_dups, bad_constant, elf

CORE = "5ace53975cb654b8d26b7359bbe7390cb2c7ef61"
CORE_TREE = "052c0db08a6b22a1fbb51ddc6435f2fa51070fc5"
LOCK = "65d4fa822d42eb4d9557edf2fd4130bc1289d480da514075767f0138a7912422"
TOML = "77f635a731dd8eb0a43995e33685fdd831bebc3ee6793f245347880dd30d1ee3"
PATCH = "0d7f0a49a291224cd06c78e3e1b8c6399c5ae0e93d50ee14e313e24b5a4d0898"
FEATURES = ("alloc-mimalloc,ss,ss-obfs,ss-v2ray-plugin,trojan,vless,vless-vision,vless-encryption,"
            "vmess,snell,hysteria2,tuic,anytls,wireguard,masque,tailscale,ech-tls-tunnel,mux,kcptun,"
            "shadow-tls,restls,jls,gost-plugin,dns-server,dns-encrypted,dns-doh-h2,dns-quic,"
            "listener-http,listener-socks5,listener-mixed,api-tls,public-suffix").split(",")
API = 24
MAX = 100 << 20
INNER = {"meow": 96 << 20, "LICENSE.meow-rs": 262144, "elf.txt": 262144,
         "dependency-tree.txt": 1 << 20, "source-manifest.json": 16384, "SHA256SUMS": 4096}
EMBED = "evidence/standalone-cli-artifact.zip"
OUTER = {"README-BUILD-ONLY.txt": 4096, "manifest.json": 16384, EMBED: MAX}
WARNING = (b"BUILD EVIDENCE ONLY. NOT A MAGISK/KERNELSU MODULE. DO NOT FLASH.\n"
           b"Contains an unchanged standalone Android CLI CI artifact as inert evidence.\n"
           b"No installer, module.prop, service, TUN, transparent proxy, system routing, or root actions.\n"
           b"No device or Manager acceptance; checksums are not an independent signature.\n")
RECEIPT_KEYS = set(("abi android_api_note android_api_target build_only bytes cargo_lock_sha256 "
                    "cargo_toml_sha256 cli_android_service_commands cli_patch_script_sha256 "
                    "cli_patched_main_sha256 cli_patched_subcommands_sha256 core_commit core_tree "
                    "device_verified dt_needed engine executable features installable minimum_android_api "
                    "ndk ndk_source_properties_sha256 profile project_commit rust sha256 system_routes "
                    "target transparent_proxy tun").split())


@dataclass(frozen=True)
class Expected:
    version_name: str
    version_code: int
    source_commit: str
    artifact_sha256: str
    run_id: int
    artifact_id: int

    def validate(self):
        check(version(self.version_name) and integer(self.version_code, 1, 2147483647)
              and hexid(self.source_commit, 40) and hexid(self.artifact_sha256, 64)
              and integer(self.run_id, 1, (1 << 63)-1) and integer(self.artifact_id, 1, (1 << 63)-1),
              "expected_evidence")

    def filename(self):
        self.validate()
        return f"Android-Magisk-v{self.version_name}-arm64-v8a-build-only-{self.source_commit[:12]}.zip"


def bind_source_version(gradle_text: str, expected: Expected):
    """Version labels must originate from the exact reviewed project source."""
    expected.validate()
    names = re.findall(r'^\s*versionName\s*=\s*"([0-9]+\.[0-9]+\.[0-9]+)"\s*$', gradle_text, re.M)
    codes = re.findall(r'^\s*versionCode\s*=\s*([1-9][0-9]*)\s*$', gradle_text, re.M)
    check(names == [expected.version_name] and codes == [str(expected.version_code)], "source_version_mismatch")


def read_source_version(repo_root: Path, expected: Expected):
    expected.validate()
    try:
        result = subprocess.run(["git", "-C", str(repo_root), "show", expected.source_commit + ":build.gradle.kts"],
            check=True, capture_output=True, timeout=15)
        check(len(result.stdout) <= 1024*1024, "source_version_size")
        bind_source_version(result.stdout.decode("utf-8", "strict"), expected)
    except (OSError, subprocess.SubprocessError, UnicodeError):
        raise Invalid("source_version_unavailable") from None


def sha(data):
    return hashlib.sha256(data).hexdigest()


def decode(data):
    try:
        return json.loads(data.decode("utf-8", "strict"), object_pairs_hook=no_dups, parse_constant=bad_constant)
    except (UnicodeError, ValueError, RecursionError):
        raise Invalid("invalid_evidence_json") from None


def json_bytes(value):
    return json.dumps(value, sort_keys=True, indent=2).encode("utf-8") + b"\n"


def members(blob, inventory, *, inner):
    """Never extract. Require exact safe ZIP inventory and bounded full CRC reads."""
    check(22 <= len(blob) <= MAX + (1 << 16), "zip_size")
    with ZipFile(BytesIO(blob)) as archive:
        infos = archive.infolist()
        check(not archive.comment and len(infos) == len(inventory), "zip_inventory")
        seen = set()
        total = 0
        out = {}
        for info in infos:
            name = info.filename
            check(name in inventory and name == info.orig_filename and name not in seen, "zip_path")
            mode = info.external_attr >> 16
            expect_mode = 0o755 if inner and name == "meow" else 0o644
            check(info.create_system == 3 and stat.S_IFMT(mode) == stat.S_IFREG
                  and stat.S_IMODE(mode) == expect_mode and not info.is_dir()
                  and not (info.external_attr & 0x10), "zip_mode")
            check(not info.comment and not info.extra and not info.flag_bits & ~(0x800 | 8 | 6)
                  and info.compress_type in (ZIP_STORED, ZIP_DEFLATED), "zip_metadata")
            check(inner or (info.flag_bits == 0 and info.compress_type == ZIP_STORED), "outer_metadata")
            check(integer(info.file_size, 1, inventory[name]), "zip_member_size")
            total += info.file_size
            check(total <= MAX + (1 << 16), "zip_total")
            with archive.open(info) as f:
                value = f.read(inventory[name] + 1)
                check(len(value) == info.file_size and not f.read(1), "zip_read_size")
            out[name] = value
            seen.add(name)
        check(seen == set(inventory), "zip_inventory")
    return out


def read_receipt(blob, expected):
    expected.validate()
    check(sha(blob) == expected.artifact_sha256, "external_artifact_digest")
    found = members(blob, INNER, inner=True)
    sums = found.pop("SHA256SUMS")
    want = {}
    try:
        for line in sums.decode("ascii").splitlines():
            m = re.fullmatch(r"([0-9a-f]{64})  ([A-Za-z0-9_.-]+)", line)
            check(m is not None and m[2] in found and m[2] not in want, "checksum_inventory")
            want[m[2]] = m[1]
    except UnicodeError:
        raise Invalid("checksum_encoding") from None
    hashes = {name: sha(data) for name, data in found.items()}
    check(want == hashes, "checksum_digest")
    m = decode(found["source-manifest.json"])
    check(isinstance(m, dict) and set(m) == RECEIPT_KEYS, "receipt_schema")
    check(m["project_commit"] == expected.source_commit and m["core_commit"] == CORE
          and m["core_tree"] == CORE_TREE and m["cargo_lock_sha256"] == LOCK
          and m["cargo_toml_sha256"] == TOML and m["cli_patch_script_sha256"] == PATCH,
          "receipt_pins")
    check(m["abi"] == "arm64-v8a" and m["target"] == "aarch64-linux-android" and m["engine"] == "rust"
          and m["profile"] == "android-application-proxy-cli" and m["executable"] == "meow"
          and m["ndk"] == "29.0.14206865" and isinstance(m["rust"], str)
          and re.fullmatch(r"rustc 1\.100\.1 \([0-9a-f]{9,40} \d{4}-\d\d-\d\d\)", m["rust"])
          and all(integer(m[k], API, API) for k in
                  ("android_api_note", "android_api_target", "minimum_android_api")),
          "receipt_platform")
    check(m["build_only"] is True and all(m[k] is False for k in
          ("cli_android_service_commands", "device_verified", "installable", "system_routes", "transparent_proxy", "tun")),
          "receipt_capability")
    check(m["features"] == FEATURES and all(hexid(m[k], 64) for k in
          ("cli_patched_main_sha256", "cli_patched_subcommands_sha256", "ndk_source_properties_sha256")),
          "receipt_metadata")
    check(integer(m["bytes"], 1, INNER["meow"]) and m["bytes"] == len(found["meow"])
          and m["sha256"] == hashes["meow"], "receipt_binary")
    needed = elf(found["meow"], expected_api=API)
    check(m["dt_needed"] == needed, "receipt_needed")
    try:
        dependencies = found["dependency-tree.txt"].decode("utf-8", "strict")
        check(not re.search(r"(?m)^\s*(?:route_manager|tun-rs) v", dependencies), "receipt_routing_dependency")
        check(all(found[n].decode("utf-8", "strict").strip() for n in
                  ("LICENSE.meow-rs", "elf.txt", "dependency-tree.txt")), "receipt_text")
    except UnicodeError:
        raise Invalid("receipt_text") from None
    return m, hashes


def manifest(blob, expected):
    receipt, hashes = read_receipt(blob, expected)
    return {
        "schemaVersion": 1,
        "artifactType": "android-magisk-build-evidence",
        "fileName": expected.filename(),
        "versionName": expected.version_name, "versionCode": expected.version_code,
        "sourceCommit": expected.source_commit, "coreCommit": CORE,
        "engine": "rust", "abi": "arm64-v8a", "minimumCliAndroidApi": API,
        "installable": False, "flashable": False, "deviceVerified": False,
        "rootService": False, "systemRoutes": False, "tun": False,
        "signatureVerified": False,
        "cliEvidence": {
            "path": EMBED, "bytes": len(blob), "sha256": expected.artifact_sha256,
            "workflowRunId": expected.run_id, "artifactId": expected.artifact_id,
            "binaryBytes": receipt["bytes"], "binarySha256": receipt["sha256"],
            "dependencies": receipt["dt_needed"], "memberSha256": hashes,
        },
    }


def canonical(blob, m):
    out = BytesIO()
    with ZipFile(out, "w", compression=ZIP_STORED, allowZip64=False) as z:
        for name, data in (("README-BUILD-ONLY.txt", WARNING), ("manifest.json", json_bytes(m)), (EMBED, blob)):
            info = ZipInfo(name, date_time=(1980, 1, 1, 0, 0, 0))
            info.create_system = 3
            info.external_attr = (stat.S_IFREG | 0o644) << 16
            z.writestr(info, data)
    return out.getvalue()


def package(blob, expected):
    result = canonical(blob, manifest(blob, expected))
    verify(result, expected)
    return result


def verify(blob, expected):
    found = members(blob, OUTER, inner=False)
    check(found["README-BUILD-ONLY.txt"] == WARNING, "evidence_warning")
    # Recompute instead of trusting a self-declared manifest. Byte equality also
    # rejects duplicate keys, altered booleans and alternate schemas.
    m = manifest(found[EMBED], expected)
    check(found["manifest.json"] == json_bytes(m), "evidence_manifest")
    # Canonical re-encoding excludes hidden local records, prefixes, trailers,
    # extra entry metadata and alternate ZIP interpretations.
    check(blob == canonical(found[EMBED], m), "noncanonical_evidence_zip")
    return True


def read_bounded(path):
    check(path.is_file() and path.stat().st_size <= MAX + (1 << 16), "input_size")
    with path.open("rb") as f:
        blob = f.read(MAX + (1 << 16) + 1)
    check(len(blob) <= MAX + (1 << 16), "input_size")
    return blob


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("mode", choices=("package", "verify"))
    p.add_argument("input", type=Path)
    p.add_argument("--output", type=Path)
    p.add_argument("--version-name", required=True)
    p.add_argument("--version-code", required=True, type=int)
    p.add_argument("--source-commit", required=True)
    p.add_argument("--repo-root", type=Path, default=Path(__file__).resolve().parent.parent)
    p.add_argument("--artifact-sha256", required=True)
    p.add_argument("--run-id", required=True, type=int)
    p.add_argument("--artifact-id", required=True, type=int)
    a = p.parse_args()
    e = Expected(a.version_name, a.version_code, a.source_commit, a.artifact_sha256, a.run_id, a.artifact_id)
    try:
        e.validate()
        read_source_version(a.repo_root, e)
        source = read_bounded(a.input)
        if a.mode == "package":
            check(a.output is not None and a.output.name == e.filename(), "build_only_filename")
            result = package(source, e)
            with a.output.open("xb") as f: f.write(result)
            print("Build-only evidence SHA-256:", sha(result))
        else:
            check(a.output is None and a.input.name == e.filename(), "build_only_filename")
            verify(source, e)
        print("PASS: build evidence only; not flashable/installable, signed, or device verified")
    except (OSError, ValueError, RuntimeError, EOFError, BadZipFile, NotImplementedError) as exc:
        print("REJECTED:", str(exc) if isinstance(exc, Invalid) else "invalid_evidence")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
