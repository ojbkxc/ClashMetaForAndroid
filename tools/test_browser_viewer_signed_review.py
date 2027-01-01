"""Real Ed25519 with ephemeral synthetic key and in-memory candidate ZIP.
No files, device, proxy, GUI, public website or production trust.
"""
import io
import json
import struct
import unittest
from dataclasses import replace
from unittest.mock import patch
from zipfile import ZipFile
from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PrivateKey
from cryptography.hazmat.primitives.serialization import Encoding, PublicFormat
import browser_viewer_signed_review as review
from package_browser_viewer import entry

SOURCE = "a" * 40
TARGET = "x86_64-unknown-linux-gnu"
LOCK = b"synthetic lock fixture"

def elf(machine=62):
    raw = bytearray(64)
    raw[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HH", raw, 16, 2, machine)
    return bytes(raw)

def make_archive(change=None, extra=False, wrong_arch=False):
    bin_data = {
        "bin/lxseek-browser-preview": elf(),
        "bin/lxseek-browser-origin": elf(183 if wrong_arch else 62),
    }
    dummy = {"bytes": 1, "sha256": "b" * 64}
    m = {
        "schema_version": 1,
        "kind": "standalone_native_browser_viewer_candidate",
        "version": "0.1.0",
        "source_commit": SOURCE,
        "target": TARGET,
        "lock_sha256": review.sha(LOCK),
        "native_compiler": "1.100.1",
        "native_target_probe": dummy,
        "pure_policy_test": dummy,
        "target_dependency_graph": {**dummy, "unique_names": 4},
        "binaries": {name: {"bytes": len(data), "sha256": review.sha(data), "format": "elf"}
                     for name, data in bin_data.items()},
        "requires_explicit_local_review": True,
        "autostart": False,
        "plugin_runtime_included": False,
        "gui_execution_verified": False,
        "navigation_verified": False,
        "storage_cleanup_verified": False,
        "network_or_proxy_isolation_verified": False,
        "signed": False,
        "release_eligible": False,
    }
    if change:
        change(m)
    result = io.BytesIO()
    with ZipFile(result, "w") as z:
        for name, data in bin_data.items():
            info, data = entry(name, data, True)
            z.writestr(info, data)
        for name, data in {"README.md": b"synthetic", "LICENSE": b"fixture",
                           "NOTICE": b"fixture", "Cargo.lock": LOCK,
                           "candidate-manifest.json": review.canonical(m)}.items():
            info, data = entry(name, data, False)
            z.writestr(info, data)
        if extra:
            z.writestr("unreviewed.bin", b"not permitted")
    return result.getvalue()

class SignedReviewTests(unittest.TestCase):
    def setUp(self):
        self.key = Ed25519PrivateKey.generate()
        self.public = self.key.public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        self.archive = make_archive()
        self.expected = self.expect(self.archive)
        self.patch = patch.object(review, "LOCK_SHA256", review.sha(LOCK))
        self.patch.start()
        self.addCleanup(self.patch.stop)

    def expect(self, archive):
        return review.Expected(SOURCE, TARGET, "0.1.0", review.sha(archive), review.sha(self.public))

    def signed(self):
        record = review.prepare_review(self.archive, self.expected)
        return record, self.key.sign(review.DOMAIN + record)

    def test_actual_signature_binds_exact_native_candidate_but_no_launch_grant(self):
        record, sig = self.signed()
        verified = review.verify_review(self.archive, self.expected, record, sig, self.public)
        self.assertEqual(verified.state, "candidate_verified_not_launchable")
        self.assertTrue(verified.archive_sha256 == review.sha(self.archive))
        parsed = json.loads(record)
        self.assertIs(parsed["execution_authorized"], False)
        self.assertIs(parsed["release_eligible"], False)

    def test_wrong_key_signature_and_archive_rejected(self):
        record, sig = self.signed()
        other_key = Ed25519PrivateKey.generate().public_key().public_bytes(Encoding.Raw, PublicFormat.Raw)
        for archive, signature, key in (
                (self.archive, sig, other_key),
                (self.archive, bytes([sig[0] ^ 1]) + sig[1:], self.public),
                (self.archive + b"x", sig, self.public)):
            with self.assertRaises(review.Refusal):
                review.verify_review(archive, self.expected, record, signature, key)

    def test_correct_signature_cannot_promote_candidate_or_change_scope(self):
        record, sig = self.signed()
        parsed = json.loads(record)
        for field in ("execution_authorized", "release_eligible"):
            changed = review.canonical({**parsed, field: True})
            signature = self.key.sign(review.DOMAIN + changed)
            with self.assertRaises(review.Refusal):
                review.verify_review(self.archive, self.expected, changed, signature, self.public)
        for expected in (replace(self.expected, version="0.1.1"),
                         replace(self.expected, source_commit="c"*40),
                         replace(self.expected, target="aarch64-unknown-linux-gnu")):
            with self.assertRaises(review.Refusal):
                review.verify_review(self.archive, expected, record, sig, self.public)

    def test_candidate_review_projection_is_explicit_and_retires_on_scope_change(self):
        record, sig = self.signed()
        scope = review.ReviewScope(1, 2, 3)
        session = review.CandidateReviewSession(scope)
        def observe(current, allowed, signature=sig):
            return session.observe(current, self.archive, self.expected, record, signature,
                                   self.public, allowed)
        self.assertFalse(observe(scope, False))
        self.assertIsNone(session.view(scope))
        self.assertTrue(observe(scope, True))
        self.assertEqual(session.view(scope).state, "candidate_verified_not_launchable")
        self.assertFalse(observe(scope, True, bytes([sig[0] ^ 1])+sig[1:]))
        self.assertIsNone(session.view(scope))
        self.assertTrue(observe(scope, True))
        newer = review.ReviewScope(1, 2, 4)
        self.assertIsNone(session.view(newer))
        self.assertFalse(observe(scope, True))
        self.assertIsNone(session.view(scope))

    def test_bad_candidate_shape_not_authorable(self):
        archives = [
            make_archive(lambda m: m.update(signed=True)),
            make_archive(lambda m: m.update(navigation_verified=True)),
            make_archive(lambda m: m.update(plugin_runtime_included=True)),
            make_archive(extra=True),
            make_archive(wrong_arch=True),
            make_archive(lambda m: m["binaries"].clear()),
        ]
        for archive in archives:
            with self.assertRaises(ValueError):
                review.prepare_review(archive, self.expect(archive))

if __name__ == "__main__":
    unittest.main()
