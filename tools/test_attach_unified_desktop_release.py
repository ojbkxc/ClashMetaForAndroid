"""Offline transaction and rollback tests. No GitHub API/network."""
from copy import deepcopy
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import attach_unified_desktop_release as attach
import release_asset_roles as roles
from test_release_asset_roles import make_rows, release, SOURCE, VERSION, TAG


def generate_files(root):
    root.mkdir()
    names = roles.role_names(VERSION, "desktop")
    hashes = {}
    for n in names:
        if n.endswith(".sha256") or n == "SHA256SUMS.txt":
            continue
        data = n.encode("ascii")
        (root / n).write_bytes(data)
        hashes[n] = hashlib.sha256(data).hexdigest()
        (root / (n + ".sha256")).write_text(f"{hashes[n]}  {n}\n", encoding="ascii")
    (root / "SHA256SUMS.txt").write_text(
        "".join(f"{hashes[n]}  {n}\n" for n in sorted(hashes)), encoding="ascii")
    return roles.check_file_inventory(root, VERSION, "desktop")


class Fake:
    def __init__(self, fail=None):
        names = roles.role_names(VERSION, "android")
        self.current = release(make_rows(names))
        self.prior = release(make_rows(roles.role_names("2.0.3", "android"), tag="v2.0.3", start=200),
                             tag="v2.0.3", source="b"*40)
        self.prior["id"] = 901
        self.blobs = {a["id"]: a["name"].encode() for a in self.current["assets"]}
        for a in self.current["assets"]:
            a["size"] = len(self.blobs[a["id"]])
        self.old = roles.release_snapshot(deepcopy(self.current), VERSION, "android", tag_sha=SOURCE)
        self.preserved = roles.release_snapshot(deepcopy(self.prior), "2.0.3", "android", tag_sha="b"*40)
        self.fail = fail
        self.writes = []
        self.public_reads = []
        self.api_reads = []
        self.main = SOURCE
        self.tag = SOURCE

    def tag_sha(self, tag):
        return self.tag if tag == TAG else "b"*40

    def main_sha(self):
        return self.main

    def api(self, path, *, method="GET", empty=False):
        if method == "DELETE":
            id = int(path.split("/")[-1])
            self.writes.append(("delete", id))
            assert id >= 1000
            self.current["assets"] = [a for a in self.current["assets"] if a["id"] != id]
            return None
        if path == "releases/latest":
            return deepcopy(self.current)
        if path == "releases/900":
            return deepcopy(self.current)
        if path == "releases/901":
            return deepcopy(self.prior)
        id = int(path.split("/")[-1])
        return deepcopy(next(a for a in self.current["assets"] if a["id"] == id))

    def upload_asset(self, release_id, file, allowed):
        assert release_id == self.old.id and file.name in allowed
        count = len([w for w in self.writes if w[0] == "upload"])
        if count == 2 and self.fail == "ordinary":
            raise RuntimeError("synthetic upload failure")
        id = 1000 + count
        data = file.read_bytes()
        row = {"id": id, "name": file.name, "size": len(data), "state": "uploaded",
               "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
               "browser_download_url": f"https://github.com/{roles.REPO}/releases/download/{TAG}/{file.name}"}
        self.writes.append(("upload", id))
        self.current["assets"].append(row)
        self.blobs[id] = data
        if count == 2:
            if self.fail == "lost":
                raise RuntimeError("lost upload receipt")
            if self.fail == "metadata":
                self.current["body"] = "foreign description"
            if self.fail == "tag":
                self.tag = "c"*40
            if self.fail == "foreign":
                foreign = deepcopy(row)
                foreign.update(id=7000, name="foreign.exe")
                self.current["assets"].append(foreign)
        return deepcopy(row)

    def download_draft_asset(self, asset, dest):
        self.api_reads.append(asset["id"])
        dest.write_bytes(self.blobs[asset["id"]])

    def download_public_asset(self, tag, asset, names, dest):
        assert tag == TAG and asset["name"] in names
        self.public_reads.append(asset["id"])
        dest.write_bytes(b"synthetic stale public bytes" if self.fail == "public" and asset["id"] >= 1000
                         else self.blobs[asset["id"]])


class AttachmentTest(unittest.TestCase):
    def run_case(self, fail=None):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            files = root / "files"
            measured = generate_files(files)
            work = root / "work"
            work.mkdir()
            api = Fake(fail)
            plan = {"planned_desktop_assets": [
                {"name": n, "size": size, "digest": dg} for n, (size,dg) in measured.items()]}
            if fail == "main":
                api.main = "d"*40
            if fail == "initial-foreign":
                api.current["assets"].append({"id": 7000, "name": "foreign.exe"})
            if fail:
                real_readback = attach.android.readback_public_assets_with_retry
                def immediate(*args, **kwargs):
                    return real_readback(*args, **kwargs, backoff=())
                with patch.object(attach.android, "readback_public_assets_with_retry", immediate), self.assertRaises(roles.Refused):
                    attach.attach(api, api.old, api.preserved, VERSION, files, plan, work)
            else:
                result = attach.attach(api, api.old, api.preserved, VERSION, files, plan, work)
                self.assertTrue(result["public_readback_verified"])
                self.assertEqual(len(result["desktop"]), 17)
                self.assertEqual(len(api.public_reads), 25)
                self.assertEqual(len(api.api_reads), 25)
            self.assertEqual([a["id"] for a in api.current["assets"][:4]],
                             [a.id for a in sorted(api.old.assets, key=lambda a:a.id)])
            if fail in ("main", "initial-foreign"):
                self.assertEqual(api.writes, [])
            elif fail == "ordinary":
                self.assertEqual(api.writes, [("upload",1000),("upload",1001),
                                              ("delete",1000),("delete",1001)])
                self.assertEqual(len(api.current["assets"]), 4)
            elif fail == "public":
                self.assertEqual(api.writes, [("upload", i) for i in range(1000, 1017)] +
                                 [("delete", i) for i in range(1000, 1017)])
                self.assertEqual(len(api.current["assets"]), 4)
            elif fail:
                self.assertEqual(api.writes, [("upload",1000),("upload",1001),("upload",1002)])
            else:
                self.assertEqual(len(api.writes), 17)
                self.assertEqual(len(api.current["assets"]), 21)

    def test_success(self):
        self.run_case()

    def test_owned_partial_failure_rolls_back(self):
        self.run_case("ordinary")

    def test_public_mismatch_removes_only_owned_added_ids(self):
        self.run_case("public")

    def test_lost_receipt_or_foreign_changes_never_delete(self):
        for why in ("lost", "metadata", "tag", "foreign"):
            with self.subTest(why=why):
                self.run_case(why)

    def test_preexisting_foreign_or_changed_main_no_write(self):
        self.run_case("main")
        self.run_case("initial-foreign")


if __name__ == "__main__":
    unittest.main()
