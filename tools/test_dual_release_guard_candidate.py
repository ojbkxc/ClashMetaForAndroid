import copy
import hashlib
import json
import tempfile
import unittest
from pathlib import Path
from dataclasses import replace
import dual_release_guard_candidate as g

# Exact public release metadata fixture, only reviewed release fields.
OLD_RAW = json.loads("{\"id\":504210049,\"name\":\"蓝星网络 v2.0.3\",\"tag_name\":\"v2.0.3\",\"target_commitish\":\"58990338a3ce1a1eb9c546afd4cb53c6d56253ff\",\"body\":\"<!-- android-version-code: 200048 -->\\n\\n## 蓝星网络 v2.0.3\\nAndroid ARM64 · com.lxseek.alpha · 200048\\n\\n- Android 桌面图标改用原始半透明 PNG，避免自适应图标的背景合成；应用内品牌原图不变。\\n- 首页「检测出口 IP」精简为「出口 IP」，检测逻辑不变。\\n- 首页未登录时头像入口只显示品牌图标，点击仍进入登录；已登录账户及余额不变。\\n- 正式版沿用 Go/Mihomo 内核，原包名、ARM64 与历史签名不变，支持覆盖安装。\\n\\n\\n## Rust Android 手动试用版\\n\\n- Android ARM64 · v2.0.3 · 200048 · 源码 58990338a3ce\\n- 这是手动下载的纯 Rust 试用包，Go 正式 APK 和自动更新保持不变。\\n- 与 Go 版包名相同，不能同时安装；安装前请断开 VPN、暂时关闭开机自启动并备份设置。尚未完成真机全功能验收；部分旧配置和本地补充分流暂不兼容，不应清空原设置。\\n\",\"draft\":false,\"prerelease\":false,\"immutable\":false,\"author\":{\"id\":41898282,\"login\":\"github-actions[bot]\"},\"assets\":[{\"id\":972789017,\"name\":\"cmfa-v2.0.3-alpha-arm64-v8a.apk\",\"size\":26055951,\"digest\":\"sha256:438610ad690d74fc027024533a6e604835d766716a789965d6465ebcd966a93e\",\"state\":\"uploaded\",\"uploader\":{\"id\":41898282,\"login\":\"github-actions[bot]\"}},{\"id\":972789020,\"name\":\"cmfa-v2.0.3-alpha-arm64-v8a.apk.sha256\",\"size\":98,\"digest\":\"sha256:fec4f90f616063a4e1a6407ea5638f340422e7ceaa1a3df2265e7207a17b5bcd\",\"state\":\"uploaded\",\"uploader\":{\"id\":41898282,\"login\":\"github-actions[bot]\"}},{\"id\":972937044,\"name\":\"cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk\",\"size\":25860573,\"digest\":\"sha256:d58fee87f240a71cb381cee4f4244ffef1cb2ae016ec079681b2ec5209dfb8a6\",\"state\":\"uploaded\",\"uploader\":{\"id\":41898282,\"login\":\"github-actions[bot]\"}},{\"id\":972937687,\"name\":\"cmfa-v2.0.3-rust-pure-alpha-arm64-v8a-manual-preview.apk.sha256\",\"size\":123,\"digest\":\"sha256:11deabdc33a6581ebf234724768b9fe56ad68d4f51cdbcdce2ad90987b6e9958\",\"state\":\"uploaded\",\"uploader\":{\"id\":41898282,\"login\":\"github-actions[bot]\"}}]}")
SOURCE = "a"*40
STAGED_NAME = "staged-123-1"
NEW_CODE = 200049
NOTES = f"<!-- android-version-code: {NEW_CODE} -->\n\n## Rust Android 手动试用版\n\nsource {SOURCE[:12]}"

def fixtures():
    old=g.old_lease(g.metadata(OLD_RAW))
    staged=replace(old,id=99999901,tag=STAGED_NAME,target=SOURCE,body=NOTES,draft=True,
                   assets=tuple(sorted(replace(a,id=99999910+i,digest=hashlib.sha256(a.name.encode()).hexdigest()) for i,a in enumerate(old.assets))))
    lease=g.Lease(old,staged,SOURCE,NEW_CODE,STAGED_NAME)
    recovery=replace(old,id=99999902,tag=STAGED_NAME+"-rollback",draft=True,
                     assets=tuple(sorted(replace(a,id=99999920+i) for i,a in enumerate(old.assets))))
    return lease,recovery

def obs(l,rows,tag=None,latest=None,**kw):
    return g.Observation(SOURCE,tag or g.OLD_SOURCE,None,tuple(rows),latest,**kw)

class Guard(unittest.TestCase):
    def test_exact_public_lease(self):
        self.assertEqual(g.old_lease(g.metadata(OLD_RAW)).assets,g.OLD_ASSETS)
        for field,val in (("id",1),("body",OLD_RAW["body"]+"x"),("target_commitish","b"*40),
                          ("draft",True),("immutable",True),("name","different"),("prerelease",True),
                          ("tag_name","v2.0.4"),("author",{"id":1,"login":"someone-else"})):
            r=copy.deepcopy(OLD_RAW);r[field]=val
            with self.subTest(field=field), self.assertRaises(g.Refused): g.old_lease(g.metadata(r))
        for field,val in (("id",99),("size",1),("digest","sha256:"+"0"*64),("state","starter"),
                          ("name","unrelated"),("uploader",{"id":1,"login":"someone-else"})):
            r=copy.deepcopy(OLD_RAW);r["assets"][0][field]=val
            with self.subTest(field=field), self.assertRaises(g.Refused): g.old_lease(g.metadata(r))
        for rows in (OLD_RAW["assets"][:-1],OLD_RAW["assets"]+[OLD_RAW["assets"][0]]):
            with self.assertRaises(g.Refused): g.metadata(dict(OLD_RAW,assets=rows))

    def test_publish_exact_four_transition(self):
        l,r=fixtures()
        self.assertTrue(g.pre_stage(l.old,r,obs(l,[l.old,r],latest=l.old.id),SOURCE,STAGED_NAME))
        for refs in ((None,None),(SOURCE,g.OLD_SOURCE)):
            o=replace(obs(l,[l.old,l.staged,r],latest=l.old.id),staging_tag=refs[0],recovery_tag=refs[1])
            self.assertEqual(g.next_publish(l,o,r),("delete_release",l.old.id))
        self.assertEqual(g.next_publish(l,obs(l,[l.staged,r]),r),("tag_cas",g.OLD_SOURCE,SOURCE))
        self.assertEqual(g.next_publish(l,obs(l,[l.staged,r],tag=SOURCE),r),("publish_draft",l.staged.id))
        public=obs(l,[l.published,r],tag=SOURCE,latest=l.published.id)
        self.assertEqual(g.next_publish(l,public,r),("verify_public",l.published.id))
        self.assertEqual(g.next_publish(l,public,r,committed=True),("delete_release",r.id))
        clean=obs(l,[l.published],tag=SOURCE,latest=l.published.id)
        self.assertEqual(g.next_publish(l,replace(clean,recovery_tag=g.OLD_SOURCE),r,committed=True),
                         ("remove_staging_ref_cas",r.tag,g.OLD_SOURCE))
        self.assertEqual(g.next_publish(l,replace(clean,staging_tag=SOURCE),r,committed=True),
                         ("remove_staging_ref_cas",STAGED_NAME,SOURCE))
        self.assertEqual(g.next_publish(l,clean,r,committed=True),("complete",l.published.id))
        with self.assertRaises(g.Refused):g.next_publish(l,clean,r) # recovery vanished before commit
        with self.assertRaises(g.Refused):g.next_rollback(l,clean,r)

    def test_stale_or_edited_stop(self):
        l,r=fixtures();o=obs(l,[l.old,l.staged,r],latest=l.old.id)
        variant=[replace(o,main="b"*40),replace(o,tag="b"*40),replace(o,releases=(l.old,l.staged)),
                 replace(o,releases=(l.old,l.staged,r,r)),replace(o,releases=(l.old,l.staged)),
                 replace(o,releases=(l.old,replace(l.staged,body=l.staged.body+"external edit"),r)),
                 replace(o,releases=(l.old,l.staged,replace(r,body=r.body+"external edit"))),
                 replace(o,releases=(replace(l.old,assets=tuple(sorted(replace(a,id=a.id+1) for a in l.old.assets))),l.staged,r)),
                 replace(o,latest=99),replace(o,staging_tag="b"*40),replace(o,unexpected_v204=True),
                 replace(o,recovery_tag=SOURCE)]
        for value in variant:
            with self.subTest(value=value),self.assertRaises(g.Refused):g.next_publish(l,value,r)
        for value in (replace(r,body=r.body+"x"),replace(r,id=l.old.id),replace(r,tag="bad"),
                      replace(r,assets=l.old.assets)):
            with self.assertRaises(g.Refused):g.pre_stage(l.old,value,obs(l,[l.old,r],latest=l.old.id),SOURCE,STAGED_NAME)

    def test_rollback_pre_retire(self):
        l,r=fixtures()
        self.assertEqual(g.next_rollback(l,obs(l,[l.old,l.staged,r],latest=l.old.id),r),("delete_release",l.staged.id))
        self.assertEqual(g.next_rollback(l,obs(l,[l.old,r],latest=l.old.id),r),("delete_release",r.id))
        self.assertEqual(g.next_rollback(l,replace(obs(l,[l.old],latest=l.old.id),recovery_tag=g.OLD_SOURCE),r),
                         ("remove_staging_ref_cas",r.tag,g.OLD_SOURCE))
        self.assertEqual(g.next_rollback(l,replace(obs(l,[l.old],latest=l.old.id),staging_tag=SOURCE),r),("remove_staging_ref_cas",STAGED_NAME,SOURCE))
        self.assertEqual(g.next_rollback(l,obs(l,[l.old],latest=l.old.id),r),("done_old",l.old.id))

    def test_restore_after_retire_or_publish(self):
        l,r=fixtures()
        for tag in (SOURCE,g.OLD_SOURCE):
            self.assertEqual(g.next_rollback(l,obs(l,[l.staged,r],tag=tag),r),("delete_release",l.staged.id))
            with self.assertRaises(g.Refused):g.next_rollback(l,obs(l,[],tag=tag),r)
        self.assertEqual(g.next_rollback(l,obs(l,[l.published,r],tag=SOURCE,latest=l.published.id),r),("delete_release",l.published.id))
        self.assertEqual(g.next_rollback(l,obs(l,[r],tag=SOURCE),r),("tag_cas",SOURCE,g.OLD_SOURCE))
        self.assertEqual(g.next_rollback(l,obs(l,[r]),r),("publish_recovery",r.id))
        restored=replace(r,tag=g.TAG,draft=False)
        self.assertEqual(g.next_rollback(l,replace(obs(l,[restored],latest=r.id),recovery_tag=g.OLD_SOURCE),r),
                         ("remove_staging_ref_cas",r.tag,g.OLD_SOURCE))
        self.assertEqual(g.next_rollback(l,obs(l,[restored],latest=r.id),r),("done_restored",r.id))

    def test_rollback_refuses_edits_missing_fields_and_extra_assets(self):
        l,r=fixtures()
        o=obs(l,[l.published,r],tag=SOURCE,latest=l.published.id)
        for value in [replace(r,body=r.body+"x"),replace(r,target=SOURCE),replace(r,id=l.staged.id),
                      replace(r,assets=tuple(sorted(replace(a,digest="0"*64) for a in r.assets)))]:
            with self.assertRaises(g.Refused):g.next_rollback(l,o,value)
        for value in [replace(o,releases=(replace(l.published,body=l.published.body+"x"),r)),
                      replace(o,releases=(l.published,r,l.old)),replace(o,tag="c"*40),
                      replace(o,recovery_tag="b"*40),replace(o,latest=123),
                      replace(o,releases=(l.published,))]:
            with self.assertRaises(g.Refused):g.next_rollback(l,value,r)

    def test_version_marker_and_source(self):
        l,_=fixtures()
        for code in (200048,200047,True,2100000001):
            with self.assertRaises(g.Refused):replace(l,new_code=code)
        for new_body in (NOTES+"\n<!-- android-version-code: 200049 -->",NOTES.replace("Rust Android 手动试用版","Rust正式版"),
                         NOTES.replace(SOURCE[:12],"b"*12),NOTES.replace("200049","200048")):
            with self.assertRaises(g.Refused):replace(l,staged=replace(l.staged,body=new_body))

class ArtifactBytes(unittest.TestCase):
    def test_exact_four_files_and_canonical_sidecars(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp)
            for name in (g.GO,g.RUST):
                p=d/name;p.write_bytes(name.encode())
                (d/(name+".sha256")).write_text(f"{hashlib.sha256(p.read_bytes()).hexdigest()}  {name}\n",encoding="ascii")
            inv=g.measured_files(d)
            self.assertEqual(set(inv),g.NAMES)
            # No unrelated files, wrong sidecar, symlink, or tampered bytes.
            p=d/"unexpected";p.write_bytes(b"x")
            with self.assertRaises(g.Refused):g.measured_files(d)
            p.unlink()
            (d/g.GO).write_bytes(b"modified")
            with self.assertRaises(g.Refused):g.measured_files(d)
            (d/g.GO).unlink();(d/g.GO).symlink_to(d/g.RUST)
            with self.assertRaises(g.Refused):g.measured_files(d)

if __name__=="__main__": unittest.main()
