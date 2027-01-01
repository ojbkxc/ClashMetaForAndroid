"""Synthetic byte and transition tests; no GitHub, signing, or publication."""
import copy
import hashlib
from pathlib import Path
import tempfile
import unittest

import release_asset_roles as roles
from package_rust_desktop import expected_asset_names
from publish_dual_release import asset_names

VERSION = "2.0.4"
SOURCE = "a" * 40
TAG = "v2.0.4"


def make_rows(names, tag=TAG, start=1):
    return [{"id": i, "name": n, "size": 12,
             "digest": "sha256:" + hashlib.sha256(n.encode()).hexdigest(),
             "state": "uploaded",
             "browser_download_url": f"https://github.com/{roles.REPO}/releases/download/{tag}/{n}"}
            for i, n in enumerate(sorted(names), start=start)]


def release(rows, tag=TAG, source=SOURCE):
    return {"id": 900, "tag_name": tag, "target_commitish": source,
            "name": "蓝星网络 v2.0.4", "body": "<!-- android-version-code: 200049 -->",
            "draft": False, "prerelease": tag.startswith("desktop-"), "assets": rows}


class ReleaseAssetRolesTest(unittest.TestCase):
    def setUp(self):
        self.android = roles.role_names(VERSION, "android")
        self.desktop = roles.role_names(VERSION, "desktop")
        self.android_rows = make_rows(self.android)
        self.desktop_rows = make_rows(self.desktop, start=10)
        self.old = roles.release_snapshot(release(self.android_rows), VERSION, "android", tag_sha=SOURCE)
        self.uploaded = roles.asset_inventory(self.desktop_rows, TAG, self.desktop, complete=True)

    def test_roles_match_actual_existing_packager_and_android_sign_gate(self):
        self.assertEqual(self.android, set(asset_names(VERSION)["all_public"]))
        self.assertEqual(self.desktop, set(expected_asset_names(VERSION)) | {"SHA256SUMS.txt"})
        self.assertEqual((4, 17, 21), (len(self.android), len(self.desktop), len(self.android | self.desktop)))
        self.assertTrue(self.android.isdisjoint(self.desktop))
        combined = roles.release_snapshot(release(self.android_rows + self.desktop_rows),
                                          VERSION, "combined", tag_sha=SOURCE)
        roles.verify_combined(self.old, combined, self.uploaded, VERSION)
        with self.assertRaises(roles.Refused):
            roles.release_snapshot(release(self.android_rows + self.desktop_rows),
                                   VERSION, "android", tag_sha=SOURCE)

    def test_source_latest_and_canonical_url_required(self):
        roles.check_same_source(self.old, SOURCE, self.old.id)
        for source, latest in (("b" * 40, self.old.id), (SOURCE, 901)):
            with self.assertRaises(roles.Refused):
                roles.check_same_source(self.old, source, latest)
        desktop_tag = "desktop-v2.0.4"
        old_desktop = make_rows(self.desktop, tag=desktop_tag, start=10)
        roles.release_snapshot(release(old_desktop, tag=desktop_tag), VERSION, "desktop", tag_sha=SOURCE)
        with self.assertRaises(roles.Refused):
            roles.release_snapshot(release(self.android_rows + old_desktop),
                                   VERSION, "combined", tag_sha=SOURCE)
        for defect in ("duplicate-id", "duplicate-name", "unknown", "query", "stale-tag", "missing"):
            with self.subTest(defect=defect):
                rows = copy.deepcopy(self.android_rows + self.desktop_rows)
                if defect == "duplicate-id":
                    rows[-1]["id"] = rows[0]["id"]
                elif defect == "duplicate-name":
                    rows[-1] = rows[0]
                elif defect == "unknown":
                    rows[-1]["name"] = "unreviewed-installer.exe"
                elif defect == "query":
                    rows[-1]["browser_download_url"] += "?cache=1"
                elif defect == "stale-tag":
                    rows[-1]["browser_download_url"] = rows[-1]["browser_download_url"].replace(TAG, "desktop-" + TAG)
                else:
                    rows.pop()
                with self.assertRaises(roles.Refused):
                    roles.release_snapshot(release(rows), VERSION, "combined", tag_sha=SOURCE)

    def test_add_only_rollback_never_touches_android_assets(self):
        partial = roles.release_snapshot(release(self.android_rows + self.desktop_rows[:2]),
                                         VERSION, "combined", tag_sha=SOURCE, complete=False)
        self.assertEqual(roles.rollback_additions(self.old, partial, self.uploaded, VERSION),
                         tuple(sorted(r["id"] for r in self.desktop_rows[:2])))
        for defect in ("foreign-upload", "changed-android", "missing-android", "changed-body", "unknown-receipt"):
            with self.subTest(defect=defect):
                rows = copy.deepcopy(self.android_rows + self.desktop_rows[:2])
                raw = release(rows)
                receipts = dict(self.uploaded)
                if defect == "foreign-upload":
                    rows[-1]["id"] = 7777
                elif defect == "changed-android":
                    rows[0]["digest"] = "sha256:" + "7" * 64
                elif defect == "missing-android":
                    rows.pop(0)
                elif defect == "changed-body":
                    raw["body"] += " changed"
                else:
                    receipts.pop(rows[-1]["name"])
                current = roles.release_snapshot(raw, VERSION, "combined", tag_sha=SOURCE, complete=False)
                with self.assertRaises(roles.Refused):
                    roles.rollback_additions(self.old, current, receipts, VERSION)
        with self.assertRaises(roles.Refused):
            roles.verify_combined(self.old, partial, self.uploaded, VERSION)

    def test_actual_file_hash_sidecars_and_desktop_index_exclude_android(self):
        with tempfile.TemporaryDirectory() as td:
            d = Path(td)
            inventory = roles.expected_roles(VERSION)
            for name, role in inventory.items():
                if role not in (roles.Role.GO_SHA, roles.Role.RUST_SHA,
                                roles.Role.DESKTOP_SHA, roles.Role.DESKTOP_SUMS):
                    (d / name).write_bytes(("synthetic " + name).encode("ascii"))
            for name in inventory:
                if name.endswith(".sha256"):
                    payload = name.removesuffix(".sha256")
                    digest = hashlib.sha256((d / payload).read_bytes()).hexdigest()
                    (d / name).write_text(f"{digest}  {payload}\n", encoding="ascii")
            sums = "".join((d / f"{n}.sha256").read_text(encoding="ascii")
                           for n in sorted(inventory) if inventory[n] is roles.Role.DESKTOP)
            (d / "SHA256SUMS.txt").write_text(sums, encoding="ascii")
            self.assertEqual(len(roles.check_file_inventory(d, VERSION, "combined")), 21)
            (d / "SHA256SUMS.txt").write_text(sums + (d / asset_names(VERSION)["go_sha"]).read_text(),
                                             encoding="ascii")
            with self.assertRaises(roles.Refused):
                roles.check_file_inventory(d, VERSION, "combined")
            (d / "SHA256SUMS.txt").write_text(sums, encoding="ascii")
            (d / asset_names(VERSION)["go"]).write_bytes(b"tampered")
            with self.assertRaises(roles.Refused):
                roles.check_file_inventory(d, VERSION, "combined")


if __name__ == "__main__":
    unittest.main()
