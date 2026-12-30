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
        self.sources = ("adapter", "common/queue", "common/mobiletrace", "common/convert", "component/tls", "dns", "transport/anytls", "tunnel/statistic")
        for source in self.sources:
            if (CORE / source).is_dir():
                shutil.copytree(CORE / source, self.core / source)
        subprocess.run(["git", "init", "-q", self.core], check=True)
        apply(self.core, PATCHES, revert=True)

    def snapshot(self):
        return {p.relative_to(self.core): p.read_bytes()
                for source in self.sources
                for p in (self.core / source).rglob("*") if p.is_file()}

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
        self.assertIn(b"BindMobileCheck", instrumented[Path("adapter/provider/healthcheck.go")])
        self.assertIn(b"URLTestScope", instrumented[Path("adapter/mobile_health.go")])
        self.assertIn(b"nodeLookupClients", instrumented[Path("dns/resolver.go")])
        self.assertIn(b"nodeLookupClient", instrumented[Path("dns/node_lookup.go")])
        self.assertIn(b"mobileDNS.invalidate()", instrumented[Path("dns/patch_android.go")])
        self.assertIn(b"staleSession", instrumented[Path("transport/anytls/session/client.go")])
        self.assertIn(b"VlessReality", instrumented[Path("adapter/outbound/vless.go")])
        self.assertIn(b"ErrRealityAuthentication", instrumented[Path("component/tls/reality.go")])
        self.assertIn(b"InvalidateMobileChoice", instrumented[Path("adapter/outboundgroup/urltest.go")])
        self.assertNotEqual(original[Path("common/queue/queue.go")],
                            instrumented[Path("common/queue/queue.go")])
        manager = instrumented[Path("tunnel/statistic/manager.go")]
        self.assertEqual(manager.count(b"observer.Open(t.Info())"), 2)
        self.assertIn(b"m.MobileTraffic.Close(removed.Info())", manager)
        converter = instrumented[Path("common/convert/converter.go")]
        pinned_converter = subprocess.check_output(
            ["git", "-C", CORE, "show", "HEAD:common/convert/converter.go"])
        self.assertEqual(original[Path("common/convert/converter.go")], pinned_converter)
        self.assertEqual(converter.count(b'log.Warnln("Invalid VMess/VLESS subscription entry")'), 2)
        self.assertNotIn(b'log.Warnln("error:%s line:%s"', converter)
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
