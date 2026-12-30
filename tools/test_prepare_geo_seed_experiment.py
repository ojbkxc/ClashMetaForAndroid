import io
import json
import shutil
import unittest
from pathlib import Path
from tempfile import TemporaryDirectory
from warnings import catch_warnings, simplefilter
from zipfile import ZipFile
from prepare_geo_seed_experiment import SUBDIR, asset_content, read_sources, sha, encode, install_generated
RAW={"geoip.metadb":b"geo-ip-fixture\n"*200,"geosite.dat":b"geo-site-fixture\n"*200}
EXPECTED={name:(len(raw),sha(raw)) for name,raw in RAW.items()}
def source_zip(duplicate=False):
    data=io.BytesIO()
    with catch_warnings():
        simplefilter("ignore",UserWarning)
        with ZipFile(data,"w") as archive:
            for name,raw in RAW.items():archive.writestr("assets/"+name,raw)
            if duplicate:archive.writestr("assets/geoip.metadb",RAW["geoip.metadb"])
    return data.getvalue()
class GeoSeedExperimentTest(unittest.TestCase):
    def test_exact_source_artifact_identity_and_asset_content(self):
        source=source_zip()
        self.assertEqual(read_sources(source,len(source),sha(source),EXPECTED),RAW)
        with self.assertRaises(ValueError):read_sources(source,len(source),"0"*64,EXPECTED)
        with self.assertRaises(ValueError):read_sources(source,len(source),sha(source),dict(EXPECTED,**{"geoip.metadb":(len(RAW["geoip.metadb"]),"0"*64)}))
        duplicate=source_zip(True)
        with self.assertRaises(ValueError):read_sources(duplicate,len(duplicate),sha(duplicate),EXPECTED)
    def test_raw_and_compressed_assets_are_disjoint_and_manifest_canonical(self):
        self.assertEqual(asset_content(RAW,"raw"),RAW)
        if not shutil.which("zstd"):self.fail("zstd CLI required for experimental codec test")
        result=asset_content(RAW,"zstd")
        self.assertEqual(set(result),{SUBDIR+"/manifest.json",SUBDIR+"/geoip.metadb.zst",SUBDIR+"/geosite.dat.zst"})
        manifest=json.loads(result[SUBDIR+"/manifest.json"])
        self.assertEqual(result[SUBDIR+"/manifest.json"],(json.dumps(manifest,sort_keys=True,separators=(",",":"))+"\n").encode())
        self.assertEqual(set(manifest),{"schema_version","codec","files"})
        self.assertEqual((manifest["schema_version"],manifest["codec"]),(1,"zstd"))
        for name,raw in RAW.items():
            encoded=result[SUBDIR+"/"+name+".zst"]
            self.assertEqual(manifest["files"][name],{"raw_bytes":len(raw),"raw_sha256":sha(raw),"encoded_bytes":len(encoded),"encoded_sha256":sha(encoded)})
            self.assertEqual(encoded,encode(raw,"zstd"))
    def test_unknown_mode_or_asset_names_are_rejected(self):
        with self.assertRaises(ValueError):asset_content(RAW,"other")
        with self.assertRaises(ValueError):asset_content(dict(RAW,extra=b"other"),"zstd")
    def test_empty_existing_output_and_exact_retry_never_overwrite_stale_data(self):
        with TemporaryDirectory() as temp:
            root=Path(temp)/"generated"
            root.mkdir()
            install_generated(root,RAW)
            self.assertEqual({file.name:file.read_bytes() for file in root.iterdir()},RAW)
            install_generated(root,RAW)
            with self.assertRaises(ValueError):install_generated(root,dict(RAW,**{"geoip.metadb":b"wrong"}))
            self.assertEqual({file.name:file.read_bytes() for file in root.iterdir()},RAW)
            (root/"stale").write_bytes(b"unexpected")
            with self.assertRaises(ValueError):install_generated(root,RAW)
            self.assertEqual((root/"stale").read_bytes(),b"unexpected")
            for name,value in RAW.items(): self.assertEqual((root/name).read_bytes(),value)
if __name__=="__main__":unittest.main()
