"""Offline signer report, APK payload and release lease tests; no actual signing."""
import importlib.util
import io
from pathlib import Path
import subprocess
import unittest
from unittest.mock import patch
from zipfile import ZipFile

P = Path(__file__).resolve().parents[1] / ".github/scripts/verify-signed-rust-preview.py"
spec = importlib.util.spec_from_file_location("signed_preview_gate", P)
gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(gate)
REPORT = ("Verifies\nVerified using v1 scheme (JAR signing): true\n"
          "Verified using v2 scheme (APK Signature Scheme v2): true\n"
          "Number of signers: 1\nSigner #1 certificate SHA-256 digest: " + gate.SIGNER + "\n")
def zipped(values):
    data=io.BytesIO()
    with ZipFile(data,"w") as z:
        for n,b in values: z.writestr(n,b)
    return ZipFile(io.BytesIO(data.getvalue()))
RAW=[("classes.dex",b"dex"),("lib/arm64-v8a/libmeow_android_ffi.so",b"elf"),
     ("assets/geoip.metadb",b"geo"),("META-INF/other.notice",b"notice")]
SIGN=[("META-INF/MANIFEST.MF",b"manifest"),("META-INF/CERT.SF",b"sf"),("META-INF/CERT.RSA",b"rsa")]

class SignedRustPreviewTest(unittest.TestCase):
    def test_historical_single_signer_and_required_schemes(self):
        self.assertEqual(gate.parse_signature_report(REPORT),gate.SIGNER)
        self.assertEqual(gate.parse_signature_report(REPORT.replace("Signer #1 ","V2 Signer: ")),gate.SIGNER)
        schemes=REPORT.replace("Signer #1 ","V2 Signer: ")+"V3 Signer: certificate SHA-256 digest: "+gate.SIGNER+"\n"
        self.assertEqual(gate.parse_signature_report(schemes),gate.SIGNER)
    def test_wrong_duplicate_mixed_or_unverified_signer_rejected(self):
        for report in (REPORT.replace(gate.SIGNER,"0"*64),REPORT.replace("Signer #1","Signer #2"),
                       REPORT+"Signer #1 certificate SHA-256 digest: "+gate.SIGNER+"\n",
                       REPORT+"V2 Signer: certificate SHA-256 digest: "+gate.SIGNER+"\n",
                       REPORT.replace("Number of signers: 1","Number of signers: 2"),
                       REPORT.replace("scheme (JAR signing): true","scheme (JAR signing): false"),
                       REPORT.replace("scheme (APK Signature Scheme v2): true","scheme (APK Signature Scheme v2): false"),
                       "Verifies\n",REPORT.replace("certificate SHA-256 digest: ","certificate SHA-256 digest: f")):
            with self.subTest(report=report):
                with self.assertRaises(ValueError): gate.parse_signature_report(report)
    def test_verify_tool_must_succeed(self):
        with patch.object(gate.subprocess,"check_output",side_effect=subprocess.CalledProcessError(1,["apksigner"])):
            with self.assertRaises(subprocess.CalledProcessError): gate.verify_signature("synthetic.apk","apksigner")
        with patch.object(gate.subprocess,"check_output",return_value=REPORT) as command:
            self.assertEqual(gate.verify_signature("synthetic.apk","apksigner"),gate.SIGNER)
            self.assertIn("--min-sdk-version",command.call_args.args[0])
    def test_signed_payload_gate_requires_signature_first(self):
        with patch.object(gate,"file_sha",return_value="a"*64), patch.object(gate.pure,"verify") as unsigned, \
             patch.object(gate.pure,"_verify_payload") as signed, patch.object(gate,"verify_signature",side_effect=ValueError("not signed")):
            with self.assertRaises(ValueError):
                gate.verify_preview("source.apk","candidate.apk","aapt2","apksigner","zipalign",200048,"2.0.3","a"*64)
            unsigned.assert_called_once(); signed.assert_not_called()
    def test_payload_equality_excludes_only_verified_signing_records(self):
        with zipped(RAW) as a,zipped(RAW+SIGN) as b:
            self.assertEqual(gate.payload_inventory(a),gate.payload_inventory(b,signed=True))
        changed=RAW[:-1]+[("META-INF/other.notice",b"changed")]
        with zipped(RAW) as a,zipped(changed+SIGN) as b:
            self.assertNotEqual(gate.payload_inventory(a),gate.payload_inventory(b,signed=True))
        with zipped(RAW+SIGN) as a:
            with self.assertRaises(ValueError):gate.payload_inventory(a)
        for records in (SIGN[:-1],SIGN+[("META-INF/OTHER.RSA",b"other")],SIGN[:-1]+[("META-INF/OTHER.RSA",b"other")]):
            with zipped(RAW+records) as a:
                with self.assertRaises(ValueError):gate.payload_inventory(a,signed=True)

class PublicPreviewLeaseTest(unittest.TestCase):
    SOURCE="1"*40
    CONTROLLER="2"*40
    LEASE={"id":51,"name":"Stable Go","tag_name":"v2.0.3","target_commitish":SOURCE,
           "body":"<!-- android-version-code: 200048 -->\nGo notes\n","draft":False,"prerelease":False,
           "assets":[{"id":1,"name":gate.GO_NAME,"size":10,"digest":"sha256:"+"a"*64,"state":"uploaded"},
                     {"id":2,"name":gate.GO_NAME+".sha256","size":98,"digest":"sha256:"+"b"*64,"state":"uploaded"}]}
    def test_source_changes_only_exact_allowlist(self):
        gate.validate_source_paths(self.SOURCE,self.SOURCE,[])
        gate.validate_source_paths(self.SOURCE,self.CONTROLLER,list(gate.PREVIEW_FILES))
        for path in gate.PREVIEW_FILES:gate.validate_source_paths(self.SOURCE,self.CONTROLLER,[path])
        for paths in ([],["app/build.gradle.kts"],list(gate.PREVIEW_FILES)+["app/src/main/res/drawable/icon.png"],[next(iter(gate.PREVIEW_FILES))]*2):
            with self.assertRaises(ValueError):gate.validate_source_paths(self.SOURCE,self.CONTROLLER,paths)
    def test_canonical_public_asset_url_and_redirect_hosts(self):
        for name in (gate.GO_NAME,gate.GO_NAME+".sha256",gate.PUBLIC_NAME,gate.PUBLIC_NAME+".sha256"):
            asset=dict(self.LEASE["assets"][0],name=name,browser_download_url=f"https://github.com/{gate.REPO}/releases/download/v2.0.3/{name}")
            self.assertEqual(gate.public_asset_url(asset),asset["browser_download_url"])
            for url in ("http://github.com/"+name,"https://evil.example/"+name,
                        asset["browser_download_url"]+"?redirect=evil",
                        asset["browser_download_url"].replace("v2.0.3","v2.0.4")):
                with self.assertRaises(ValueError):gate.public_asset_url(dict(asset,browser_download_url=url))
        for url in ("https://github.com/a","https://objects.githubusercontent.com/a?token=x",
                    "https://release-assets.githubusercontent.com/a?sig=fixture"):
            self.assertEqual(gate.allowed_public_https(url),url)
        for url in ("http://github.com/a","https://github.com.evil.example/a",
                    "https://user@github.com/a","https://github.com:444/a","https://github.com/a#frag"):
            with self.assertRaises(ValueError):gate.allowed_public_https(url)

    def test_bounded_public_asset_copy_requires_exact_bytes(self):
        import hashlib
        data=b"fixture-bytes"
        digest="sha256:"+hashlib.sha256(data).hexdigest()
        dst=io.BytesIO()
        gate.copy_verified_asset(io.BytesIO(data),dst,len(data),digest)
        self.assertEqual(dst.getvalue(),data)
        for src,size,sha in ((data[:-1],len(data),digest),(data+b"X",len(data),digest),
                             (data,len(data),"sha256:"+"0"*64),(data,0,digest),
                             (data,gate.pure.MAX_APK+1,digest)):
            with self.assertRaises(ValueError):gate.copy_verified_asset(io.BytesIO(src),io.BytesIO(),size,sha)

    def test_stable_lease_and_notes_preserve_go_updater(self):
        import copy
        lease=self.LEASE
        self.assertEqual(gate.validate_go_lease(lease,self.SOURCE,200048),lease)
        body=gate.preview_notes(lease["body"],200048,self.SOURCE)
        self.assertTrue(body.startswith(lease["body"]))
        self.assertEqual(body.count("<!-- android-version-code: 200048 -->"),1)
        self.assertNotIn("<!-- android-rust",body)
        self.assertNotEqual(gate.PUBLIC_NAME,"cmfa-v2.0.3-rust-pure-alpha-arm64-v8a.apk")
        for changes in ({"target_commitish":"3"*40},{"draft":True},{"body":"<!-- android-version-code: 200047 -->"},
                        {"body":lease["body"]+"<!-- android-rust-version-code: 200048 -->"}):
            with self.assertRaises(ValueError):gate.validate_go_lease(dict(lease,**changes),self.SOURCE,200048)
        changed=copy.deepcopy(lease);changed["assets"].append(dict(changed["assets"][0],id=3))
        with self.assertRaises(ValueError):gate.validate_go_lease(changed,self.SOURCE,200048)
    def test_append_and_owned_rollback_does_not_touch_go_or_unknown(self):
        class Fake(gate.PreviewGitHub):
            def __init__(self,owner):self.events=[];self.owner=owner;self.fail=False;self.repo="repos/"+gate.REPO
            def assert_lease(self,lease,owned,body):
                self.events.append(("lease",[x["id"] for x in owned],body))
                if self.fail:raise ValueError("changed externally")
            def api(self,path,*args,**kwargs):
                self.events.append(("get",path));return self.owner
        a={"id":3,"name":gate.PUBLIC_NAME,"size":12,"digest":"sha256:"+"c"*64,"state":"uploaded"}
        self.assertEqual(gate.expected_release(self.LEASE,[a],self.LEASE["body"])["assets"],self.LEASE["assets"]+[a])
        with self.assertRaises(ValueError):gate.expected_release(self.LEASE,[dict(a,id=1)],self.LEASE["body"])
        api=Fake(a);owned=[a]
        with patch.object(gate.subprocess,"run") as delete:
            api.rollback(self.LEASE,owned)
            delete.assert_called_once()
            self.assertIn("releases/assets/3",delete.call_args.args[0][-2])
            self.assertEqual(owned,[])
        api=Fake(a);api.fail=True
        with patch.object(gate.subprocess,"run") as delete:
            with self.assertRaises(ValueError):api.rollback(self.LEASE,[a])
            delete.assert_not_called()

if __name__=="__main__":unittest.main()
