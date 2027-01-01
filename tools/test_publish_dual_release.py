"""Offline unit tests for tools/publish_dual_release.py."""
import hashlib
import io
import contextlib
import copy
from pathlib import Path
import tempfile
import unittest

import publish_dual_release as mod


class PublishDualReleaseTest(unittest.TestCase):
    def test_parse_version_and_code_accepts_v204_and_rejects_v203(self):
        gradle = '            versionName = "2.0.4"\n            versionCode = 200049\n'
        self.assertEqual(mod.parse_version_and_code(gradle), ("2.0.4", 200049))
        for bad in (
            '            versionName = "2.0.3"\n            versionCode = 200049\n',
            '            versionName = "2.0.4"\n            versionCode = 200048\n',
            '            versionName = "2.0.4-rc1"\n            versionCode = 200049\n',
            '            versionName = "2.0.4"\n',
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.Refused):
                    mod.parse_version_and_code(bad)

    def test_asset_names_and_release_notes_preserve_manual_rust_preview_boundary(self):
        names = mod.asset_names("2.0.4")
        self.assertEqual(names["tag"], "v2.0.4")
        self.assertEqual(names["go"], "cmfa-v2.0.4-alpha-arm64-v8a.apk")
        self.assertEqual(names["rust"], "cmfa-v2.0.4-rust-pure-alpha-arm64-v8a-manual-preview.apk")
        self.assertEqual(names["go_unsigned"], "cmfa-2.0.4-alpha-arm64-v8a-release-unsigned.apk")
        self.assertEqual(names["rust_unsigned"], "cmfa-v2.0.4-rust-pure-alpha-arm64-v8a-unsigned.apk")

        notes = mod.release_notes("2.0.4", 200049, "a" * 40)
        self.assertIn("<!-- android-version-code: 200049 -->", notes)
        self.assertNotIn("android-rust-version-code", notes)
        self.assertNotIn("android-rust-pure-version-code", notes)
        self.assertIn("v2.0.4", notes)
        self.assertIn("aaaaaaaaaaaa", notes)

    def test_spec_parsers(self):
        sha = "b" * 64
        self.assertEqual(mod.parse_source_spec(f"123:456:{sha}"), (123, 456, sha))
        self.assertEqual(mod.parse_sign_run("789:2"), (789, 2))
        self.assertEqual(mod.parse_pair_proof(f"999:{sha}"), (999, sha))
        for fn, bad in (
            (mod.parse_source_spec, "0:1:" + sha),
            (mod.parse_source_spec, "1:2:short"),
            (mod.parse_sign_run, "1:0"),
            (mod.parse_pair_proof, "123:nothex"),
        ):
            with self.subTest(bad=bad):
                with self.assertRaises(mod.Refused):
                    fn(bad)

    def test_measured_files_verifies_exact_sidecar_checksums(self):
        names = mod.asset_names("2.0.4")
        with tempfile.TemporaryDirectory() as tmp:
            d = Path(tmp)
            go_bytes = b"go-apk-bytes"
            rust_bytes = b"rust-apk-bytes"
            go_sha = hashlib.sha256(go_bytes).hexdigest()
            rust_sha = hashlib.sha256(rust_bytes).hexdigest()
            (d / names["go"]).write_bytes(go_bytes)
            (d / names["go_sha"]).write_text(f"{go_sha}  {names['go']}\n", encoding="ascii")
            (d / names["rust"]).write_bytes(rust_bytes)
            (d / names["rust_sha"]).write_text(f"{rust_sha}  {names['rust']}\n", encoding="ascii")
            measured = mod.measured_files(d, names["all_public"])
            self.assertEqual(measured[names["go"]]["sha256"], go_sha)
            self.assertEqual(measured[names["rust"]]["sha256"], rust_sha)

            (d / names["rust_sha"]).write_text(f"{'0'*64}  {names['rust']}\n", encoding="ascii")
            with self.assertRaises(mod.Refused):
                mod.measured_files(d, names["all_public"])

    def test_parse_bool_env(self):
        import os
        key = "CMFA_TEST_REPLACE_EXISTING"
        try:
            os.environ.pop(key, None)
            self.assertFalse(mod.parse_bool_env(key))
            os.environ[key] = ""
            self.assertFalse(mod.parse_bool_env(key))
            os.environ[key] = "true"
            self.assertTrue(mod.parse_bool_env(key))
            os.environ[key] = "false"
            self.assertFalse(mod.parse_bool_env(key))
            os.environ[key] = "yes"
            with self.assertRaises(mod.Refused):
                mod.parse_bool_env(key)
        finally:
            os.environ.pop(key, None)

    def test_release_notes_and_v203_refusal(self):
        notes = mod.release_notes("2.0.4", 200049, "c" * 40)
        self.assertIn("出口 IP 合并到节点名称同一行", notes)
        self.assertIn("local-web-status", notes)
        self.assertIn("Chromium 151", notes)
        client = mod.GitHubClient("c" * 40)
        with self.assertRaises(mod.Refused):
            client.existing_target_identity("v2.0.3", mod.asset_names("2.0.3")["all_public"])

    def test_restore_existing_release_recovers_tag_assets_and_body(self):
        names = mod.asset_names("2.0.4")
        old_tag = "1" * 40
        new_tag = "2" * 40
        with tempfile.TemporaryDirectory() as tmp:
            backup = Path(tmp)
            orig_files = {
                n: (f"orig-{n}".encode("utf-8")) for n in names["all_public"]
            }
            assets = []
            for idx, n in enumerate(sorted(names["all_public"]), start=1):
                data = orig_files[n]
                (backup / n).write_bytes(data)
                assets.append({
                    "id": idx,
                    "name": n,
                    "size": len(data),
                    "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
                    "state": "uploaded",
                })
            state = {
                "tag_sha": new_tag,
                "release": {
                    "id": 77,
                    "name": "蓝星网络 v2.0.4",
                    "tag_name": "v2.0.4",
                    "target_commitish": new_tag,
                    "body": "broken-partial-body",
                    "draft": False,
                    "prerelease": False,
                    "assets": [
                        # Simulate partial mutation: first old asset deleted, second replaced.
                        {"id": 999, "name": assets[0]["name"], "size": 3, "digest": "sha256:" + hashlib.sha256(b"bad").hexdigest(), "state": "uploaded"},
                        assets[1],
                        assets[2],
                        assets[3],
                    ],
                },
                "next_id": 1000,
            }
            previous = {
                "tag_sha": old_tag,
                "release": mod.GitHubClient.release_identity({
                    "id": 77,
                    "name": "蓝星网络 v2.0.4",
                    "tag_name": "v2.0.4",
                    "target_commitish": old_tag,
                    "body": "old-body",
                    "draft": False,
                    "prerelease": False,
                    "assets": assets,
                }),
            }

            writes = []

            class FakeClient(mod.GitHubClient):
                def tag_sha(self, tag):
                    return state["tag_sha"]

                def api(self, path, *, method="GET", payload=None, paged=False, empty=False):
                    if method != "GET":
                        writes.append((method, path))
                    if path == "git/refs/tags/v2.0.4" and method == "PATCH":
                        state["tag_sha"] = payload["sha"]
                        return {}
                    if path == "releases/77" and method == "GET":
                        if state.get("readback_error"):
                            raise RuntimeError("external response not suitable for diagnostics")
                        return state["release"]
                    if path == "releases/77" and method == "PATCH":
                        state["release"]["body"] = payload["body"]
                        state["release"]["name"] = payload["name"]
                        state["release"]["target_commitish"] = payload["target_commitish"]
                        return state["release"]
                    if path.startswith("releases/assets/") and method == "DELETE":
                        aid = int(path.rsplit("/", 1)[1])
                        state["release"]["assets"] = [a for a in state["release"]["assets"] if a["id"] != aid]
                        return None
                    raise AssertionError(f"unexpected api call: {method} {path}")

                def upload_asset(self, release_id, path, allowed_names):
                    writes.append(("UPLOAD", path.name))
                    data = path.read_bytes()
                    item = {
                        "id": state["next_id"],
                        "name": path.name,
                        "size": len(data),
                        "digest": "sha256:" + hashlib.sha256(data).hexdigest(),
                        "state": "uploaded",
                    }
                    state["next_id"] += 1
                    state["release"]["assets"].append(item)
                    return item

            known = {assets[0]["name"]: (
                999, assets[0]["name"], 3, "sha256:" + hashlib.sha256(b"bad").hexdigest(), "uploaded")}
            original_partial = copy.deepcopy(state)
            def restore():
                FakeClient("3" * 40).restore_existing_release(
                    "v2.0.4", previous, backup, names["all_public"],
                    source=new_tag, title="蓝星网络 v2.0.4", body="broken-partial-body",
                    uploaded_assets=known)

            for foreign in ("asset-id", "asset-bytes", "lost-upload-receipt", "tag", "name", "body"):
                with self.subTest(foreign=foreign):
                    state.clear()
                    state.update(copy.deepcopy(original_partial))
                    if foreign in ("asset-id", "lost-upload-receipt"):
                        # Even correct expected bytes cannot establish ownership of an unknown ID.
                        state["release"]["assets"][0]["id"] = 777
                        if foreign == "lost-upload-receipt":
                            known.clear()
                    elif foreign == "asset-bytes":
                        state["release"]["assets"][0]["digest"] = "sha256:" + "9" * 64
                    elif foreign == "tag":
                        state["tag_sha"] = "4" * 40
                    else:
                        state["release"][foreign] = "foreign metadata"
                    with self.assertRaisesRegex(mod.Refused, "rollback ownership changed"):
                        restore()
                    self.assertEqual(writes, [])
                    # Backup remains intact/recoverable.
                    self.assertEqual((backup / assets[0]["name"]).read_bytes(), orig_files[assets[0]["name"]])
                    if foreign == "lost-upload-receipt":
                        known[assets[0]["name"]] = (999, assets[0]["name"], 3,
                            "sha256:" + hashlib.sha256(b"bad").hexdigest(), "uploaded")
            state.clear()
            state.update(copy.deepcopy(original_partial))
            state["readback_error"] = True
            with self.assertRaisesRegex(mod.Refused, "rollback ownership could not be verified"):
                restore()
            self.assertEqual(writes, [])
            state.clear()
            state.update(copy.deepcopy(original_partial))
            restore()
            self.assertTrue(writes)
            self.assertEqual(state["tag_sha"], old_tag)
            self.assertEqual(state["release"]["body"], "old-body")
            self.assertEqual(state["release"]["target_commitish"], old_tag)
            self.assertEqual(
                sorted((a["name"], a["size"], a["digest"]) for a in state["release"]["assets"]),
                sorted((name, size, digest) for _, name, size, digest, _ in previous["release"]["assets"]),
            )

    def test_readback_public_assets_retries_transient_cdn_mismatch(self):
        names = mod.asset_names("2.0.4")
        name = names["go"]
        good = b"fresh-go-apk"
        good_sha = hashlib.sha256(good).hexdigest()
        attempts = {"count": 0}
        sleeps = []

        class FlakyClient:
            def download_public_asset(self, tag, asset, allowed_names, dest):
                attempts["count"] += 1
                if attempts["count"] < 3:
                    dest.write_bytes(b"stale-cdn-bytes")
                    raise mod.Refused("public asset size or hash differs")
                dest.write_bytes(good)

        with tempfile.TemporaryDirectory() as tmp:
            public_dir = Path(tmp)
            live_assets = {name: {"name": name, "size": len(good), "digest": "sha256:" + good_sha}}
            files_meta = {name: {"size": len(good), "sha256": good_sha}}
            mod.readback_public_assets_with_retry(
                FlakyClient(),
                "v2.0.4",
                live_assets,
                (name,),
                files_meta,
                public_dir,
                sleep_fn=sleeps.append,
            )
            self.assertEqual(attempts["count"], 3)
            self.assertEqual(sleeps, [5, 10])
            self.assertEqual((public_dir / name).read_bytes(), good)

    def test_complete_public_measurement_reports_stale_size_and_digest(self):
        old = b"previous apk bytes"
        new = b"new apk"
        with self.assertRaises(mod.PublicAssetMismatch) as err:
            mod.copy_public_asset(io.BytesIO(old), io.BytesIO(), len(new),
                                  "sha256:" + hashlib.sha256(new).hexdigest())
        self.assertEqual(err.exception.size, len(old))
        self.assertEqual(err.exception.sha256, hashlib.sha256(old).hexdigest())
        out = io.BytesIO()
        mod.copy_public_asset(io.BytesIO(new), out, len(new),
                              "sha256:" + hashlib.sha256(new).hexdigest())
        self.assertEqual(out.getvalue(), new)

    def test_persistent_stale_public_bytes_fail_closed_without_retaining_bad_file(self):
        name = mod.asset_names("2.0.4")["go"]
        old, new = b"old signed APK", b"new signed APK bytes"
        old_sha = hashlib.sha256(old).hexdigest()
        new_sha = hashlib.sha256(new).hexdigest()
        tries, checks, sleeps = [], [], []

        class AlwaysStale:
            def download_public_asset(self, tag, asset, allowed_names, dest):
                tries.append(tag)
                with dest.open("xb") as out:
                    mod.copy_public_asset(io.BytesIO(old), out, asset["size"], asset["digest"])

        with tempfile.TemporaryDirectory() as tmp, contextlib.redirect_stderr(io.StringIO()) as err:
            d = Path(tmp)
            with self.assertRaises(mod.Refused):
                mod.readback_public_assets_with_retry(
                    AlwaysStale(), "v2.0.4", {name: {"size": len(new), "digest": "sha256:" + new_sha}},
                    (name,), {name: {"size": len(new), "sha256": new_sha}}, d,
                    backoff=(1, 2), sleep_fn=sleeps.append,
                    previous_assets={name: (len(old), "sha256:" + old_sha)},
                    verify_identity=lambda: checks.append(True),
                )
            self.assertEqual(len(tries), 3)
            self.assertEqual(len(checks), 3)
            self.assertEqual(sleeps, [1, 2])
            self.assertFalse((d / name).exists())
            self.assertIn("matches_previous=True", err.getvalue())
            self.assertIn(old_sha, err.getvalue())

    def test_changed_release_identity_aborts_retries_immediately(self):
        name = mod.asset_names("2.0.4")["go"]
        tries, checks, sleeps = [], [], []

        class Stale:
            def download_public_asset(self, tag, asset, allowed_names, dest):
                tries.append(tag)
                raise mod.PublicAssetMismatch(3, "1" * 64)

        def changed():
            checks.append(True)
            if len(checks) == 2:
                raise mod.Refused("refreshed release identity changed during public verification")

        with tempfile.TemporaryDirectory() as tmp:
            with self.assertRaisesRegex(mod.Refused, "identity changed"):
                mod.readback_public_assets_with_retry(
                    Stale(), "v2.0.4", {name: {}}, (name,), {}, Path(tmp),
                    backoff=(1, 2, 3), sleep_fn=sleeps.append, verify_identity=changed,
                )
        self.assertEqual(len(tries), 1)
        self.assertEqual(len(checks), 2)
        self.assertEqual(sleeps, [1])


if __name__ == "__main__":
    unittest.main()
