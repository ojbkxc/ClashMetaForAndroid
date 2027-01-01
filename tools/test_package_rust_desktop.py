#!/usr/bin/env python3
"""Unit tests for tools/package_rust_desktop.py."""

from __future__ import annotations

import hashlib
import json
from pathlib import Path
import struct
import tarfile
import tempfile
import unittest
import zipfile

from package_rust_desktop import (
    PINNED_MEOW_COMMIT,
    TARGETS,
    consolidate_dist,
    expected_asset_names,
    package_target,
    validate_release_tag,
    verify_binary,
    write_sha256_sidecar,
)


def make_pe(machine: int) -> bytes:
    buf = bytearray(128)
    buf[0:2] = b"MZ"
    struct.pack_into("<I", buf, 0x3C, 0x40)
    buf[0x40:0x44] = b"PE\x00\x00"
    struct.pack_into("<H", buf, 0x44, machine)
    return bytes(buf)


def make_elf64(e_machine: int, ei_class: int = 2, ei_data: int = 1) -> bytes:
    buf = bytearray(128)
    buf[0:4] = b"\x7fELF"
    buf[4] = ei_class
    buf[5] = ei_data
    struct.pack_into("<H", buf, 18, e_machine)
    return bytes(buf)


def make_macho64(cputype: int, magic: int = 0xFEEDFACF) -> bytes:
    buf = bytearray(128)
    struct.pack_into("<II", buf, 0, magic, cputype)
    return bytes(buf)


def make_fake_binary(target: str) -> bytes:
    spec = TARGETS[target]
    if spec["format"] == "pe":
        return make_pe(int(spec["machine"]))
    if spec["format"] == "elf64":
        return make_elf64(int(spec["e_machine"]))
    return make_macho64(int(spec["cputype"]))


def make_repo_skeleton(root: Path) -> Path:
    root.mkdir(parents=True, exist_ok=True)
    (root / "LICENSE").write_text("GPL-3.0\n", encoding="utf-8")
    (root / "NOTICE").write_text("Notices\n", encoding="utf-8")
    web = root / "platform" / "web-ui"
    (web / "tests").mkdir(parents=True)
    (web / "index.html").write_text("<!doctype html>\n", encoding="utf-8")
    (web / "tests" / "skip.test.mjs").write_text("// should not be shipped\n", encoding="utf-8")
    meow_lic = root / "MEOW-LICENSE"
    meow_lic.write_text("MIT\n", encoding="utf-8")
    return meow_lic


class PackageRustDesktopTest(unittest.TestCase):
    def test_verify_binary_accepts_exact_headers_for_all_six_targets(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            for target in TARGETS:
                p = Path(tmp) / f"bin-{target}"
                p.write_bytes(make_fake_binary(target))
                info = verify_binary(p, target)
                self.assertEqual(info["target"], target)
                self.assertEqual(info["bytes"], 128)

    def test_verify_binary_rejects_wrong_arch_and_corrupt_headers(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            pe_x64 = root / "x64.exe"
            pe_x64.write_bytes(make_pe(0x8664))
            with self.assertRaises(ValueError):
                verify_binary(pe_x64, "aarch64-pc-windows-msvc")
            with self.assertRaises(ValueError):
                verify_binary(pe_x64, "x86_64-unknown-linux-gnu")

            elf_be = root / "be.elf"
            elf_be.write_bytes(make_elf64(62, ei_data=2))
            with self.assertRaises(ValueError):
                verify_binary(elf_be, "x86_64-unknown-linux-gnu")

            elf_32 = root / "32.elf"
            elf_32.write_bytes(make_elf64(62, ei_class=1))
            with self.assertRaises(ValueError):
                verify_binary(elf_32, "x86_64-unknown-linux-gnu")

            macho_arm = root / "arm.macho"
            macho_arm.write_bytes(make_macho64(0x0100000C))
            with self.assertRaises(ValueError):
                verify_binary(macho_arm, "x86_64-apple-darwin")

            tiny = root / "tiny"
            tiny.write_bytes(b"MZ")
            with self.assertRaises(ValueError):
                verify_binary(tiny, "x86_64-pc-windows-msvc")

            bad_pe = root / "bad.exe"
            raw = bytearray(128)
            raw[0:2] = b"MZ"
            struct.pack_into("<I", raw, 0x3C, 0x40)
            raw[0x40:0x44] = b"NOPE"
            bad_pe.write_bytes(raw)
            with self.assertRaises(ValueError):
                verify_binary(bad_pe, "x86_64-pc-windows-msvc")

    def test_validate_release_tag_blocks_android_tags(self) -> None:
        self.assertEqual(validate_release_tag("desktop-v2.0.4"), "desktop-v2.0.4")
        for bad in ("v2.0.3", "v2.0.4", "desktop-v2.0", "desktop-2.0.4", "desktop-v2.0.4-rc1", ""):
            with self.assertRaises(ValueError):
                validate_release_tag(bad)

    def test_package_all_six_targets_and_consolidate(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo = root / "repo"
            meow_lic = make_repo_skeleton(repo)
            geo_dir = root / "geo"
            geo_dir.mkdir()
            (geo_dir / "country.mmdb").write_bytes(b"fake-mmdb-data")
            (geo_dir / "geosite.dat").write_bytes(b"fake-geosite-data")
            dist = root / "dist"

            for target, spec in TARGETS.items():
                bins = root / f"bins-{target}"
                bins.mkdir()
                ext = str(spec["ext"])
                meow_bin = bins / f"meow{ext}"
                cli_bin = bins / f"meow-cli{ext}"
                desktop_bin = bins / f"lxseek-desktop{ext}"
                meow_bin.write_bytes(make_fake_binary(target))
                cli_bin.write_bytes(make_fake_binary(target))
                desktop_bin.write_bytes(make_fake_binary(target))
                wintun_dir = None
                if spec["os"] == "windows":
                    wintun_dir = bins / "wintun"
                    wintun_dir.mkdir()
                    (wintun_dir / "wintun.dll").write_bytes(make_fake_binary(target))
                    (wintun_dir / "LICENSE.txt").write_text("Wintun License\n", encoding="utf-8")

                native = spec["label"] in {"linux-amd64", "linux-arm64", "windows-amd64", "macos-amd64"}
                package_target(
                    version="2.0.4",
                    target=target,
                    meow_bin=meow_bin,
                    cli_bin=cli_bin,
                    desktop_bin=desktop_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=dist,
                    source_sha="a" * 40,
                    meow_commit=PINNED_MEOW_COMMIT,
                    native_smoke=native,
                    wintun_dir=wintun_dir,
                    geo_dir=geo_dir,
                    headless_only=spec["os"] == "linux",
                )

            self.assertEqual(sorted(p.name for p in dist.iterdir()), expected_asset_names("2.0.4"))

            # Verify Windows zip and standalone exe
            win_zip = dist / "lxseek-rust-v2.0.4-windows-amd64.zip"
            win_exe = dist / "lxseek-rust-v2.0.4-windows-amd64.exe"
            with zipfile.ZipFile(win_zip) as zf:
                names = set(zf.namelist())
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/lxseek.exe", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/lxseek-cli.exe", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/lxseek-desktop.exe", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/wintun.dll", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/LICENSE.wintun.txt", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/Country.mmdb", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/geosite.dat", names)
                self.assertIn("lxseek-rust-v2.0.4-windows-amd64/web-ui/index.html", names)
                self.assertFalse(any("/tests/" in n for n in names))
                manifest = json.loads(
                    zf.read("lxseek-rust-v2.0.4-windows-amd64/BUILD-MANIFEST.json").decode("utf-8")
                )
                self.assertTrue(manifest["desktop_gui"])
                self.assertFalse(manifest["headless_only"])
                self.assertEqual(manifest["web_ui_mode"], "embedded-webview")
                self.assertEqual(manifest["desktop_binary"]["packaged_name"], "lxseek-desktop.exe")
                self.assertEqual(
                    manifest["geo_files"]["Country.mmdb"]["bytes"], len(b"fake-mmdb-data")
                )
                self.assertEqual(
                    manifest["geo_files"]["geosite.dat"]["bytes"], len(b"fake-geosite-data")
                )
                self.assertEqual(
                    zf.read("lxseek-rust-v2.0.4-windows-amd64/lxseek.exe"),
                    win_exe.read_bytes(),
                )

            # Verify Linux tar.gz excludes web-ui/tests and includes geo files + manifest
            linux_tar = dist / "lxseek-rust-v2.0.4-linux-amd64.tar.gz"
            with tarfile.open(linux_tar, "r:gz") as tf:
                names = set(tf.getnames())
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/lxseek", names)
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/lxseek-cli", names)
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/lxseek-desktop", names)
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/lxseek-desktop.service", names)
                self.assertNotIn("lxseek-rust-v2.0.4-linux-amd64/lxseek-desktop.desktop", names)
                manifest_member = tf.extractfile("lxseek-rust-v2.0.4-linux-amd64/BUILD-MANIFEST.json")
                manifest = json.load(manifest_member)
                self.assertTrue(manifest["headless_only"])
                self.assertFalse(manifest["desktop_gui"])
                self.assertEqual(manifest["web_ui_mode"], "loopback-browser")
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/Country.mmdb", names)
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/geosite.dat", names)
                self.assertIn("lxseek-rust-v2.0.4-linux-amd64/BUILD-MANIFEST.json", names)
                self.assertFalse(any("/tests" in n for n in names))

            sums = root / "SHA256SUMS.txt"
            notes = root / "notes.md"
            result = consolidate_dist(
                dist=dist,
                version="2.0.4",
                out_sums=sums,
                out_notes=notes,
                source_sha="a" * 40,
            )
            self.assertEqual(result["files"], 8)
            notes_text = notes.read_text(encoding="utf-8")
            self.assertIn("原生冒烟通过", notes_text)
            self.assertIn("无桌面浏览器管理", notes_text)
            self.assertIn("内嵌桌面 Shell（未做真机 GUI 验收）", notes_text)
            self.assertIn("交叉编译（未实机运行）", notes_text)
            self.assertIn("desktop-v2.0.4", notes_text)
            self.assertIn("lxseek-desktop.exe", notes_text)
            self.assertIn("Country.mmdb", notes_text)
            self.assertIn("geosite.dat", notes_text)

            # A coherent archive+sidecar from another source cannot be relabelled.
            with self.assertRaisesRegex(ValueError, "manifest release identity mismatch"):
                consolidate_dist(dist=dist, version="2.0.4", out_sums=sums,
                                 out_notes=notes, source_sha="b" * 40)

            # Rehashing a different standalone executable is not proof that it
            # belongs to the core shipped in the paired portable ZIP.
            original_exe = win_exe.read_bytes()
            win_exe.write_bytes(original_exe + b"different")
            write_sha256_sidecar(win_exe)
            with self.assertRaisesRegex(ValueError, "standalone executable differs"):
                consolidate_dist(dist=dist, version="2.0.4", out_sums=sums,
                                 out_notes=notes, source_sha="a" * 40)
            win_exe.write_bytes(original_exe)
            write_sha256_sidecar(win_exe)

            # Rebuild the ZIP and its outer sidecar with a corrupt inner member.
            # The embedded receipt/architecture gate must reject it.
            original_zip = win_zip.read_bytes()
            with zipfile.ZipFile(win_zip) as zf:
                members = {name: zf.read(name) for name in zf.namelist()}
            core_name = "lxseek-rust-v2.0.4-windows-amd64/lxseek.exe"
            manifest_name = "lxseek-rust-v2.0.4-windows-amd64/BUILD-MANIFEST.json"
            for corruption, mismatch in (
                ("missing_manifest", "missing or ambiguous manifest"),
                ("other_arch", "PE machine mismatch"),
                ("wrong_inner_hash", "archive binary receipt mismatch"),
            ):
                with self.subTest(corruption=corruption):
                    modified = dict(members)
                    if corruption == "missing_manifest":
                        modified.pop(manifest_name)
                    elif corruption == "other_arch":
                        modified[core_name] = make_pe(0xAA64)
                    else:
                        modified[core_name] += b"unexpected bytes"
                    with zipfile.ZipFile(win_zip, "w") as zf:
                        for filename, data in modified.items():
                            zf.writestr(filename, data)
                    write_sha256_sidecar(win_zip)
                    with self.assertRaisesRegex(ValueError, mismatch):
                        consolidate_dist(dist=dist, version="2.0.4", out_sums=sums,
                                         out_notes=notes, source_sha="a" * 40)
            win_zip.write_bytes(original_zip)
            write_sha256_sidecar(win_zip)

            # Tampering a payload must fail consolidation
            win_exe.write_bytes(make_pe(0x8664) + b"x")
            with self.assertRaises(ValueError):
                consolidate_dist(
                    dist=dist,
                    version="2.0.4",
                    out_sums=sums,
                    out_notes=notes,
                    source_sha="a" * 40,
                )

    def test_package_rejects_wrong_meow_commit_and_missing_wintun(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo = root / "repo"
            meow_lic = make_repo_skeleton(repo)
            meow_bin = root / "meow.exe"
            cli_bin = root / "meow-cli.exe"
            desktop_bin = root / "lxseek-desktop.exe"
            bad_desktop_bin = root / "lxseek-desktop-arm64.exe"
            meow_bin.write_bytes(make_pe(0x8664))
            cli_bin.write_bytes(make_pe(0x8664))
            desktop_bin.write_bytes(make_pe(0x8664))
            bad_desktop_bin.write_bytes(make_pe(0xAA64))

            with self.assertRaises(ValueError):
                package_target(
                    version="2.0.4",
                    target="x86_64-pc-windows-msvc",
                    meow_bin=meow_bin,
                    cli_bin=cli_bin,
                    desktop_bin=desktop_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=root / "out",
                    source_sha="b" * 40,
                    meow_commit="0" * 40,
                    native_smoke=True,
                )
            with self.assertRaises(ValueError):
                package_target(
                    version="2.0.4",
                    target="x86_64-pc-windows-msvc",
                    meow_bin=meow_bin,
                    cli_bin=cli_bin,
                    desktop_bin=desktop_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=root / "out",
                    source_sha="b" * 40,
                    meow_commit=PINNED_MEOW_COMMIT,
                    native_smoke=True,
                    wintun_dir=None,
                )
            with self.assertRaises(ValueError):
                package_target(
                    version="2.0.4",
                    target="x86_64-pc-windows-msvc",
                    meow_bin=meow_bin,
                    cli_bin=cli_bin,
                    desktop_bin=bad_desktop_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=root / "out",
                    source_sha="b" * 40,
                    meow_commit=PINNED_MEOW_COMMIT,
                    native_smoke=True,
                    wintun_dir=None,
                )

    def test_package_rejects_missing_or_empty_geo_files(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            repo = root / "repo"
            meow_lic = make_repo_skeleton(repo)
            linux_bin = root / "bin"
            linux_bin.write_bytes(make_elf64(62))

            empty_geo = root / "empty-geo"
            empty_geo.mkdir()
            with self.assertRaises(ValueError):
                package_target(
                    version="2.0.4",
                    target="x86_64-unknown-linux-gnu",
                    meow_bin=linux_bin,
                    cli_bin=linux_bin,
                    desktop_bin=linux_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=root / "out",
                    source_sha="c" * 40,
                    meow_commit=PINNED_MEOW_COMMIT,
                    native_smoke=True,
                    geo_dir=empty_geo,
                )

            (empty_geo / "Country.mmdb").write_bytes(b"ok")
            (empty_geo / "geosite.dat").write_bytes(b"")
            with self.assertRaises(ValueError):
                package_target(
                    version="2.0.4",
                    target="x86_64-unknown-linux-gnu",
                    meow_bin=linux_bin,
                    cli_bin=linux_bin,
                    desktop_bin=linux_bin,
                    meow_license=meow_lic,
                    repo_root=repo,
                    outdir=root / "out",
                    source_sha="c" * 40,
                    meow_commit=PINNED_MEOW_COMMIT,
                    native_smoke=True,
                    geo_dir=empty_geo,
                )


if __name__ == "__main__":
    unittest.main()
