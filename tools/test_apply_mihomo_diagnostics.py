"""Offline acceptance of the exact pinned Mihomo patch and its reversal."""
from pathlib import Path
import shutil
import subprocess
import tempfile
import unittest

from apply_mihomo_diagnostics import apply


ROOT = Path(__file__).resolve().parents[1]
CORE = ROOT / "core/src/foss/golang/clash"
PATCHES = sorted((ROOT / ".github/mihomo-patch").glob("*.patch"))


class MihomoPatchTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.core = Path(self.temp.name)
        # All supported patches touch the adapter package; preserve its
        # exact pinned checkout in an isolated disposable directory.
        shutil.copytree(CORE / "adapter", self.core / "adapter")
        subprocess.run(["git", "init", "-q", self.core], check=True)
        apply(self.core, PATCHES, revert=True)

    def snapshot(self):
        return {p.relative_to(self.core): p.read_bytes()
                for p in (self.core / "adapter").rglob("*") if p.is_file()}

    def test_applies_idempotently_and_reverts_exactly(self):
        original = self.snapshot()
        # Compare the key patched file to the real pinned git object,
        # not merely to its generated copy.
        pinned = subprocess.check_output(
            ["git", "-C", CORE, "show", "HEAD:adapter/adapter.go"])
        self.assertEqual(original[Path("adapter/adapter.go")], pinned)
        apply(self.core, PATCHES)
        instrumented = self.snapshot()
        self.assertNotEqual(original, instrumented)
        self.assertIn(b"reportURLTestObservation", instrumented[Path("adapter/adapter.go")])
        apply(self.core, PATCHES)
        self.assertEqual(self.snapshot(), instrumented)
        apply(self.core, PATCHES, revert=True)
        apply(self.core, PATCHES, revert=True)
        self.assertEqual(self.snapshot(), original)

    def test_upstream_hunk_drift_fails_before_any_edit(self):
        target = self.core / "adapter/adapter.go"
        source = target.read_bytes()
        self.assertIn(b"var satisfied bool", source)
        target.write_bytes(source.replace(b"var satisfied bool", b"var drifted bool", 1))
        before = self.snapshot()
        with self.assertRaisesRegex(RuntimeError, "patch drift"):
            apply(self.core, PATCHES)
        self.assertEqual(self.snapshot(), before)


if __name__ == "__main__":
    unittest.main()
