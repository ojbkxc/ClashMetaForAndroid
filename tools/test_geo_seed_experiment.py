"""Synthetic Geo-only ZIP fixtures, not executable APKs or successful runtime installs."""
from contextlib import contextmanager
import io
import json
import os
from pathlib import Path
import struct
import tempfile
import subprocess
import unittest
from zipfile import ZipFile, ZIP_STORED, ZIP_DEFLATED
from geo_seed_experiment import RAW, PREFIX, MANIFEST, verify_geo, compare_geo, receipt, bounded_single_zstd
from test_pure_rust_apk import g, FIXTURE

PAYLOADS = {"country.mmdb": b"synthetic /21 ranges " * 97,
            "geosite.dat": b"synthetic domain .invalid " * 47}
def compress(raw):
    return subprocess.run(["zstd", "-q", "-c", "--stream-size="+str(len(raw))], input=raw,
                          stdout=subprocess.PIPE, check=True).stdout
STORED = {n:compress(b) for n,b in PAYLOADS.items()}
def manifest_bytes(files):
    return json.dumps({"schema_version":1,"codec":"zstd","files":files},
                      sort_keys=True,separators=(",",":")).encode()
ROWS = {n:receipt(b,STORED[n]) for n,b in PAYLOADS.items()}
NON_GEO = [(n,b,ZIP_DEFLATED) for n,b in FIXTURE if n not in {"assets/"+x for x in RAW}]
BASE = NON_GEO+[(f"assets/{n}",b,ZIP_DEFLATED) for n,b in PAYLOADS.items()]
CANDIDATE = NON_GEO+[(f"{PREFIX}{n}.zst",b,ZIP_STORED) for n,b in STORED.items()]+[(MANIFEST,manifest_bytes(ROWS),ZIP_DEFLATED)]

@contextmanager
def archive(entries):
    memory = io.BytesIO()
    with ZipFile(memory,"w") as z:
        for n,b,c in entries:z.writestr(n,b,compress_type=c)
    memory.seek(0)
    with ZipFile(memory) as z: yield z

def replace(entries, name, data, mode=None):
    return [(n,data if n==name else b,(mode if mode is not None else c) if n==name else c) for n,b,c in entries]

class GeoExperimentTests(unittest.TestCase):
    def test_legacy_database_and_checksumless_frames_rejected(self):
        for entries, compressed in ((BASE, False), (CANDIDATE, True)):
            with archive(entries + [("assets/geoip.metadb", b"old", ZIP_STORED)]) as z:
                with self.assertRaisesRegex(ValueError, "legacy Geo"):
                    g.verify_inventory(z, geo_experiment=compressed)
        raw = PAYLOADS[RAW[0]]
        frame = subprocess.check_output(["zstd", "-q", "--no-check", "-c"], input=raw)
        with self.assertRaisesRegex(ValueError, "checksum"):
            bounded_single_zstd(frame, len(raw))

    def test_positive_bounded_real_zstd_and_exact_raw_comparison(self):
        with archive(BASE) as a,archive(CANDIDATE) as b:
            g.verify_inventory(a)
            g.verify_inventory(b,geo_experiment=True)
            self.assertEqual(compare_geo(a,b)["files"],ROWS)
        with archive(replace(CANDIDATE,MANIFEST,manifest_bytes(ROWS)+b"\n")) as b:
            self.assertEqual(verify_geo(b,compressed=True),ROWS)

    def test_default_gate_refuses_compressed_and_even_raw_plus_experiment(self):
        for entries in (CANDIDATE,BASE+[CANDIDATE[-1]]):
            with archive(entries) as z,self.assertRaises(ValueError):g.verify_inventory(z)
        with archive(CANDIDATE+[(f"assets/{RAW[0]}",b"duplicate raw",ZIP_STORED)]) as z,self.assertRaises(ValueError):
            g.verify_inventory(z,geo_experiment=True)

    def test_unsigned_workflow_accepts_tracked_keystore_without_signing_properties(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/experiment-geo-seed.yaml").read_text()
        guards = [line.strip() for line in workflow.splitlines()
                  if line.strip().startswith("[[") and "signing.properties" in line]
        self.assertEqual(len(guards), 2)  # setup and each built APK
        self.assertNotIn("secrets.", workflow)
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            # Filename-only stand-ins: production keystore contents are never read.
            (work / "release.keystore").touch()
            subprocess.run(["git", "init", "-q", str(work)], check=True)
            subprocess.run(["git", "-C", str(work), "-c", "user.name=Fixture",
                            "-c", "user.email=fixture@example.invalid", "commit",
                            "-qm", "fixture", "--allow-empty"], check=True)
            head = subprocess.check_output(["git", "-C", str(work), "rev-parse", "HEAD"], text=True).strip()
            env = {**os.environ, "GITHUB_SHA": head}
            for guard in guards:
                command = "apk=(fixture.apk); " + guard
                self.assertEqual(subprocess.run(["bash", "-c", command], cwd=work, env=env).returncode, 0)
            (work / "signing.properties").touch()
            for guard in guards:
                command = "apk=(fixture.apk); " + guard
                self.assertNotEqual(subprocess.run(["bash", "-c", command], cwd=work, env=env).returncode, 0)

    def test_workflow_all_gradle_invocations_share_external_project_cache(self):
        root = Path(__file__).resolve().parents[1]
        workflow = (root / ".github/workflows/experiment-geo-seed.yaml").read_text()
        args = workflow[workflow.index("args=("):workflow.index("mkdir -p ci-geo-experiment")]
        calls = [line.strip() for line in workflow.splitlines()
                 if line.strip().startswith("./gradlew ")]
        self.assertEqual(len(calls), 2)
        self.assertIn("--dry-run", calls[0])
        self.assertIn("--stacktrace", calls[1])
        # Preserve the full source-change check; don't exclude tracked caches.
        self.assertIn("\n          git diff --exit-code\n", workflow)
        with tempfile.TemporaryDirectory() as directory:
            temp = Path(directory)
            work = temp / "checkout"
            runner = temp / "runner temp"
            work.mkdir()
            runner.mkdir()
            (work / "ci-geo-experiment").mkdir()
            # Exercise actual workflow shell expansions using a recording shim,
            # not claiming to execute Gradle or an Android build.
            shim = work / "gradlew"
            shim.write_text('#!/bin/bash\nprintf "%s\\n" "$@"\n')
            shim.chmod(0o700)
            env = {**os.environ, "RUNNER_TEMP": str(runner)}
            expected = str(runner / "cmfa-geo-project-cache")
            for mode in ("raw", "zstd"):
                for call in calls:
                    command = ('set -euo pipefail; seed=fixture.apk; mode=' + mode +
                               '; tasks=(:app:assembleAlphaRelease); ' + args + '\n' + call)
                    actual = subprocess.check_output(["bash", "-c", command],
                                                     cwd=work, env=env, text=True).splitlines()
                    self.assertEqual(actual.count("--project-cache-dir"), 1)
                    self.assertEqual(actual[actual.index("--project-cache-dir") + 1], expected)
                    self.assertIn("-PcmfaGeoExperimentMode=" + mode, actual)

    def test_gradle_refuses_signing_configuration_only_in_experiment(self):
        source = (Path(__file__).resolve().parents[1] / "build.gradle.kts").read_text()
        guard = source[source.index('require(!(geoSeedExperiment || sizeExperiment) || ('):
                       source.index('val rustRoot')]
        self.assertIn('!file("signing.properties").exists()', guard)
        self.assertNotIn('file("release.keystore")', guard)
        for field in ("store.file", "store.password", "key.alias", "key.password"):
            self.assertIn('"android.injected.signing.' + field + '"', guard)
        for field in ("SIGNING_STORE_PASSWORD", "SIGNING_KEY_ALIAS", "SIGNING_KEY_PASSWORD"):
            self.assertIn('"' + field + '"', guard)
        self.assertIn('providers.gradleProperty(it).isPresent', guard)
        self.assertIn('providers.environmentVariable(it).isPresent', guard)
        # The ordinary release configuration remains controlled by the same file.
        self.assertIn('val keystore = rootProject.file("signing.properties")', source)
        self.assertIn('if (keystore.exists()) {', source)
        self.assertIn('signingConfig = signingConfigs.findByName("release")', source)

    def test_both_ab_cells_reject_v1_and_v2_signature_markers(self):
        for entries, compressed in ((BASE, False), (CANDIDATE, True)):
            with self.subTest(compressed=compressed):
                for name in ("META-INF/fixture.SF", "META-INF/fixture.RSA", "META-INF/SIG-fixture"):
                    with archive(entries + [(name, b"marker", ZIP_STORED)]) as z:
                        with self.assertRaisesRegex(ValueError, "must be unsigned"):
                            g.verify_inventory(z, geo_experiment=compressed)
                with archive(entries) as z:
                    g.verify_inventory(z, geo_experiment=compressed)
                    original = z.fp.getvalue()
                    central = z.start_dir
                # Synthetic signing-block trailer before the ZIP directory; no
                # actual signing key or executable signed APK is needed.
                block = bytes(24) + b"APK Sig Block 42"
                altered = bytearray(original[:central] + block + original[central:])
                eocd = altered.rindex(b"PK\x05\x06")
                struct.pack_into("<I", altered, eocd + 16, central + len(block))
                with ZipFile(io.BytesIO(altered)) as z:
                    g.verify_inventory(z, unsigned=False, geo_experiment=compressed)
                    with self.assertRaisesRegex(ValueError, "must be unsigned"):
                        g.verify_inventory(z, geo_experiment=compressed)

    def test_missing_extra_and_unstored_members_fail(self):
        bad=(CANDIDATE[:-1], CANDIDATE+[(PREFIX+"surprise",b"bad",ZIP_STORED)],
             replace(CANDIDATE,PREFIX+RAW[0]+".zst",STORED[RAW[0]],ZIP_DEFLATED))
        for entries in bad:
            with archive(entries) as z,self.assertRaises(ValueError):verify_geo(z,compressed=True)

    def test_digest_and_schema_must_match(self):
        row=RAW[0]
        for change in ({"raw_bytes":True},{"raw_sha256":"0"*64},{"encoded_bytes":1},{"encoded_sha256":"0"*64}):
            updated={**ROWS,row:{**ROWS[row],**change}}
            with archive(replace(CANDIDATE,MANIFEST,manifest_bytes(updated))) as z,self.assertRaises(ValueError):
                verify_geo(z,compressed=True)
        for bad in (manifest_bytes(ROWS).replace(b'"codec":"zstd"',b'"codec":"zstd","codec":"zstd"'),
                    b" "+manifest_bytes(ROWS)):
            with archive(replace(CANDIDATE,MANIFEST,bad)) as z,self.assertRaises(ValueError):verify_geo(z,compressed=True)

    def test_decoder_rejects_truncated_trailing_concatenated_and_wrong_size(self):
        raw=PAYLOADS[RAW[0]]; enc=STORED[RAW[0]]
        self.assertEqual(bounded_single_zstd(enc,len(raw)),raw)
        for bad, size in ((enc[:-1],len(raw)),(enc+b"a",len(raw)),(enc+enc,len(raw)*2),
                          (enc,len(raw)-1),(enc,33<<20),(b"not zstd",len(raw))):
            with self.subTest(length=len(bad),size=size),self.assertRaises(ValueError):bounded_single_zstd(bad,size)

    def test_a_b_rejects_same_valid_different_raw_and_unrelated_bytes_or_compression(self):
        row=RAW[0]; raw=b"changed but valid"; enc=compress(raw)
        changed=replace(replace(CANDIDATE,PREFIX+row+".zst",enc),MANIFEST,
                        manifest_bytes({**ROWS,row:receipt(raw,enc)}))
        other=NON_GEO[0][0]
        for entries in (changed,replace(CANDIDATE,other,b"changed native bytes"),
                        replace(CANDIDATE,other,NON_GEO[0][1],ZIP_STORED)):
            with archive(BASE) as a,archive(entries) as b,self.assertRaises(ValueError):compare_geo(a,b)

if __name__=="__main__":unittest.main()
