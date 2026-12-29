import hashlib
import io
import json
import stat
import struct
import unittest
import warnings
import zipfile
from verify_magisk_candidate import ABI, API, MODULE_ID, MODES, Expected, Invalid, verify, elf

E = Expected("2.0.3", 200123, "a"*40, "b"*40)

def fake_elf(*, machine=183, typ=3, load_flags=5, load_align=16384, interp=b"/system/bin/linker64\x00", android=API, pie=True, dep=b"libc.so", stack_flags=6, entry=0x400, textrel=False, runpath=False):
    # No machine code; this fixture only exercises header/dynamic/note validation.
    data = bytearray(0x600)
    ident = b"\x7fELF\x02\x01\x01"+bytes(9)
    strings = b"\x00"+dep+b"\x00"
    dyn = [(1,1),(5,0x300),(10,len(strings)),(0x6ffffffb,0x08000000 if pie else 0)]
    if textrel:
        dyn.append((22,0))
    if runpath:
        dyn.append((29,1))
    dyn.append((0,0))
    note = struct.pack("<III",8,4,1)+b"Android\x00"+struct.pack("<I",android)
    segments = [(1,load_flags,0,0,0,len(data),len(data),load_align), (3,4,0x180,0x180,0,len(interp),len(interp),1), (4,4,0x1c0,0x1c0,0,len(note),len(note),4), (2,6,0x200,0x200,0,16*len(dyn),16*len(dyn),8), (0x6474e551,stack_flags,0,0,0,0,0,16)]
    struct.pack_into("<16sHHIQQQIHHHHHH",data,0,ident,typ,machine,1,entry,64,0,0,64,56,len(segments),0,0,0)
    for i, seg in enumerate(segments):
        struct.pack_into("<IIQQQQQQ",data,64+56*i,*seg)
    data[0x180:0x180+len(interp)] = interp
    data[0x1c0:0x1c0+len(note)] = note
    for i, (tag, val) in enumerate(dyn):
        struct.pack_into("<qQ",data,0x200+16*i,tag,val)
    data[0x300:0x300+len(strings)] = strings
    return bytes(data)

def fixtures(binary=None, changes=None):
    p = {"module.prop":(f"id={MODULE_ID}\nname=fixture\nversion={E.version_name}\nversionCode={E.version_code}\nauthor=fixture\ndescription=review only\n").encode(), "LICENSE":b"Synthetic license fixture.\n", "NOTICE":b"Synthetic notice fixture.\n", "bin/meow":binary if binary is not None else fake_elf()}
    if changes:
        p.update(changes)
    m = {"schemaVersion":1,"moduleId":MODULE_ID,"versionName":E.version_name,"versionCode":E.version_code,"engine":"rust","abi":ABI,"sourceCommit":E.source_commit,"coreCommit":E.core_commit,"minAndroidApi":API,"files":[{"path":name,"sha256":hashlib.sha256(data).hexdigest(),"size":len(data),"mode":MODES[name]} for name,data in p.items()]}
    return p,m

def archive(p=None, m=None, *, modes=None, raw_manifest=None, additions=(), replace=None, compression=zipfile.ZIP_DEFLATED, comment=b""):
    if p is None:
        p,m=fixtures()
    files=dict(p)
    files["manifest.json"] = raw_manifest if raw_manifest is not None else json.dumps(m,separators=(",",":"),ensure_ascii=False).encode()
    records=list(files.items())
    if replace:
        records=[(replace.get(name,name),data) for name,data in records]
    records.extend(additions)
    out=io.BytesIO()
    with warnings.catch_warnings():
        warnings.simplefilter("ignore", UserWarning)
        with zipfile.ZipFile(out,"w",compression=compression) as z:
            z.comment=comment
            for name,data in records:
                info=zipfile.ZipInfo(name,date_time=(1980,1,1,0,0,0))
                mode=(modes or {}).get(name,stat.S_IFREG|int(MODES.get(name,"0644"),8))
                info.create_system=3
                info.external_attr=mode<<16
                info.compress_type=compression
                z.writestr(info,data)
    out.seek(0)
    return out

class CandidateTest(unittest.TestCase):
    def invalid(self, stream, e=E):
        with self.assertRaises(Invalid):
            verify(stream,e)

    def test_review_only_valid_structural_fixtures(self):
        self.assertTrue(verify(archive(),E))
        self.assertTrue(verify(archive(compression=zipfile.ZIP_STORED),E))

    def test_zip_whitelist_duplicate_path_and_privileges(self):
        self.invalid(archive(additions=[("LICENSE",b"duplicate")]))
        self.invalid(archive(additions=[("service.sh",b"not permitted")]))
        for path in ("../LICENSE", "/LICENSE", "foo\\LICENSE", "license", "./LICENSE"):
            self.invalid(archive(replace={"LICENSE":path}))
        self.invalid(archive(modes={"LICENSE":stat.S_IFLNK|0o644}))
        self.invalid(archive(modes={"bin/meow":stat.S_IFREG|0o4755}))
        self.invalid(archive(modes={"bin/meow":stat.S_IFREG|0o644}))
        self.invalid(archive(comment=b"trailing comment"))
        self.invalid(io.BytesIO(b"leading"+archive().getvalue()))
        self.invalid(io.BytesIO(archive().getvalue()+b"trailing"))

    def test_zip_local_metadata_and_crc_do_not_depend_on_manifest(self):
        raw=bytearray(archive(compression=zipfile.ZIP_STORED).getvalue())
        changed=bytearray(raw); changed[30] ^= 1
        self.invalid(io.BytesIO(changed))
        changed=bytearray(raw); changed[30+len("module.prop")] ^= 1
        self.invalid(io.BytesIO(changed))
        changed=bytearray(raw); changed[-6] ^= 1
        self.invalid(io.BytesIO(changed))

    def test_manifest_exact_identity_schema_hash_and_type(self):
        for field,value in (("schemaVersion",True),("versionName","02.0.3"),("versionCode",True),("sourceCommit","c"*40),("abi","armeabi-v7a"),("engine","go"),("minAndroidApi",19),("unknown",True)):
            p,m=fixtures(); m[field]=value
            self.invalid(archive(p,m))
        for field,value in (("sha256","0"*64),("size",True),("mode","0755"),("path","../module.prop")):
            p,m=fixtures(); m["files"][0][field]=value
            self.invalid(archive(p,m))
        p,m=fixtures(); m["files"][1]=dict(m["files"][0])
        self.invalid(archive(p,m))
        p,m=fixtures(); blob=json.dumps(m,separators=(",",":")).replace('"schemaVersion":1','"schemaVersion":1,"schemaVersion":1',1).encode()
        self.invalid(archive(p,m,raw_manifest=blob))
        self.invalid(archive(),Expected("2.0.4",200123,E.source_commit,E.core_commit))
        p,m=fixtures(changes={"module.prop":b"id=wrong\nname=n\nversion=2.0.3\nversionCode=200123\nauthor=a\ndescription=d\n"})
        self.invalid(archive(p,m))
        p,m=fixtures(changes={"LICENSE":b"x"*262145})
        self.invalid(archive(p,m))

    def test_standalone_cli_api24_does_not_change_review_only_archive(self):
        self.assertEqual(elf(fake_elf(android=24), expected_api=24), ["libc.so"])
        for actual in (21, 23, 25):
            with self.assertRaises(Invalid):
                elf(fake_elf(android=actual), expected_api=24)
        for expected in (True, 0, 20, 25):
            with self.assertRaises(Invalid):
                elf(fake_elf(android=24), expected_api=expected)
        p,m=fixtures(fake_elf(android=24))
        self.invalid(archive(p,m))
        m["minAndroidApi"]=24
        self.invalid(archive(p,m))
        self.assertTrue(verify(archive(), E))
        for dep in (b"libc++_shared.so",b"libstdc++.so"):
            with self.assertRaises(Invalid):
                elf(fake_elf(android=24,dep=dep), expected_api=24)

    def test_elf_arch_exec_linker_note_dependencies_and_permissions(self):
        for kwargs in ({"machine":62},{"typ":2},{"entry":0},{"entry":0x700},{"load_flags":7},{"load_align":4096},{"interp":b"/lib64/ld-linux-aarch64.so.1\x00"},{"android":28},{"pie":False},{"dep":b"libforeign.so"},{"stack_flags":7},{"textrel":True},{"runpath":True}):
            p,m=fixtures(fake_elf(**kwargs))
            with self.subTest(kwargs=kwargs):
                self.invalid(archive(p,m))
        p,m=fixtures(b"not ELF")
        self.invalid(archive(p,m))

if __name__ == '__main__':
    unittest.main()
