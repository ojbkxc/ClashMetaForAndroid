#!/usr/bin/env python3
"""Offline unit tests for tools/publish_unified_release.py."""
from __future__ import annotations

import hashlib
from pathlib import Path
import re
import tempfile
import unittest

import publish_dual_release as android
import publish_unified_release as unified
import release_asset_roles as roles


def write_inventory(directory: Path, version: str, salt: bytes) -> dict[str, tuple[int, str]]:
    directory.mkdir(parents=True, exist_ok=True)
    all_names = roles.role_names(version, "combined")
    payloads = sorted(n for n in all_names if not n.endswith(".sha256") and n != "SHA256SUMS.txt")
    hashes = {}
    for name in payloads:
        data = salt + name.encode("utf-8")
        (directory / name).write_bytes(data)
        h = hashlib.sha256(data).hexdigest()
        hashes[name] = h
        (directory / f"{name}.sha256").write_text(f"{h}  {name}\n", encoding="ascii")
    desktop_payloads = sorted(
        n for n, r in roles.expected_roles(version).items() if r is roles.Role.DESKTOP
    )
    sums = "".join(f"{hashes[n]}  {n}\n" for n in desktop_payloads)
    (directory / "SHA256SUMS.txt").write_text(sums, encoding="ascii")
    return roles.check_file_inventory(directory, version, "combined")


class FakeUnifiedApi(android.GitHubClient):
    def __init__(self, source: str, old_source: str, version: str, backup_dir: Path, fail_on_readback: bool = False):
        super().__init__(source)
        self.main = source
        self.tag_ref = old_source
        self.tag = f"v{version}"
        self.repo = "repos/" + android.REPO
        self.rel_id = 1001
        self.next_asset_id = 2000
        self.fail_on_readback = fail_on_readback
        self.blobs: dict[int, bytes] = {}
        self.assets: list[dict] = []
        old_inv = write_inventory(backup_dir, version, b"old-")
        for name, (size, digest) in sorted(old_inv.items()):
            aid = self._alloc_id()
            self.blobs[aid] = (backup_dir / name).read_bytes()
            self.assets.append({
                "id": aid,
                "name": name,
                "size": size,
                "digest": digest,
                "state": "uploaded",
                "browser_download_url": f"https://github.com/{android.REPO}/releases/download/{self.tag}/{name}",
            })
        self.release = {
            "id": self.rel_id,
            "name": f"蓝星网络 {self.tag}",
            "tag_name": self.tag,
            "target_commitish": old_source,
            "body": "<!-- android-version-code: 200052 -->\nold body",
            "draft": False,
            "prerelease": False,
            "assets": list(self.assets),
        }

    def _alloc_id(self) -> int:
        self.next_asset_id += 1
        return self.next_asset_id

    def main_sha(self):
        return self.main

    def tag_sha(self, tag):
        return self.tag_ref if tag == self.tag else None

    def list_releases(self):
        return [dict(self.release, assets=list(self.assets))]

    def existing_target_identity(self, tag, expected_names):
        assert tag == self.tag
        assert sorted(a["name"] for a in self.assets) == sorted(expected_names)
        return {
            "tag_sha": self.tag_ref,
            "release": android.GitHubClient.release_identity(dict(self.release, assets=list(self.assets))),
        }

    def api(self, path, *, method="GET", payload=None, paged=False, empty=False):
        if method == "GET":
            if path == f"releases/{self.rel_id}" or path == "releases/latest":
                return dict(self.release, assets=list(self.assets))
            raise AssertionError(f"unexpected GET {path}")
        if method == "PATCH" and path == f"git/refs/tags/{self.tag}":
            self.tag_ref = payload["sha"]
            return {"object": {"sha": self.tag_ref}}
        if method == "DELETE" and path.startswith("releases/assets/"):
            aid = int(path.rsplit("/", 1)[1])
            self.assets = [a for a in self.assets if a["id"] != aid]
            return None
        if method == "PATCH" and path == f"releases/{self.rel_id}":
            for k in ("tag_name", "target_commitish", "name", "body", "draft", "prerelease"):
                self.release[k] = payload[k]
            return dict(self.release, assets=list(self.assets))
        raise AssertionError(f"unexpected {method} {path}")

    def upload_asset(self, release_id, path: Path, allowed_names):
        assert release_id == self.rel_id and path.name in allowed_names
        data = path.read_bytes()
        aid = self._alloc_id()
        digest = "sha256:" + hashlib.sha256(data).hexdigest()
        row = {
            "id": aid,
            "name": path.name,
            "size": len(data),
            "digest": digest,
            "state": "uploaded",
            "browser_download_url": f"https://github.com/{android.REPO}/releases/download/{self.tag}/{path.name}",
        }
        self.blobs[aid] = data
        self.assets.append(row)
        return row

    def download_draft_asset(self, asset, dest: Path):
        dest.write_bytes(self.blobs[asset["id"]])

    def download_public_asset(self, tag, asset, allowed_names, dest: Path):
        if self.fail_on_readback:
            raise android.Refused("simulated public readback failure")
        dest.write_bytes(self.blobs[asset["id"]])


class PublishUnifiedReleaseTest(unittest.TestCase):
    def test_release_notes_markers_and_content(self):
        source = "a" * 40
        notes = unified.unified_release_notes("2.0.4", 200053, source)
        self.assertEqual(
            re.findall(r"<!-- android-version-code: [0-9]+ -->", notes),
            ["<!-- android-version-code: 200053 -->"],
        )
        self.assertNotIn("<!-- android-rust-version-code:", notes)
        self.assertNotIn("<!-- android-rust-pure-version-code:", notes)
        self.assertIn("lxseek-rust-v2.0.4-windows-amd64.exe", notes)
        self.assertIn("lxseek-rust-v2.0.4-windows-arm64.exe", notes)
        self.assertIn("lxseek-rust-v2.0.4-linux-amd64.tar.gz", notes)
        self.assertIn("cmfa-v2.0.4-alpha-arm64-v8a.apk", notes)
        self.assertIn(source, notes)

    def test_execute_refresh_uploads_all_21_and_verifies_public_readback(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            backup = root / "backup"
            cand = root / "candidate"
            work = root / "work"
            work.mkdir()
            old_sha = "1" * 40
            new_sha = "2" * 40
            cand_inv = write_inventory(cand, "2.0.4", b"new-")
            api = FakeUnifiedApi(new_sha, old_sha, "2.0.4", backup)
            prev = api.existing_target_identity("v2.0.4", roles.role_names("2.0.4", "combined"))
            body = unified.unified_release_notes("2.0.4", 200053, new_sha)
            summary = unified.execute_refresh(
                api,
                version="2.0.4",
                code=200053,
                source=new_sha,
                candidate_dir=cand,
                backup_dir=backup,
                previous=prev,
                body=body,
                work=work,
            )
            self.assertEqual(summary["asset_count"], 21)
            self.assertTrue(summary["public_readback_verified"])
            self.assertEqual(api.tag_ref, new_sha)
            self.assertEqual(api.release["target_commitish"], new_sha)
            self.assertEqual(api.release["body"], body)
            live_inv = {a["name"]: (a["size"], a["digest"]) for a in api.assets}
            self.assertEqual(live_inv, cand_inv)

    def test_execute_refresh_rolls_back_completely_on_readback_failure(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            backup = root / "backup"
            cand = root / "candidate"
            work = root / "work"
            work.mkdir()
            old_sha = "1" * 40
            new_sha = "2" * 40
            write_inventory(cand, "2.0.4", b"new-")
            api = FakeUnifiedApi(new_sha, old_sha, "2.0.4", backup, fail_on_readback=True)
            prev = api.existing_target_identity("v2.0.4", roles.role_names("2.0.4", "combined"))
            old_body = api.release["body"]
            old_inv = {a["name"]: (a["size"], a["digest"]) for a in api.assets}
            body = unified.unified_release_notes("2.0.4", 200053, new_sha)

            old_retry = android.readback_public_assets_with_retry

            def fast_retry(*args, **kwargs):
                kwargs["sleep_fn"] = lambda _s: None
                return old_retry(*args, **kwargs)

            android.readback_public_assets_with_retry = fast_retry
            try:
                with self.assertRaises(android.Refused):
                    unified.execute_refresh(
                        api,
                        version="2.0.4",
                        code=200053,
                        source=new_sha,
                        candidate_dir=cand,
                        backup_dir=backup,
                        previous=prev,
                        body=body,
                        work=work,
                    )
            finally:
                android.readback_public_assets_with_retry = old_retry

            self.assertEqual(api.tag_ref, old_sha)
            self.assertEqual(api.release["target_commitish"], old_sha)
            self.assertEqual(api.release["body"], old_body)
            restored_inv = {a["name"]: (a["size"], a["digest"]) for a in api.assets}
            self.assertEqual(restored_inv, old_inv)


if __name__ == "__main__":
    unittest.main()
