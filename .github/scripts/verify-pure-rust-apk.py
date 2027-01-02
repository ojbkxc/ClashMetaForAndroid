#!/usr/bin/env python3
"""Experimental unsigned pure Rust APK closure gate; no Go runtime or fallback."""
import argparse
import importlib.util
from pathlib import Path
import re
import shutil
import stat
import struct
import subprocess
import sys
import tempfile
from zipfile import BadZipFile, ZipFile

ROOT = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from build_meow_ffi import check_elf, API


def module(name):
    spec = importlib.util.spec_from_file_location(name, Path(__file__).with_name(name + ".py"))
    result = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = result
    spec.loader.exec_module(result)
    return result


globe = module("verify-home-globe-apk")
dex_gate = module("verify-purpose-serializer")
engine_gate = module("verify-engine-apk")
APK_ENGINE = "com.lxseek.alpha.CORE_ENGINE"
APK_PACKAGING = "com.lxseek.alpha.CORE_PACKAGING"
NATIVE = "lib/arm64-v8a/libmeow_android_ffi.so"
RUST_GEO = ("assets/country.mmdb", "assets/geosite.dat")
MEOW = "Lio/github/madeye/meow/core/MeowCore;"
MEOW_JNI = "Java_io_github_madeye_meow_core_MeowCore_"
LEGACY_BRIDGE = "Lcom/github/kr328/clash/core/bridge/Bridge;"
LEGACY_JNI = "Java_com_github_kr328_clash_core_bridge_Bridge_"
SYSTEM = "Ljava/lang/System;"
S = "Ljava/lang/String;"
REQUIRED_NATIVE = {
    "nativeProfile": ("[B", ("I", "[B", "[B")),
    "nativeInit": ("V", ()),
    "nativeApiSecret": (S, ()),
    "nativeGetDownloadTraffic": ("J", ()),
    "nativeGetUploadTraffic": ("J", ()),
    "nativeIsRunning": ("Z", ()),
    "nativeResetOutbound": ("V", (S,)),
    "nativeSetHomeDir": ("V", (S,)),
    "nativeSetSystemDns": ("V", ("[" + S,)),
    "nativeStartEngine": ("I", (S, S, S, "Z", "Z", "Z", "[" + S)),
    "nativeStartTun2Socks": ("I", ("Ljava/lang/Object;", "I", "I")),
    "nativeStartTunWithPurpose": ("I", ("Ljava/lang/Object;", "I", "I", S)),
    "nativeStopEngine": ("V", ()),
    "nativeTunIpv6": ("Z", ()),
    "nativeValidateConfig": ("I", (S,)),
    "nativeVersion": (S, ()),
}
GO_BYTES = (b"\xff Go buildinf:", b"runtime.morestack", b"runtime.main", b"_cgoexp_",
            b"crosscall2", b".note.go.buildid", b".gopclntab", b".go.buildinfo",
            b"queryGoRankingHistoryCombined", LEGACY_JNI.encode())
GO_SYMBOL = re.compile(r"^(?:_cgo(?:_|exp_)|x_cgo_|crosscall2(?:$|_)|runtime\.|GoString(?:N)?$|go:buildid|queryGoRankingHistoryCombined$|"
                       + re.escape(LEGACY_JNI) + r")")
MAX_MEMBER = 96 << 20
MAX_APK = 128 << 20
MAX_INFLATED = 192 << 20
DEX_NAME = re.compile(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex")


def require(value, reason):
    if not value:
        raise ValueError(reason)


def manifest_markers(tree):
    """AAPT2 XML with direct application metadata, not raw string-pool hits."""
    stack = []
    records = []
    attrs = re.compile(r"^\s*A:\s+(?:http://schemas.android.com/apk/res/android:|android:)(name|value)"
                       r"\(0x[0-9a-fA-F]+\)=(.*)$")
    for line in tree.splitlines():
        node = re.match(r"^(\s*)E:\s+(\S+)", line)
        if node:
            depth, tag = len(node[1]), node[2]
            while stack and stack[-1][0] >= depth:
                stack.pop()
            rec = (depth, tag, tuple(row[1] for row in stack), {})
            stack.append(rec)
            records.append(rec)
        elif stack and (match := attrs.match(line)):
            key, val = match.groups()
            require(key not in stack[-1][3], "duplicate manifest attribute")
            stack[-1][3][key] = val
    require(sum(r[1]=="application" and r[2]==("manifest",) for r in records)==1,
            "expected one application manifest element")

    def literal(value):
        m = re.fullmatch(r'"([^"]+)"(?: \(Raw: "\1"\))?', value or "")
        return m[1] if m else None

    for key, expected in ((APK_ENGINE, "rust"), (APK_PACKAGING, "rust-pure")):
        hits = [r for r in records if r[1]=="meta-data" and literal(r[3].get("name"))==key]
        require(len(hits)==1 and hits[0][2]==("manifest","application")
                and literal(hits[0][3].get("value"))==expected,
                "missing, duplicate or misplaced pure Rust manifest identity: "+key)


def verify_manifest(badging, tree, code, version):
    rows = re.findall(r"(?m)^package: name='([^']+)' versionCode='([^']+)' versionName='([^']+)'(?: |$)", badging)
    require(rows == [(globe.APK_PACKAGE, str(code), version)], "pure Rust package/version mismatch")
    require(re.findall(r"(?m)^native-code: (.+)$",badging)==["'arm64-v8a'"], "pure Rust ABI mismatch")
    manifest_markers(tree)


def verify_inventory(z, *, unsigned=True, geo_experiment=False):
    infos=z.infolist()
    names=[i.filename for i in infos]
    require(len(names)==len(set(names)) and len(names)<=4096, "duplicate or oversized APK inventory")
    require(sum(i.file_size for i in infos)<=MAX_INFLATED, "oversized expanded APK")
    for i in infos:
        n=i.filename
        parts=n.rstrip("/").split("/")
        require(n==i.orig_filename and not n.startswith("/") and "\\" not in n
                and all(part and part not in (".","..") for part in parts)
                and not stat.S_ISLNK(i.external_attr>>16)
                and i.file_size<=MAX_MEMBER, "unsafe APK member")
        if i.is_dir():
            continue
        if n.startswith("lib/") or n.lower().endswith((".so",".a",".apk",".aar",".jar",".zip")):
            require(n==NATIVE, "unexpected packaged native or nested artifact: "+n)
        if n.lower().endswith(".dex"):
            require(DEX_NAME.fullmatch(n), "unexpected DEX location")
        with z.open(i) as f:
            head=f.read(8)
        if n==NATIVE:
            require(head.startswith(b"\x7fELF"), "Meow shared library missing ELF marker")
        else:
            require(not head.startswith((b"\x7fELF",b"!<arch>\n",b"PK\x03\x04",b"PK\x05\x06")),
                    "embedded native/archive payload")
            if head.startswith(b"dex\n"):
                require(DEX_NAME.fullmatch(n), "hidden DEX payload")
    require(names.count(NATIVE)==1 and any(DEX_NAME.fullmatch(n) for n in names), "missing Meow or DEX")
    require("assets/geoip.metadb" not in names, "unexpected legacy Geo database")
    geo_files = None
    if geo_experiment:
        from geo_seed_experiment import verify_geo
        geo_files = verify_geo(z, compressed=True)
    else:
        for n in RUST_GEO:
            require(n in names and z.getinfo(n).file_size>0, "missing offline data asset")
        require(not any(n.startswith("assets/geo-seed-experiment/") for n in names),
                "unexpected experimental Geo assets in ordinary APK")
    for n in engine_gate.NOTICES:
        expected=ROOT/"core/src/rust"/n.rsplit("/",1)[1]
        require(n in names and z.read(n)==expected.read_bytes(), "pinned Rust notice mismatch")
    require(z.testzip() is None,"APK CRC failed")
    if unsigned:
        require(not any(re.fullmatch(r"META-INF/(?:[^/]+\.(?:SF|RSA|DSA|EC)|SIG-[^/]+)",n,re.I) for n in names),
                "experimental APK must be unsigned")
        z.fp.seek(z.start_dir-16)
        require(z.fp.read(16)!=b"APK Sig Block 42","experimental APK must be unsigned")
    return geo_files


class PureDex(dex_gate.Dex):
    def declared(self):
        """Yield native definitions, class identities, and legacy Bridge code items."""
        for i in range(self.u32(0x60)):
            off=self.item(0x60,i,32)
            klass=self.type(self.u32(off))
            cur=self.u32(off+24)
            methods=[]
            if cur:
                counts=[]
                for _ in range(4):
                    c,cur=self.uleb(cur)
                    counts.append(c)
                for c in counts[:2]:
                    for _ in range(c):
                        _,cur=self.uleb(cur)
                        _,cur=self.uleb(cur)
                for c in counts[2:]:
                    member=0
                    for _ in range(c):
                        delta,cur=self.uleb(cur)
                        member+=delta
                        flags,cur=self.uleb(cur)
                        code,cur=self.uleb(cur)
                        if flags&0x100 or klass==LEGACY_BRIDGE:
                            owner,name,result,args=self.method(member)
                            require(owner==klass,"DEX method owner mismatch")
                            if flags&0x100:
                                require(code==0 and not flags&0x400,"invalid native DEX definition")
                            methods.append((name,result,args,flags,code))
            yield klass,methods

    def legacy_load_reference(self, code):
        # Conservative scan of only the legacy Bridge code items. A matching
        # direct invoke-static(/range) operand is a rejection, even if an
        # obfuscator leaves the obsolete branch unreachable. Not a verifier of
        # arbitrary reflection, dynamic downloads, or all bytecode behavior.
        if code==0:
            return False
        count=self.u32(code+12)
        require(0<count and code+16+count*2<=len(self.data),"invalid legacy Bridge code")
        if not hasattr(self, "_loader_ids"):
            self._loader_ids={i for i in range(self.u32(0x58))
                              if (m:=self.method(i))[0]==SYSTEM and m[1] in ("load","loadLibrary")}
        loaders=self._loader_ids
        words=struct.unpack_from("<"+"H"*count,self.data,code+16)
        return any(w&255 in (0x71,0x77) and operand in loaders for w,operand in zip(words,words[1:]))


def verify_dex(z, *, geo_decoder=False):
    native={}
    seen=set()
    views=[]
    for n in z.namelist():
        if not DEX_NAME.fullmatch(n):
            continue
        data=z.read(n)
        d=PureDex(data)
        views.extend(globe.GlobeDex(data).view_constructors())
        for klass, methods in d.declared():
            require(klass not in seen,"duplicate DEX class")
            seen.add(klass)
            for name,result,args,flags,code in methods:
                if flags&0x100:
                    require(klass==MEOW,"unexpected native DEX owner (possible Go bridge): "+klass)
                    require(name not in native and re.fullmatch(r"[A-Za-z][A-Za-z0-9]*",name),
                            "overloaded/unrecognized JNI method")
                    native[name]=(result,args)
                elif klass==LEGACY_BRIDGE:
                    require(not d.legacy_load_reference(code),"legacy Bridge still references native loader")
    require(all(native.get(k)==v for k,v in REQUIRED_NATIVE.items()), "missing required Meow JNI definition")
    if geo_decoder:
        require(native.get("nativeDecodeGeoSeed")==("I",("I","I","J","J",S,"J",S)),
                "missing or wrong Geo decoder JNI definition")
    else:
        require("nativeDecodeGeoSeed" not in native,
                "unexpected experimental Geo decoder in ordinary DEX")
    require(len(views)==1 and views[0][0]&0x601==1 and views[0][1]==[True],
            "missing concrete globe inflation constructor")
    return set(MEOW_JNI + n for n in native)


def android_api(data):
    """PT_NOTE Android SDK identity, independent of section names/stripping."""
    phoff=struct.unpack_from("<Q",data,32)[0]
    phsize,phnum=struct.unpack_from("<HH",data,54)
    found=[]
    for i in range(phnum):
        typ,_,off,_,_,size,_,_=struct.unpack_from("<IIQQQQQQ",data,phoff+i*phsize)
        if typ!=4:
            continue
        end=off+size
        require(end<=len(data),"ELF note bounds")
        while off<end:
            require(end-off>=12,"truncated ELF note")
            ns,ds,nt=struct.unpack_from("<III",data,off)
            off+=12
            desc=off+((ns+3)&~3)
            nxt=desc+((ds+3)&~3)
            require(nxt<=end,"invalid ELF note")
            if nt==1 and data[off:off+ns]==b"Android\0":
                require(ds>=4,"short Android ELF note")
                found.append(struct.unpack_from("<I",data,desc)[0])
            off=nxt
    require(found==[API], "Meow minimum Android API mismatch")


def check_no_go(data, sections, notes, dynamic, symbols):
    require(not any(marker in data for marker in GO_BYTES),"Go build/runtime marker in native bytes")
    require(not re.search(r"\.note\.go(?:\.|\s)|\.go\.(?:buildinfo|fipsinfo|module)|\.gopclntab|\.gosymtab",sections),
            "Go runtime ELF section")
    require(not re.search(r"\bGO BUILDID\b",notes,re.I),"Go ELF build note")
    require(not re.search(r"\((?:RPATH|RUNPATH|TEXTREL)\)",dynamic),"native dynamic loader path/text relocation")
    needed=re.findall(r"\(NEEDED\).*?\[([^]]+)\]",dynamic)
    require(len(needed)==len(set(needed)) and {"libc.so","libdl.so","libm.so","liblog.so"}<=set(needed)
            and set(needed)<={"libc.so","libdl.so","libm.so","liblog.so","libandroid.so","libz.so"},
            "non-platform native dependency")
    exports=set()
    for line in symbols.splitlines():
        c=line.split()
        if len(c)<8 or not c[0].endswith(":"):
            continue
        name=c[7].split("@",1)[0]
        require(not GO_SYMBOL.search(name),"Go runtime/JNI symbol")
        if c[3:6]==["FUNC","GLOBAL","DEFAULT"] and c[6]!="UND":
            exports.add(name)
        if name.startswith("Java_"):
            require(name.startswith(MEOW_JNI),"unexpected native JNI symbol owner")
    return exports


def verify_native(z, jni, *, geo_decoder=False):
    with tempfile.TemporaryDirectory() as d:
        p=Path(d)/Path(NATIVE).name
        with z.open(NATIVE) as src,p.open("wb") as dst:
            shutil.copyfileobj(src,dst)
        check_elf(p,"readelf",pure_profile=True,geo_seed_experiment=geo_decoder)
        data=p.read_bytes()
        android_api(data)
        def dump(*args):
            return subprocess.check_output(["readelf","--wide",*args,str(p)],text=True)
        exports=check_no_go(data,dump("--section-headers"),dump("--notes"),dump("--dynamic"),
                            dump("--dyn-syms","--syms"))
        require((MEOW_JNI+"nativeDecodeGeoSeed" in exports)==geo_decoder,
                "experimental Geo decoder ELF symbol does not match build mode")
        require(jni<=exports,"DEX native method does not have actual Meow JNI export")


def _verify_payload(apk,aapt2,code,version, *, unsigned, geo_experiment=None, geo_decoder=False):
    require(Path(apk).stat().st_size<=MAX_APK,"oversized APK")
    def dump(*args):
        return subprocess.check_output([str(aapt2),"dump",*args],text=True)
    verify_manifest(dump("badging",str(apk)),dump("xmltree",str(apk),"--file","AndroidManifest.xml"),code,version)
    with ZipFile(apk) as z:
        if geo_experiment is None:
            # CI/signing use a deterministic policy, independent of untrusted APK names.
            geo_experiment = code >= 200052 and not geo_decoder
        files = verify_inventory(z, unsigned=unsigned, geo_experiment=geo_experiment)
        if geo_experiment:
            from prepare_geo_seed_experiment import SOURCE_FILES
            require({name: (v["raw_bytes"], v["raw_sha256"]) for name, v in files.items()} == SOURCE_FILES,
                    "Geo seed differs from pinned databases")
        native=verify_dex(z, geo_decoder=geo_decoder or geo_experiment)
        verify_native(z,native,geo_decoder=geo_decoder or geo_experiment)
        records=globe.parse_resources(dump("resources",str(apk)))
        globe.verify_texture(z,records)
        globe.verify_layout(z,records,lambda p:dump("xmltree",str(apk),"--file",p))
    require(not dex_gate.verify(apk) and not dex_gate.verify_connection_wire(apk),
            "purpose/connection serializer/CREATOR regression")
    require(not module("verify-app-policy-serializer").verify(apk),"app policy serializer regression")
    require(not dex_gate.verify_traffic_history_wire(apk), "traffic history wire serializer regression")


def verify(apk,aapt2,code,version, *, geo_experiment=None, geo_decoder=False):
    _verify_payload(apk,aapt2,code,version,unsigned=True,geo_experiment=geo_experiment,geo_decoder=geo_decoder)
    print("PASS: experimental unsigned pure Rust APK packaging/ABI/DEX/JNI/globe gate; not protocol parity or device proof")


if __name__=="__main__":
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument("--aapt2",required=True)
    p.add_argument("--version-code",required=True,type=int)
    p.add_argument("--version-name",default="2.0.3")
    p.add_argument("apk")
    a=p.parse_args()
    try:
        require(0<a.version_code<=2147483647 and re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+",a.version_name),"expected version")
        verify(a.apk,a.aapt2,a.version_code,a.version_name)
    except (OSError,ValueError,IndexError,KeyError,struct.error,BadZipFile,subprocess.CalledProcessError) as e:
        p.exit(1,f"Pure Rust APK gate failed: {e}\n")
