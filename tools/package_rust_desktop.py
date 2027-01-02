#!/usr/bin/env python3
"""Verify, package, and consolidate multi-platform Rust core/CLI preview artifacts.

Keeps desktop release tags strictly separated (desktop-vX.Y.Z) so Android
v2.0.x release streams and Latest tags can never be modified by this tool.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import tempfile
import unicodedata
import zipfile

PINNED_MEOW_COMMIT = "5ace53975cb654b8d26b7359bbe7390cb2c7ef61"
DESKTOP_TAG_RE = re.compile(r"^desktop-v[0-9]+\.[0-9]+\.[0-9]+$")
VERSION_RE = re.compile(r"^[0-9]+\.[0-9]+\.[0-9]+$")
SHA256_RE = re.compile(r"^[0-9a-f]{64}$")
WINDOWS_LAUNCHER_FILES = ("lxseek-desktop.exe", "lxseek.exe", "lxseek-cli.exe",
    "wintun.dll", "Country.mmdb", "geosite.dat", "LICENSE", "LICENSE.wintun.txt",
    "MEOW-LICENSE", "NOTICE", "README.txt")


def launcher_bundle_digest(payloads):
    if set(payloads) != set(WINDOWS_LAUNCHER_FILES):
        raise ValueError("launcher runtime payload inventory mismatch")
    identity = hashlib.sha256()
    for name in WINDOWS_LAUNCHER_FILES:
        identity.update(name.encode("ascii"))
        identity.update(bytes.fromhex(payloads[name]["sha256"]))
    return identity.hexdigest()


TARGETS: dict[str, dict[str, object]] = {
    "x86_64-pc-windows-msvc": {
        "label": "windows-amd64",
        "os": "windows",
        "arch": "amd64",
        "format": "pe",
        "machine": 0x8664,
        "ext": ".exe",
        "archive": "zip",
    },
    "aarch64-pc-windows-msvc": {
        "label": "windows-arm64",
        "os": "windows",
        "arch": "arm64",
        "format": "pe",
        "machine": 0xAA64,
        "ext": ".exe",
        "archive": "zip",
    },
    "x86_64-apple-darwin": {
        "label": "macos-amd64",
        "os": "macos",
        "arch": "amd64",
        "format": "macho64",
        "cputype": 0x01000007,
        "ext": "",
        "archive": "tar.gz",
    },
    "aarch64-apple-darwin": {
        "label": "macos-arm64",
        "os": "macos",
        "arch": "arm64",
        "format": "macho64",
        "cputype": 0x0100000C,
        "ext": "",
        "archive": "tar.gz",
    },
    "x86_64-unknown-linux-gnu": {
        "label": "linux-amd64",
        "os": "linux",
        "arch": "amd64",
        "format": "elf64",
        "e_machine": 62,
        "ext": "",
        "archive": "tar.gz",
    },
    "aarch64-unknown-linux-gnu": {
        "label": "linux-arm64",
        "os": "linux",
        "arch": "arm64",
        "format": "elf64",
        "e_machine": 183,
        "ext": "",
        "archive": "tar.gz",
    },
}


def sha256_file(path: Path) -> str:
    h = hashlib.sha256()
    with path.open("rb") as f:
        for chunk in iter(lambda: f.read(1024 * 1024), b""):
            h.update(chunk)
    return h.hexdigest()


def write_sha256_sidecar(path: Path) -> Path:
    digest = sha256_file(path)
    sidecar = path.parent / f"{path.name}.sha256"
    sidecar.write_text(f"{digest}  {path.name}\n", encoding="utf-8", newline="\n")
    return sidecar


def parse_sidecar(sidecar: Path, expected_name: str) -> str:
    text = sidecar.read_text(encoding="utf-8").strip()
    parts = text.split(None, 1)
    if len(parts) != 2:
        raise ValueError(f"malformed checksum sidecar: {sidecar}")
    digest, name = parts[0].lower(), parts[1].lstrip("*")
    if not SHA256_RE.match(digest) or name != expected_name:
        raise ValueError(f"invalid checksum sidecar entry in {sidecar}: expected {expected_name}")
    return digest


def verify_binary(path: Path, target: str) -> dict[str, object]:
    if target not in TARGETS:
        raise ValueError(f"unsupported target: {target}")
    spec = TARGETS[target]
    if not path.is_file():
        raise ValueError(f"binary not found: {path}")
    size = path.stat().st_size
    if size < 64:
        raise ValueError(f"binary too small ({size} bytes): {path}")

    with path.open("rb") as f:
        head = f.read(64)
        fmt = spec["format"]
        if fmt == "pe":
            if head[:2] != b"MZ":
                raise ValueError(f"{path.name} is not a PE executable (missing MZ header)")
            pe_offset = struct.unpack_from("<I", head, 0x3C)[0]
            if pe_offset + 6 > size:
                raise ValueError(f"{path.name} has out-of-bounds PE header offset {pe_offset}")
            f.seek(pe_offset)
            pe_sig = f.read(6)
            if len(pe_sig) != 6 or pe_sig[:4] != b"PE\x00\x00":
                raise ValueError(f"{path.name} is missing PE\\0\\0 signature")
            machine = struct.unpack_from("<H", pe_sig, 4)[0]
            expected = int(spec["machine"])
            if machine != expected:
                raise ValueError(
                    f"{path.name} PE machine mismatch for {target}: got 0x{machine:04x}, expected 0x{expected:04x}"
                )
            header_info = {"format": "PE", "machine": f"0x{machine:04x}"}
        elif fmt == "elf64":
            if head[:4] != b"\x7fELF":
                raise ValueError(f"{path.name} is not an ELF binary")
            ei_class, ei_data = head[4], head[5]
            if ei_class != 2 or ei_data != 1:
                raise ValueError(
                    f"{path.name} is not 64-bit little-endian ELF (class={ei_class}, data={ei_data})"
                )
            e_machine = struct.unpack_from("<H", head, 18)[0]
            expected = int(spec["e_machine"])
            if e_machine != expected:
                raise ValueError(
                    f"{path.name} ELF e_machine mismatch for {target}: got {e_machine}, expected {expected}"
                )
            header_info = {"format": "ELF64-LE", "e_machine": e_machine}
        elif fmt == "macho64":
            magic, cputype = struct.unpack_from("<II", head, 0)
            if magic != 0xFEEDFACF:
                raise ValueError(f"{path.name} is not a 64-bit LE Mach-O binary (magic=0x{magic:08x})")
            expected = int(spec["cputype"])
            if cputype != expected:
                raise ValueError(
                    f"{path.name} Mach-O cputype mismatch for {target}: got 0x{cputype:08x}, expected 0x{expected:08x}"
                )
            header_info = {"format": "Mach-O-64", "cputype": f"0x{cputype:08x}"}
        else:
            raise ValueError(f"unknown binary format: {fmt}")

    return {
        "name": path.name,
        "target": target,
        "bytes": size,
        "sha256": sha256_file(path),
        **header_info,
    }


def verify_windows_launcher(path: Path, target: str) -> dict[str, object]:
    """Check exact PE32+ architecture and Windows GUI subsystem, not a CLI core."""
    verified = verify_binary(path, target)
    if TARGETS[target]["os"] != "windows":
        raise ValueError("launcher is Windows-only")
    with path.open("rb") as f:
        f.seek(0x3C)
        pe_offset = struct.unpack("<I", f.read(4))[0]
        f.seek(pe_offset + 4)
        coff = f.read(20)
        if len(coff) != 20 or struct.unpack_from("<H", coff, 16)[0] < 70:
            raise ValueError("missing launcher PE optional header")
        optional = f.read(70)
        if (len(optional) != 70 or struct.unpack_from("<H", optional)[0] != 0x20B
                or struct.unpack_from("<H", optional, 68)[0] != 2):
            raise ValueError("launcher must be PE32+ Windows GUI subsystem")
    return {**verified, "subsystem": "Windows GUI"}


def build_windows_launcher(repo_root: Path, staging: Path, target: str, toolchain: str, output: Path, native_smoke: bool):
    """Compile launcher only from this build's exact staging files, not old release assets."""
    manifest = repo_root.resolve() / "platform/windows-launcher/Cargo.toml"
    with tempfile.TemporaryDirectory(prefix="lxseek-launcher-target-") as build:
        env = dict(os.environ, LXSEEK_BUNDLE_DIR=str(staging.resolve()),
                   CARGO_TARGET_DIR=build, CARGO_INCREMENTAL="0",
                   RUSTFLAGS="-C target-feature=+crt-static")
        base = ["cargo", "+" + toolchain]
        flags = ["--release", "--locked", "--manifest-path", str(manifest), "--target", target]
        subprocess.run(base + ["test"] + flags + ([] if native_smoke else ["--no-run"]), env=env, check=True)
        subprocess.run(base + ["build"] + flags, env=env, check=True)
        binary = Path(build) / target / "release/lxseek-windows-launcher.exe"
        verify_windows_launcher(binary, target)
        shutil.copyfile(binary, output)


def validate_release_tag(tag: str) -> str:
    if not DESKTOP_TAG_RE.match(tag):
        raise ValueError(
            f"invalid desktop release tag {tag!r}: must match desktop-vX.Y.Z (Android v* tags are forbidden)"
        )
    return tag


def validate_product_versions(tag: str, gradle_text: str, cargo_text: str, lock_text: str) -> str:
    """A new desktop build must encode the same version as its package/tag."""
    import tomllib

    version = validate_release_tag(tag).removeprefix("desktop-v")
    gradle_versions = re.findall(r'(?m)^\s*versionName = "([^"]+)"\s*$', gradle_text)
    cargo = tomllib.loads(cargo_text)["package"]
    locked = [p for p in tomllib.loads(lock_text)["package"] if p["name"] == "lxseek-desktop"]
    if (gradle_versions != [version] or cargo.get("name") != "lxseek-desktop"
            or cargo.get("version") != version or len(locked) != 1
            or locked[0].get("version") != version):
        raise ValueError("desktop tag, Android versionName, Cargo package and lock version differ")
    return tag


def asset_stem(version: str, spec: dict, name_style: str = "legacy") -> str:
    if not VERSION_RE.fullmatch(version):
        raise ValueError(f"invalid version: {version!r}")
    if name_style == "legacy":
        return f"lxseek-rust-v{version}-{spec['label']}"
    if name_style == "short":
        os_name = {"linux": "Linux", "windows": "Windows", "macos": "macOS"}[spec["os"]]
        return f"{os_name}-{spec['arch']}-v{version}"
    raise ValueError("unknown release asset naming style")


def expected_asset_names(version: str, name_style: str = "legacy") -> list[str]:
    if not VERSION_RE.match(version):
        raise ValueError(f"invalid version: {version!r}")
    names: list[str] = []
    for spec in TARGETS.values():
        stem = asset_stem(version, spec, name_style)
        if spec["archive"] == "zip":
            names.append(f"{stem}.zip")
            names.append(f"{stem}.zip.sha256")
            names.append(f"{stem}.exe")
            names.append(f"{stem}.exe.sha256")
        else:
            names.append(f"{stem}.tar.gz")
            names.append(f"{stem}.tar.gz.sha256")
    return sorted(names)


def parse_bool(value: str) -> bool:
    low = value.strip().lower()
    if low == "true":
        return True
    if low == "false":
        return False
    raise ValueError(f"expected 'true' or 'false', got {value!r}")


def _readme_text(
    version: str,
    target: str,
    label: str,
    ext: str,
    native_smoke: bool,
    geo_bundled: bool = False,
    headless_only: bool = False,
    windows_launcher: bool = False,
) -> str:
    prefix = "" if ext else "./"
    smoke_note = (
        "Native host smoke checks executed (-v / --version / offline -t / desktop --version & unit tests)."
        if native_smoke
        else "Cross-compiled release artifact; native execution on target hardware was not run in CI."
    )
    geo_note = (
        "  - Offline Geo databases bundled: Country.mmdb and geosite.dat (staged automatically on start).\n"
        if geo_bundled
        else ""
    )
    linux_extra = (
        f"  {prefix}lxseek-desktop --open-browser         # Start headless Web UI and open authenticated local browser\n"
        f"  {prefix}lxseek-desktop --print-systemd-unit  # Reference template only; not an installed service\n"
        if not ext and label.startswith("linux-")
        else ""
    )
    usage = ("Start the lightweight browser-managed service (no graphical shell)" if headless_only
             else "Start local service, tray (Win/Mac), and desktop UI")
    headless_note = (
        "  - Linux service uses the same authenticated loopback Web UI without Wry/GTK/WebKit.\n"
        "  - For remote management use an existing authenticated SSH tunnel; never expose the management port publicly.\n"
        "  - The private runtime.json contains the per-session token. Use it only in the local browser; do not share it.\n"
        if headless_only else ""
    )
    platform_note = (
        ("  - Windows: double-click the standalone EXE for one-click management; or extract the entire ZIP and launch lxseek-desktop.exe.\n"
         if windows_launcher else "  - Windows: extract the whole ZIP and launch lxseek-desktop.exe; the separate .exe is the CLI core only.\n")
        + "  - The system WebView2 runtime is required for the graphical shell. No Windows SCM service installer.\n"
        if label.startswith("windows-") else
        "  - macOS: use Terminal in the extracted directory, then ./lxseek-desktop. No .app bundle, verified bundle identity or notarization.\n"
        "  - Do not bypass OS security checks; use a verified signed distribution when required.\n"
        if label.startswith("macos-") else
        "  - Linux: launch as an ordinary user, then configure a valid subscription and explicitly register the user service in Settings if desired.\n"
        "  - The included service file and printed unit are reference templates, not installation or machine-boot proof. Do not install with sudo.\n"
    )
    return (
        f"LanXing Network (lxseek) Multi-Platform Rust Desktop Preview\n"
        f"Version: desktop-v{version} ({label} / {target})\n"
        f"Pinned upstream engine: meow-rs {PINNED_MEOW_COMMIT}\n\n"
        f"Usage:\n"
        f"  {prefix}lxseek-desktop{ext}              # {usage}\n"
        f"  {prefix}lxseek-desktop{ext} --service    # Start headless local loopback web service (SIGTERM-safe)\n"
        f"{linux_extra}"
        f"  {prefix}lxseek{ext} -t -f config.yaml   # Validate a config offline\n"
        f"  {prefix}lxseek{ext} -f config.yaml      # Start proxy core directly\n"
        f"  {prefix}lxseek-cli{ext} --help          # Inspect control CLI commands\n\n"
        f"Notice:\n"
        "  - The management UI and visual assets are embedded in lxseek-desktop; no separate web-ui directory is required.\n"
        "  - Earth texture: NASA Earth Observatory / Blue Marble Next Generation (July 2004 topography and bathymetry); no endorsement implied.\n"
        f"  - Portable desktop preview: no MSI/NSIS/DMG installer, no OS code-signing/notarization.\n"
        f"  - Local service binds strictly to 127.0.0.1 with a random per-session token stored privately in runtime.json.\n"
        f"  - Unified subscription normalization supports Clash YAML/JSON, Base64 envelopes, URI node lists, and sing-box JSON.\n"
        f"  - Windows (HKCU Internet Settings) and Linux (GNOME gsettings / KDE kioslaverc) system proxy use persisted crash-recovery backup.\n"
        f"  - On Windows, wintun.dll 0.14.1 from the upstream SHA-256-pinned archive is included; the packager checks architecture and byte receipts, not Authenticode trust or TUN operation.\n"
        f"{geo_note}{headless_note}{platform_note}"
        f"  - {smoke_note}\n"
        f"  - Independent from Android v{version} APK releases.\n"
    )


def _write_tar_gz(staging: Path, stem: str, out_path: Path) -> None:
    with tarfile.open(out_path, "w:gz", format=tarfile.GNU_FORMAT) as tf:
        for path in sorted(staging.rglob("*")):
            rel = path.relative_to(staging.parent)
            info = tf.gettarinfo(str(path), arcname=rel.as_posix())
            info.uid = 0
            info.gid = 0
            info.uname = ""
            info.gname = ""
            if info.isreg():
                with path.open("rb") as f:
                    tf.addfile(info, f)
            else:
                tf.addfile(info)


def _write_zip(staging: Path, out_path: Path) -> None:
    with zipfile.ZipFile(out_path, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=6) as zf:
        for path in sorted(staging.rglob("*")):
            if not path.is_file():
                continue
            rel = path.relative_to(staging.parent).as_posix()
            zf.write(path, arcname=rel)


def package_target(
    *,
    version: str,
    target: str,
    meow_bin: Path,
    cli_bin: Path,
    desktop_bin: Path,
    meow_license: Path,
    repo_root: Path,
    outdir: Path,
    source_sha: str,
    meow_commit: str,
    native_smoke: bool,
    wintun_dir: Path | None = None,
    geo_dir: Path | None = None,
    headless_only: bool = False,
    name_style: str = "legacy",
    windows_launcher_toolchain: str | None = None,
) -> dict[str, object]:
    if not VERSION_RE.match(version):
        raise ValueError(f"invalid version: {version!r}")
    if target not in TARGETS:
        raise ValueError(f"unsupported target: {target}")
    if meow_commit != PINNED_MEOW_COMMIT:
        raise ValueError(f"meow commit mismatch: got {meow_commit}, expected {PINNED_MEOW_COMMIT}")

    spec = TARGETS[target]
    label = str(spec["label"])
    ext = str(spec["ext"])
    if headless_only and spec["os"] != "linux":
        raise ValueError("headless-only portable release is Linux-only")
    if windows_launcher_toolchain is not None and spec["os"] != "windows":
        raise ValueError("launcher toolchain is Windows-only")
    stem = asset_stem(version, spec, name_style)

    meow_info = verify_binary(meow_bin, target)
    cli_info = verify_binary(cli_bin, target)
    desktop_info = verify_binary(desktop_bin, target)

    for required in (repo_root / "LICENSE", repo_root / "NOTICE", meow_license):
        if not required.is_file():
            raise ValueError(f"required license file missing: {required}")

    outdir.mkdir(parents=True, exist_ok=True)
    artifacts: list[dict[str, object]] = []

    with tempfile.TemporaryDirectory() as tmp:
        staging = Path(tmp) / stem
        staging.mkdir(parents=True, exist_ok=False)

        core_dst = staging / f"lxseek{ext}"
        cli_dst = staging / f"lxseek-cli{ext}"
        desktop_dst = staging / f"lxseek-desktop{ext}"
        shutil.copyfile(meow_bin, core_dst)
        shutil.copyfile(cli_bin, cli_dst)
        shutil.copyfile(desktop_bin, desktop_dst)
        mode = 0o755 if not ext else 0o644
        core_dst.chmod(mode)
        cli_dst.chmod(mode)
        desktop_dst.chmod(mode)

        shutil.copyfile(repo_root / "LICENSE", staging / "LICENSE")
        shutil.copyfile(repo_root / "NOTICE", staging / "NOTICE")
        shutil.copyfile(meow_license, staging / "MEOW-LICENSE")

        if spec["os"] == "linux":
            (staging / "lxseek-desktop.service").write_text(
                "[Unit]\n"
                "Description=LanXing Network (lxseek) Local Proxy Service\n"
                "After=network-online.target\n"
                "Wants=network-online.target\n"
                "StartLimitIntervalSec=60\n"
                "StartLimitBurst=3\n\n"
                "[Service]\n"
                "Type=simple\n"
                "# Reference only. Use Settings for explicit user-service registration; never install as root.\n"
                "ExecStart=/path/to/lxseek-desktop --service\n"
                "Restart=on-failure\n"
                "RestartSec=3\n"
                "KillSignal=SIGTERM\n"
                "TimeoutStopSec=10\n\n"
                "[Install]\n"
                "WantedBy=default.target\n",
                encoding="utf-8",
                newline="\n",
            )
        if spec["os"] == "linux" and not headless_only:
            (staging / "lxseek-desktop.desktop").write_text(
                "[Desktop Entry]\n"
                "Type=Application\n"
                "Name=蓝星网络\n"
                "Comment=LanXing Network Rust Desktop Proxy\n"
                "Exec=lxseek-desktop\n"
                "Terminal=false\n"
                "Categories=Network;\n",
                encoding="utf-8",
                newline="\n",
            )

        wintun_meta: dict[str, object] | None = None
        if spec["os"] == "windows":
            if wintun_dir is None:
                raise ValueError("--wintun-dir is required for Windows targets")
            dll_src = wintun_dir / "wintun.dll"
            if not dll_src.is_file():
                raise ValueError(f"wintun.dll missing in {wintun_dir}")
            shutil.copyfile(dll_src, staging / "wintun.dll")
            wintun_meta = verify_binary(staging / "wintun.dll", target)
            lic_src = wintun_dir / "LICENSE.txt"
            if not lic_src.is_file() or lic_src.stat().st_size == 0:
                raise ValueError("official Wintun license missing or empty")
            shutil.copyfile(lic_src, staging / "LICENSE.wintun.txt")

        if geo_dir is None:
            raise ValueError("--geo-dir is required for runnable desktop packages")
        geo_meta: dict[str, dict[str, object]] | None = None
        if geo_dir is not None:
            mmdb_src = next(
                (p for p in (geo_dir / "Country.mmdb", geo_dir / "country.mmdb") if p.is_file()),
                None,
            )
            geosite_src = geo_dir / "geosite.dat"
            if mmdb_src is None or mmdb_src.stat().st_size == 0:
                raise ValueError(f"missing or empty Country.mmdb/country.mmdb in {geo_dir}")
            if not geosite_src.is_file() or geosite_src.stat().st_size == 0:
                raise ValueError(f"missing or empty geosite.dat in {geo_dir}")
            geo_meta = {}
            for dst_name, src in (("Country.mmdb", mmdb_src), ("geosite.dat", geosite_src)):
                dst = staging / dst_name
                shutil.copyfile(src, dst)
                dst.chmod(0o644)
                geo_meta[dst_name] = {
                    "bytes": dst.stat().st_size,
                    "sha256": sha256_file(dst),
                }

        (staging / "README.txt").write_text(
            _readme_text(version, target, label, ext, native_smoke, geo_bundled=geo_meta is not None,
                         headless_only=headless_only, windows_launcher=windows_launcher_toolchain is not None),
            encoding="utf-8",
            newline="\n",
        )

        manifest = {
            "product": "lxseek-rust-desktop-preview",
            "version": f"desktop-v{version}",
            "source_sha": source_sha,
            "meow_commit": meow_commit,
            "target": target,
            "label": label,
            "os": spec["os"],
            "arch": spec["arch"],
            "native_smoke_executed": native_smoke,
            "desktop_gui": not headless_only,
            "headless_only": headless_only,
            "web_ui_mode": "loopback-browser" if headless_only else "embedded-webview",
            "web_ui_storage": "embedded",
            "gui_installer": False,
            "os_code_signed": False,
            "core_binary": {**meow_info, "packaged_name": core_dst.name},
            "cli_binary": {**cli_info, "packaged_name": cli_dst.name},
            "desktop_binary": {**desktop_info, "packaged_name": desktop_dst.name},
        }
        if wintun_meta is not None:
            manifest["wintun_dll"] = wintun_meta
        if geo_meta is not None:
            manifest["geo_files"] = geo_meta
        # Recheck every packaged regular payload at consolidation, not only
        # executable headers. The manifest and outer checksum still require
        # trusted same-source build/release provenance; this is not a signer.
        payloads = {}
        for file in sorted(staging.rglob("*")):
            if file.is_file():
                rel = file.relative_to(staging).as_posix()
                payloads[rel] = {"bytes": file.stat().st_size, "sha256": sha256_file(file)}
        manifest["payloads"] = payloads
        # BUILD-MANIFEST is deliberately not embedded in the launcher: it records
        # the launcher's digest after compiling the exact same runtime payload.
        if windows_launcher_toolchain is not None:
            exe_path = outdir / f"{stem}.exe"
            build_windows_launcher(repo_root, staging, target, windows_launcher_toolchain, exe_path, native_smoke)
            manifest["standalone_launcher"] = {
                **verify_windows_launcher(exe_path, target),
                "kind": "one-click-launcher-v1", "source_sha": source_sha,
                "runtime_bundle_sha256": launcher_bundle_digest(payloads),
            }
            if manifest["standalone_launcher"]["sha256"] == meow_info["sha256"]:
                raise ValueError("standalone launcher unexpectedly matches the CLI core")
        (staging / "BUILD-MANIFEST.json").write_text(
            json.dumps(manifest, indent=2, sort_keys=True) + "\n",
            encoding="utf-8",
            newline="\n",
        )

        if spec["archive"] == "zip":
            archive_path = outdir / f"{stem}.zip"
            _write_zip(staging, archive_path)
            sidecar = write_sha256_sidecar(archive_path)
            artifacts.append(
                {
                    "name": archive_path.name,
                    "bytes": archive_path.stat().st_size,
                    "sha256": sha256_file(archive_path),
                    "sidecar": sidecar.name,
                    "target": target,
                    "label": label,
                    "kind": "bundle",
                    "native_smoke_executed": native_smoke,
                }
            )
            exe_path = outdir / f"{stem}.exe"
            if windows_launcher_toolchain is None:
                shutil.copyfile(meow_bin, exe_path)
            exe_sidecar = write_sha256_sidecar(exe_path)
            artifacts.append(
                {
                    "name": exe_path.name,
                    "bytes": exe_path.stat().st_size,
                    "sha256": sha256_file(exe_path),
                    "sidecar": exe_sidecar.name,
                    "target": target,
                    "label": label,
                    "kind": "windows-launcher" if windows_launcher_toolchain is not None else "standalone-exe",
                    "native_smoke_executed": native_smoke,
                }
            )
        else:
            archive_path = outdir / f"{stem}.tar.gz"
            _write_tar_gz(staging, stem, archive_path)
            sidecar = write_sha256_sidecar(archive_path)
            artifacts.append(
                {
                    "name": archive_path.name,
                    "bytes": archive_path.stat().st_size,
                    "sha256": sha256_file(archive_path),
                    "sidecar": sidecar.name,
                    "target": target,
                    "label": label,
                    "kind": "bundle",
                    "native_smoke_executed": native_smoke,
                }
            )

    return {"target": target, "label": label, "artifacts": artifacts}


MAX_ARCHIVE_MEMBERS = 4096
MAX_ARCHIVE_BYTES = 1 << 30
MAX_PAYLOAD_BYTES = 128 << 20


def checked_archive_inventory(archive, stem: str, is_zip: bool) -> dict[str, object]:
    """Inspect member metadata without extracting arbitrary archive paths."""
    members = archive.infolist() if is_zip else archive
    index = {}
    aliases = set()
    canonical_paths = {}
    total_bytes = 0
    for info in members:
        if len(index) >= MAX_ARCHIVE_MEMBERS:
            raise ValueError("invalid archive member count")
        raw = info.filename if is_zip else info.name
        directory = info.is_dir() if is_zip else info.isdir()
        name = raw[:-1] if directory and raw.endswith("/") else raw
        parts = name.split("/")
        # Constrain all platforms to portable names, including case-insensitive
        # extraction (Windows/macOS) and Windows aliases/alternate streams.
        if (len(name) > 512 or len(parts) < 2 or parts[0] != stem
                or any(not p or p in (".", "..") or p.rstrip(" .") != p
                       or any(ord(c) < 32 or c in '\\:*?"<>|' for c in p)
                       or p.split(".")[0].upper() in {"CON", "PRN", "AUX", "NUL",
                            *(f"COM{i}" for i in range(1, 10)), *(f"LPT{i}" for i in range(1, 10))}
                       for p in parts)):
            raise ValueError(f"unsafe archive member path: {raw}")
        alias = unicodedata.normalize("NFC", name).casefold()
        if name in index or alias in aliases:
            raise ValueError(f"ambiguous archive member: {raw}")
        for length in range(1, len(parts) + 1):
            prefix = "/".join(parts[:length])
            canonical = unicodedata.normalize("NFC", prefix).casefold()
            if canonical_paths.setdefault(canonical, prefix) != prefix:
                raise ValueError("archive case-alias parent collision")
        if is_zip:
            kind = stat.S_IFMT(info.external_attr >> 16)
            regular = (not directory and kind in (0, stat.S_IFREG))
            safe_dir = directory and kind in (0, stat.S_IFDIR)
            size = info.file_size
        else:
            regular = info.isfile()
            safe_dir = directory
            size = info.size
        if not regular and not safe_dir:
            raise ValueError(f"unsafe archive member type: {raw}")
        if safe_dir and size != 0 or regular and not 0 <= size <= MAX_PAYLOAD_BYTES:
            raise ValueError(f"invalid archive member size: {raw}")
        total_bytes += size
        if total_bytes > MAX_ARCHIVE_BYTES:
            raise ValueError("archive exceeds uncompressed size limit")
        index[name] = info
        aliases.add(alias)
    if not index:
        raise ValueError("invalid archive member count")
    for name, info in index.items():
        for i in range(2, len(name.split("/"))):
            ancestor = "/".join(name.split("/")[:i])
            if ancestor in index:
                parent = index[ancestor]
                if not (parent.is_dir() if is_zip else parent.isdir()):
                    raise ValueError("archive file/directory collision")
            elif unicodedata.normalize("NFC", ancestor).casefold() in aliases:
                raise ValueError("archive case-alias parent collision")
    return index


def verify_packaged_manifest(path: Path, version: str, source_sha: str, name_style: str = "legacy") -> dict[str, object]:
    """Bind the archive to the release source and recheck its embedded binaries.

    All reads are from exact bounded members; no archive paths are extracted
    into the filesystem. A matching outer sidecar alone does not establish
    that a reused build artifact belongs to this release.
    """
    stem = path.name.removesuffix(".tar.gz").removesuffix(".zip")
    target, spec = next(((t, s) for t, s in TARGETS.items()
                         if path.name == f"{asset_stem(version, s, name_style)}.{s['archive']}"),
                        (None, None))
    if target is None or spec is None:
        raise ValueError(f"unexpected archive label: {path.name}")
    label = str(spec["label"])
    ext = str(spec["ext"])
    manifest_name = f"{stem}/BUILD-MANIFEST.json"
    is_zip = path.name.endswith(".zip")
    with (zipfile.ZipFile(path, "r") if is_zip else tarfile.open(path, "r:gz")) as archive:
        index = checked_archive_inventory(archive, stem, is_zip)
        if [n for n in index if n.endswith("/BUILD-MANIFEST.json")] != [manifest_name]:
            raise ValueError(f"missing or ambiguous manifest: {path.name}")

        def member(name: str, limit: int):
            info = index.get(f"{stem}/{name}")
            if info is None:
                raise ValueError(f"missing archive member {name}: {path.name}")
            size = info.file_size if is_zip else info.size
            regular = (not info.is_dir() and not stat.S_ISLNK(info.external_attr >> 16)) if is_zip else info.isfile()
            if not regular or not 0 < size <= limit:
                raise ValueError(f"invalid archive member {name}: {path.name}")
            stream = archive.open(info) if is_zip else archive.extractfile(info)
            if stream is None:
                raise ValueError(f"unreadable archive member {name}: {path.name}")
            return stream, size

        stream, size = member("BUILD-MANIFEST.json", 1024 * 1024)
        with stream:
            raw = stream.read(size + 1)
        if len(raw) != size:
            raise ValueError(f"manifest size mismatch: {path.name}")
        m = json.loads(raw.decode("utf-8"))
        expected = {
            "product": "lxseek-rust-desktop-preview", "version": f"desktop-v{version}",
            "source_sha": source_sha, "meow_commit": PINNED_MEOW_COMMIT,
            "target": target, "label": label, "os": spec["os"], "arch": spec["arch"],
        }
        if (not isinstance(m, dict) or any(m.get(key) != value for key, value in expected.items())
                or type(m.get("native_smoke_executed")) is not bool
                or type(m.get("headless_only")) is not bool
                or m.get("desktop_gui") is not (not m["headless_only"])
                or m.get("web_ui_mode") != ("loopback-browser" if m["headless_only"] else "embedded-webview")
                or (m["headless_only"] and spec["os"] != "linux")
                or m.get("gui_installer") is not False or m.get("os_code_signed") is not False):
            raise ValueError(f"manifest release identity mismatch: {path.name}")

        if not is_zip and "standalone_launcher" in m:
            raise ValueError("unexpected standalone launcher on non-Windows bundle")
        regular_names = {
            name.removeprefix(f"{stem}/") for name, info in index.items()
            if not (info.is_dir() if is_zip else info.isdir()) and name != manifest_name
        }
        required = {f"lxseek{ext}", f"lxseek-cli{ext}", f"lxseek-desktop{ext}",
                    "LICENSE", "NOTICE", "MEOW-LICENSE", "README.txt",
                    "Country.mmdb", "geosite.dat"}
        if spec["os"] == "windows":
            required |= {"wintun.dll", "LICENSE.wintun.txt"}
        if spec["os"] == "linux":
            required.add("lxseek-desktop.service")
            if not m["headless_only"]:
                required.add("lxseek-desktop.desktop")
        # Historical manifests omitted the storage marker and contained the
        # standalone prototype UI. Continue to verify every historical payload
        # rather than silently treating a legacy archive as embedded-only.
        if "web_ui_storage" not in m:
            required.add("web-ui/index.html")
            valid_inventory = required <= regular_names and all(
                n in required or n.startswith("web-ui/") for n in regular_names
            )
        elif m["web_ui_storage"] == "embedded":
            valid_inventory = regular_names == required and not any(
                n == f"{stem}/web-ui" or n.startswith(f"{stem}/web-ui/") for n in index
            )
        else:
            raise ValueError(f"unknown Web UI storage mode: {path.name}")
        if not valid_inventory:
            raise ValueError(f"missing or unexpected packaged payload: {path.name}")
        receipt_index = m.get("payloads")
        if not isinstance(receipt_index, dict) or set(receipt_index) != regular_names:
            raise ValueError(f"archive payload inventory mismatch: {path.name}")

        with tempfile.TemporaryDirectory(prefix="lxseek-verify-archive-") as d:
            for field, binary in (("core_binary", f"lxseek{ext}"),
                                  ("cli_binary", f"lxseek-cli{ext}"),
                                  ("desktop_binary", f"lxseek-desktop{ext}")):
                receipt = m.get(field)
                if not isinstance(receipt, dict) or receipt.get("packaged_name") != binary:
                    raise ValueError(f"manifest binary identity mismatch: {path.name}")
                stream, size = member(binary, MAX_PAYLOAD_BYTES)
                if not is_zip and index[f"{stem}/{binary}"].mode & 0o111 != 0o111:
                    stream.close()
                    raise ValueError(f"archive binary lacks executable mode: {binary}")
                local = Path(d) / binary
                with stream, local.open("xb") as out:
                    remaining = size
                    while remaining:
                        chunk = stream.read(min(remaining, 1024 * 1024))
                        if not chunk:
                            raise ValueError(f"truncated archive binary: {path.name}")
                        out.write(chunk)
                        remaining -= len(chunk)
                    if stream.read(1):
                        raise ValueError(f"oversized archive binary: {path.name}")
                verified = verify_binary(local, target)
                # The producer's original input name can differ from packaged_name.
                if any(receipt.get(key) != value for key, value in verified.items() if key != "name"):
                    raise ValueError(f"archive binary receipt mismatch: {path.name}")
                if is_zip and field == "core_binary":
                    exe = path.with_suffix(".exe")
                    if "standalone_launcher" in m:
                        actual = {**verify_windows_launcher(exe, target),
                                  "kind": "one-click-launcher-v1", "source_sha": source_sha,
                                  "runtime_bundle_sha256": launcher_bundle_digest(receipt_index)}
                        if (m["standalone_launcher"] != actual or actual["sha256"] == verified["sha256"]):
                            raise ValueError(f"standalone launcher receipt mismatch: {path.name}")
                    elif (not exe.is_file() or exe.stat().st_size != verified["bytes"]
                          or sha256_file(exe) != verified["sha256"]):
                        raise ValueError(f"standalone executable differs from archived core: {path.name}")
            # Driver must be the right native architecture, not merely present.
            if spec["os"] == "windows":
                stream, _ = member("wintun.dll", 16 << 20)
                local = Path(d) / "wintun.dll"
                with stream, local.open("xb") as out:
                    shutil.copyfileobj(stream, out, length=1024 * 1024)
                driver = verify_binary(local, target)
                if m.get("wintun_dll") != driver:
                    raise ValueError(f"archive Wintun receipt mismatch: {path.name}")
            elif "wintun_dll" in m:
                raise ValueError(f"unexpected Wintun receipt on non-Windows package: {path.name}")

        # Verify bytes of all remaining runtime data and required licenses;
        # never use archive extraction APIs that interpret paths.
        geo = m.get("geo_files")
        if not isinstance(geo, dict) or set(geo) != {"Country.mmdb", "geosite.dat"}:
            raise ValueError(f"missing Geo receipt: {path.name}")
        for name in sorted(regular_names):
            info = index[f"{stem}/{name}"]
            limit = MAX_PAYLOAD_BYTES
            size = info.file_size if is_zip else info.size
            if size == 0 and name.startswith("web-ui/"):
                stream = archive.open(info) if is_zip else archive.extractfile(info)
            else:
                stream, size = member(name, limit)
            if stream is None:
                raise ValueError(f"unreadable payload: {name}")
            digest = hashlib.sha256()
            consumed = 0
            with stream:
                while chunk := stream.read(1024 * 1024):
                    consumed += len(chunk)
                    if consumed > size:
                        raise ValueError(f"oversized payload: {name}")
                    digest.update(chunk)
            actual = {"bytes": consumed, "sha256": digest.hexdigest()}
            if consumed != size or receipt_index[name] != actual:
                raise ValueError(f"archive payload receipt mismatch: {name}")
            if name in geo and geo[name] != actual:
                raise ValueError(f"archive Geo receipt mismatch: {name}")
    return m


def consolidate_dist(
    *,
    dist: Path,
    version: str,
    out_sums: Path,
    out_notes: Path,
    source_sha: str,
    name_style: str = "legacy",
) -> dict[str, object]:
    expected = expected_asset_names(version, name_style)
    actual_files = {p.name: p for p in dist.iterdir() if p.is_file()}
    missing = [name for name in expected if name not in actual_files]
    extra = sorted(name for name in actual_files if name not in set(expected))
    if missing:
        raise ValueError(f"missing expected assets: {missing}")
    if extra:
        raise ValueError(f"unexpected extra assets in dist: {extra}")

    payloads = [name for name in expected if not name.endswith(".sha256")]
    sum_lines: list[str] = []
    rows: list[tuple[str, str, int, str, str]] = []

    for name in sorted(payloads):
        path = actual_files[name]
        sidecar = actual_files[f"{name}.sha256"]
        expected_digest = parse_sidecar(sidecar, name)
        actual_digest = sha256_file(path)
        if actual_digest != expected_digest:
            raise ValueError(
                f"checksum mismatch for {name}: sidecar={expected_digest}, actual={actual_digest}"
            )
        sum_lines.append(f"{actual_digest}  {name}")

        smoke = "未知"
        platform_label = next(str(spec["label"]) for spec in TARGETS.values()
            if name in [f"{asset_stem(version, spec, name_style)}.{spec['archive']}",
                        f"{asset_stem(version, spec, name_style)}.exe"] )
        if name.endswith((".zip", ".tar.gz")):
            m = verify_packaged_manifest(path, version, source_sha, name_style)
            smoke = "原生冒烟通过" if m["native_smoke_executed"] else "交叉编译（未实机运行）"
            smoke += "；无桌面浏览器管理" if m["headless_only"] else "；内嵌桌面 Shell（未做真机 GUI 验收）"
        elif name.endswith(".exe"):
            # .exe sorts before .zip; read its manifest independently.
            m = verify_packaged_manifest(path.with_suffix(".zip"), version, source_sha, name_style)
            smoke = "双击打开管理界面" if "standalone_launcher" in m else "命令行核心（非桌面启动器）"

        rows.append((platform_label, name, path.stat().st_size, actual_digest, smoke))

    out_sums.parent.mkdir(parents=True, exist_ok=True)
    out_sums.write_text("\n".join(sum_lines) + "\n", encoding="utf-8", newline="\n")

    table_lines = [
        f"## 蓝星网络 多平台 Rust 桌面服务与界面预览版 (`desktop-v{version}`)",
        "",
        f"- **源码提交**：`{source_sha}`",
        f"- **固定上游引擎**：`meow-rs` `v0.34.1` (`{PINNED_MEOW_COMMIT}`)",
        "- **渠道隔离**：本预发布版为独立 `desktop-v*` 渠道，**不会**替换 Android `Latest` 或任何已有正式版本。",
        "- **Windows 说明**：便携 `.zip` 解压后双击 **`lxseek-desktop.exe`** 即可启动本地服务、系统托盘与桌面界面（内含 `lxseek.exe`、`lxseek-cli.exe`、固定官方归档 SHA-256 来源的 `wintun.dll` 0.14.1（本打包器核对字节和架构，未重新验 Authenticode）、离线 `Country.mmdb` + `geosite.dat` 与静态资源）；独立 EXE 类型见下方表格（新版一键启动器，旧版命令行核心）。",
        "- **macOS / Linux 说明**：`.tar.gz` 内含 `lxseek-desktop`（本地服务与统一 Web 界面；各包是否带内嵌桌面 Shell 以清单和验证表为准）、`lxseek`、`lxseek-cli`、离线 `Country.mmdb` + `geosite.dat`、内置 Web UI 与许可证（旧包可含独立 web-ui 目录）。管理地址仅回环，凭据写入私有 `runtime.json`，不打印至终端。",
        "- **桌面体验更新**：新增「连接」标签页（实时速率、累计流量、单条/全部断开）、并发延迟测速与按延迟排序、订阅链接刷新与本地 YAML 文件导入/拖放、按需出口 IP 检测、用户级启动注册与自动启动核心开关、托盘动态状态提示。不表示 Windows/macOS 机器级开机服务已实现。",
        "- **重要边界声明**：当前为绿色便携预览包（无 MSI/NSIS/DMG 安装器，macOS 尚无签名 .app bundle）；未经过 Windows 代码签名、macOS 公证或桌面真机 GUI/TUN 验收。Linux 用户服务注册须显式确认，不自动提权。交叉编译架构已在表格中如实标注。",
        "",
        "| 平台 | 文件 | 大小 (B) | SHA-256 前 12 位 | 验证状态 |",
        "| --- | --- | ---: | --- | --- |",
    ]
    for label, name, size, digest, smoke in rows:
        table_lines.append(f"| `{label}` | `{name}` | {size:,} | `{digest[:12]}` | {smoke} |")
    table_lines.extend(
        [
            "",
            "完整校验和见本页附件 `SHA256SUMS.txt` 及各文件同名 `.sha256`。",
            "",
        ]
    )
    out_notes.parent.mkdir(parents=True, exist_ok=True)
    out_notes.write_text("\n".join(table_lines), encoding="utf-8", newline="\n")

    return {"files": len(payloads), "sha256sums": str(out_sums), "notes": str(out_notes)}


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="cmd", required=True)

    p_verify = sub.add_parser("verify-binary")
    p_verify.add_argument("--path", type=Path, required=True)
    p_verify.add_argument("--target", required=True)

    p_tag = sub.add_parser("validate-release-tag")
    p_tag.add_argument("--tag", required=True)
    p_tag.add_argument("--repo-root", type=Path, help="also verify current product version and Cargo lock")

    p_pkg = sub.add_parser("package")
    p_pkg.add_argument("--version", required=True)
    p_pkg.add_argument("--target", required=True)
    p_pkg.add_argument("--meow-bin", type=Path, required=True)
    p_pkg.add_argument("--cli-bin", type=Path, required=True)
    p_pkg.add_argument("--desktop-bin", type=Path, required=True)
    p_pkg.add_argument("--meow-license", type=Path, required=True)
    p_pkg.add_argument("--repo-root", type=Path, required=True)
    p_pkg.add_argument("--outdir", type=Path, required=True)
    p_pkg.add_argument("--source-sha", required=True)
    p_pkg.add_argument("--meow-commit", required=True)
    p_pkg.add_argument("--native-smoke", required=True)
    p_pkg.add_argument("--wintun-dir", type=Path)
    p_pkg.add_argument("--geo-dir", type=Path)
    p_pkg.add_argument("--headless-only", action="store_true")
    p_pkg.add_argument("--windows-launcher-toolchain", help="build same-source one-click Windows launcher")
    p_pkg.add_argument("--name-style", choices=("legacy", "short"), default="legacy")

    p_cons = sub.add_parser("consolidate")
    p_cons.add_argument("--dist", type=Path, required=True)
    p_cons.add_argument("--version", required=True)
    p_cons.add_argument("--out-sums", type=Path, required=True)
    p_cons.add_argument("--out-notes", type=Path, required=True)
    p_cons.add_argument("--source-sha", required=True)
    p_cons.add_argument("--name-style", choices=("legacy", "short"), default="legacy")

    args = parser.parse_args(argv)
    if args.cmd == "verify-binary":
        print(json.dumps(verify_binary(args.path, args.target), indent=2, sort_keys=True))
    elif args.cmd == "validate-release-tag":
        if args.repo_root is None:
            print(validate_release_tag(args.tag))
        else:
            desktop = args.repo_root / "platform/rust-desktop-app"
            print(validate_product_versions(args.tag,
                (args.repo_root / "build.gradle.kts").read_text(encoding="utf-8"),
                (desktop / "Cargo.toml").read_text(encoding="utf-8"),
                (desktop / "Cargo.lock").read_text(encoding="utf-8")))
    elif args.cmd == "package":
        res = package_target(
            version=args.version,
            target=args.target,
            meow_bin=args.meow_bin,
            cli_bin=args.cli_bin,
            desktop_bin=args.desktop_bin,
            meow_license=args.meow_license,
            repo_root=args.repo_root,
            outdir=args.outdir,
            source_sha=args.source_sha,
            meow_commit=args.meow_commit,
            native_smoke=parse_bool(args.native_smoke),
            wintun_dir=args.wintun_dir,
            geo_dir=args.geo_dir,
            headless_only=args.headless_only,
            name_style=args.name_style,
            windows_launcher_toolchain=args.windows_launcher_toolchain,
        )
        print(json.dumps(res, indent=2, sort_keys=True))
    elif args.cmd == "consolidate":
        res = consolidate_dist(
            dist=args.dist,
            version=args.version,
            out_sums=args.out_sums,
            out_notes=args.out_notes,
            source_sha=args.source_sha,
            name_style=args.name_style,
        )
        print(json.dumps(res, indent=2, sort_keys=True))
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (OSError, ValueError, zipfile.BadZipFile, tarfile.TarError) as exc:
        print(f"error: {exc}", file=sys.stderr)
        raise SystemExit(1)
