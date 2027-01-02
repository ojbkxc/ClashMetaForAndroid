"""Synthetic independent read-only fixture, no release network."""
from dataclasses import replace
import hashlib
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import urllib.error

import sole_full21_readonly_runtime as r
import combined_release_replacement_model as model
import release_asset_roles as roles


def values(variant):
    result={}
    kinds=roles.expected_roles(r.VERSION)
    for name,kind in kinds.items():
        if kind in (roles.Role.GO_APK,roles.Role.RUST_PREVIEW,roles.Role.DESKTOP):
            b=(variant+":"+name).encode()
            result[name]=b
            result[name+".sha256"]=f"{hashlib.sha256(b).hexdigest()}  {name}\n".encode()
    result["SHA256SUMS.txt"]="".join(
        f"{hashlib.sha256(result[n]).hexdigest()}  {n}\n" for n in sorted(result)
        if kinds[n] is roles.Role.DESKTOP).encode()
    return result


class Fixture:
    def __init__(self,root):
        self.root=Path(root)
        self.old=values("old")
        self.new=values("new")
        self.api_bytes=dict(self.old)
        self.public_bytes=dict(self.old)
        raw={"id":900,"tag_name":"v2.0.4","target_commitish":model.SOLE_BASELINE_SOURCE,
             "name":"old fixture","body":"<!-- android-version-code: 200052 -->",
             "draft":False,"prerelease":False,
             "assets":[{"id":i+1,"name":n,"size":len(b),
                        "digest":"sha256:"+hashlib.sha256(b).hexdigest(),"state":"uploaded",
                        "browser_download_url":f"https://github.com/{roles.REPO}/releases/download/v2.0.4/{n}"}
                       for i,(n,b) in enumerate(sorted(self.old.items()))]}
        self.live=model.sole_observed(raw,version=r.VERSION,tag_sha=model.SOLE_BASELINE_SOURCE,
            latest_id=900,listed_release_ids=[900],listed_tag_refs={"refs/tags/v2.0.4":model.SOLE_BASELINE_SOURCE})
        self.backup=self.root/"backup"
        signed=self.root/"signed"
        desktop=self.root/"desktop"
        for path,data in ((self.backup,self.old),
                          (signed,{n:b for n,b in self.new.items() if n in roles.role_names(r.VERSION,"android")}),
                          (desktop,{n:b for n,b in self.new.items() if n in roles.role_names(r.VERSION,"desktop")})):
            path.mkdir()
            for n,b in data.items():
                (path/n).write_bytes(b)
        self.plan=model.plan_sole_replacement(self.live,r.VERSION,200053,r.PRODUCT,self.backup,signed,desktop)
        self.absent_calls=[]
        self.readback_root=self.root/"readback"

    def observe(self):
        return self.live

    def downloads(self,root,present,recheck):
        recheck()
        root.mkdir()
        for kind,values in (("api",self.api_bytes),("public",self.public_bytes)):
            directory=root/kind
            directory.mkdir()
            for n in present:
                (directory/n).write_bytes(values[n])
        recheck()
        return root/"public"

    def absence(self,name):
        roles.need(name not in self.public_bytes,"fixture canonical URL still present")
        self.absent_calls.append(name)

    def readback(self):
        return r.collect_evidence(self.live,self.observe,self.downloads,
                                  self.absence,self.readback_root)

    def remove_index_fixture_only(self):
        name="SHA256SUMS.txt"
        self.live=replace(self.live,release=replace(self.live.release,
            assets=tuple(a for a in self.live.release.assets if a.name!=name)))
        del self.api_bytes[name]
        del self.public_bytes[name]


class Response:
    def __init__(self,url,status=200):
        self.url=url
        self.status=status
    def geturl(self):
        return self.url
    def __enter__(self):
        return self
    def __exit__(self,*args):
        return False


class Opener:
    def __init__(self,code=None,other=False):
        self.code=code
        self.other=other
        self.calls=0
    def open(self,req,timeout):
        self.calls+=1
        url=("https://release-assets.githubusercontent.com/wrong" if self.other
             else req.full_url)
        if self.code:
            raise urllib.error.HTTPError(url,self.code,"fixture",{},None)
        return Response(url)


class ReadbackTest(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.x=Fixture(Path(tmp.name).resolve())
        patcher=patch.object(r,"RELEASE_ID",self.x.live.release.id)
        patcher.start()
        self.addCleanup(patcher.stop)

    def test_complete_21_distinct_api_public_bytes(self):
        result=self.x.readback()
        self.assertEqual(len(result["api"]),21)
        self.assertEqual(result["api"],result["public"])
        self.assertIsNot(result["api"],result["public"])
        self.assertEqual(result["absent"],[])
        self.assertEqual(self.x.absent_calls,[])

    def test_exact_deleted_index_absence_and_present_bytes(self):
        self.x.remove_index_fixture_only()
        result=self.x.readback()
        self.assertEqual(len(result["api"]),20)
        self.assertEqual(result["absent"],["SHA256SUMS.txt"])
        self.assertEqual(self.x.absent_calls,["SHA256SUMS.txt"])

    def test_distinct_public_bytes_or_changed_observation_refused(self):
        self.x.public_bytes["SHA256SUMS.txt"]+=b"wrong"
        with self.assertRaises(roles.Refused):
            self.x.readback()
        bad=replace(self.x.live,latest_id=99999)
        with self.assertRaises(roles.Refused):
            r.collect_evidence(self.x.live,lambda:bad,self.x.downloads,
                               self.x.absence,self.x.readback_root)

    def test_sidecar_content_even_when_measured_refused(self):
        name=next(n for n in self.x.old if n.endswith(".sha256"))
        path=self.x.backup/name
        path.write_bytes(b"bad checksum")
        measured=r.measure(self.x.backup,set(self.x.old))
        with self.assertRaises(roles.Refused):
            r.verify_present_checksums(self.x.backup,measured)

    def test_direct_404_410_only_no_redirected_404_or_uncertainty(self):
        sleep=lambda _:None
        for code in (404,410):
            op=Opener(code)
            r.verify_absent_public("SHA256SUMS.txt",opener=op,sleep_fn=sleep)
            self.assertEqual(op.calls,1)
        for code,other in ((404,True),(403,False),(302,False),(None,False)):
            op=Opener(code,other)
            with self.assertRaises(roles.Refused):
                r.verify_absent_public("SHA256SUMS.txt",opener=op,sleep_fn=sleep)

if __name__=="__main__":
    unittest.main()
