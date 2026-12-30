"""Synthetic Geo-only ZIP fixtures, not executable APKs or successful runtime installs."""
from contextlib import contextmanager
import io
import json
import subprocess
import unittest
from zipfile import ZipFile, ZIP_STORED, ZIP_DEFLATED
from geo_seed_experiment import RAW, PREFIX, MANIFEST, verify_geo, compare_geo, receipt, bounded_single_zstd
from test_pure_rust_apk import g, FIXTURE

PAYLOADS = {"geoip.metadb": b"synthetic /21 ranges " * 97,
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
