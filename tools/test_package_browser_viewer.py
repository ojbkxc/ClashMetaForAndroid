import hashlib
import json
from pathlib import Path
import struct
import tempfile
import unittest
from unittest.mock import patch
from zipfile import ZipFile
import package_browser_viewer as p

GRAPH = b"wry v0.57.4|\ntao v0.37.3|\nurl v2.5.9|\ntempfile v3.27.0|\n"
TARGET = "x86_64-unknown-linux-gnu"
SOURCE = "a" * 40

def synthetic_elf(machine=62):
    data = bytearray(64)
    data[:7] = b"\x7fELF\x02\x01\x01"
    struct.pack_into("<HH", data, 16, 2, machine)
    return bytes(data)

class PackageTests(unittest.TestCase):
    def test_graph_rejects_plugin_runtime_and_wrong_pins(self):
        self.assertEqual(p.graph_check(GRAPH), 4)
        for extra in (b"wasmi v2.0.6|\n", b"lxseek-rust-plugin-contract v0.1.0|\n",
                      b"rust-profile-import v0.1.0|\n"):
            with self.assertRaises(ValueError):
                p.graph_check(GRAPH + extra)
        with self.assertRaises(ValueError):
            p.graph_check(GRAPH.replace(b"0.57.4", b"0.57.5"))

    def test_header_archive_readback_manifest_and_no_overwrite(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            crate = root / p.CRATE
            crate.mkdir(parents=True)
            lock = b"synthetic test lock, not product metadata"
            (crate / "Cargo.lock").write_bytes(lock)
            (crate / "Cargo.toml").write_text('[package]\nversion="0.1.0"\n')
            (crate / "README.md").write_text("test only")
            (root / "LICENSE").write_text("fixture license")
            (root / "NOTICE").write_text("fixture notice")
            evidence, binary, out = root / "evidence", root / "bin", root / "out"
            evidence.mkdir(); binary.mkdir()
            (evidence / "native-graph.txt").write_bytes(GRAPH)
            (evidence / "native-probe.txt").write_text("linux|x86_64|64\n")
            (evidence / "rustc.txt").write_text("host: " + TARGET + "\nrelease: 1.100.1\n")
            (evidence / "origin-policy-test.txt").write_text("test result: ok. 6 passed; 0 failed")
            for name in ("lxseek-browser-preview", "lxseek-browser-origin"):
                (binary / name).write_bytes(synthetic_elf())
            with patch.object(p, "LOCK_SHA256", hashlib.sha256(lock).hexdigest()):
                proof = p.build(root, SOURCE, TARGET, binary, evidence, out)
                archive = out / proof["archive"]
                self.assertEqual(p.sha(archive.read_bytes()), proof["sha256"])
                with ZipFile(archive) as z:
                    m = json.loads(z.read("candidate-manifest.json"))
                    self.assertFalse(m["signed"])
                    self.assertFalse(m["gui_execution_verified"])
                    self.assertFalse(m["release_eligible"])
                    self.assertFalse(m["plugin_runtime_included"])
                    self.assertEqual(set(m["binaries"]), {"bin/lxseek-browser-preview", "bin/lxseek-browser-origin"})
                    self.assertEqual(z.read("Cargo.lock"), lock)
                with self.assertRaises(FileExistsError):
                    p.build(root, SOURCE, TARGET, binary, evidence, out)
                (binary / "lxseek-browser-origin").write_bytes(synthetic_elf(183))
                with self.assertRaises(ValueError):
                    p.build(root, SOURCE, TARGET, binary, evidence, root / "wrong-arch")
            with self.assertRaises(ValueError):
                p.build(root, SOURCE, TARGET, binary, evidence, root / "real-lock-gate")
if __name__ == "__main__":
    unittest.main()
