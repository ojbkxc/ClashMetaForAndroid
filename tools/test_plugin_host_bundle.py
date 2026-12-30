"""Archive/install safety fixtures. Fake ELF layouts test validation only."""
import io
import os
from pathlib import Path
import stat
import struct
import subprocess
import tarfile
import tempfile
import unittest
from unittest import mock

import plugin_host_bundle as b

SOURCE = "a" * 40
OTHER = "b" * 40

def elf(arch, rank=False):
    """Structural ELF fixture only, intentionally non-executable payload."""
    machine, loader, _ = b.ARCH[arch]
    body = bytearray(512)
    body[:16] = b"\x7fELF\x02\x01\x01" + b"\0" * 9
    struct.pack_into("<HHIQQQIHHHHHH", body, 16, 3, machine, 1, 400, 64, 0, 0, 64, 56, 2, 0, 0, 0)
    struct.pack_into("<IIQQQQQQ", body, 64, 1, 5, 0, 0, 0, len(body), len(body), 4096)
    name = loader.encode() + b"\0"
    struct.pack_into("<IIQQQQQQ", body, 120, 3, 4, 256, 256, 256, len(name), len(name), 1)
    body[256:256 + len(name)] = name
    marker=b"Optional rank-cli build only rank-once" if rank else b"Metadata only; no plugin execution."
    body[420:420+len(marker)]=marker
    return bytes(body)

def files(kind, arch):
    return {"LICENSE": b"synthetic test licence\n", **{
        "bin/" + n: elf(arch,kind=="rank-host" and n=="lxseek-plugin-manager") for n in b.KINDS[kind]}}

def locks(kind):
    return {"platform/" + n + "/Cargo.lock": b.sha(n.encode()) for n in b.LOCKS[kind]}

def bundle(kind="host", arch="amd64", source=SOURCE):
    return b.create_bundle(kind, arch, source, locks(kind), files(kind, arch))

class ArchiveTests(unittest.TestCase):
    def test_reproducible_architecture_and_separate_publisher(self):
        for arch in b.ARCH:
            for kind in b.KINDS:
                raw = bundle(kind, arch)
                self.assertEqual(raw, bundle(kind, arch))
                f, m = b.validate_bundle(raw, b.sha(raw), kind, arch, SOURCE)
                self.assertEqual(set(f), {"manifest.json", *files(kind, arch)})
                self.assertIs(m["rank_cli"], kind == "rank-host")
                self.assertEqual(m["worker_wire"], b.WORKER_WIRE if kind in ("host","rank-host") else None)
                self.assertEqual(m["features"], b.FEATURES[kind])
    def test_wrong_arch_hash_version_commit_or_kind(self):
        raw = bundle()
        for digest, kind, arch, source, version in [
            ("0" * 64, "host", "amd64", SOURCE, b.VERSION),
            (b.sha(raw), "host", "arm64", SOURCE, b.VERSION),
            (b.sha(raw), "publisher", "amd64", SOURCE, b.VERSION),
            (b.sha(raw), "rank-host", "amd64", SOURCE, b.VERSION),
            (b.sha(raw), "host", "amd64", OTHER, b.VERSION),
            (b.sha(raw), "host", "amd64", SOURCE, "9.9.9"),
        ]:
            with self.assertRaises(b.BundleError):
                b.validate_bundle(raw, digest, kind, arch, source, version)
    def test_wrong_elf_machine_class_loader_and_segment_bounds(self):
        for offset, val in [(4, 1), (5, 2), (18, 183), (256, 0), (96, 255)]:
            bad = bytearray(elf("amd64"))
            bad[offset] = val
            with self.subTest(offset=offset), self.assertRaises(b.BundleError):
                b.verify_elf(bytes(bad), "amd64")
    def test_rank_variant_discriminated_and_never_relabelled_as_metadata(self):
        raw=bundle("rank-host")
        f,m=b.validate_bundle(raw,b.sha(raw),"rank-host","amd64",SOURCE)
        self.assertIs(m["rank_cli"],True)
        self.assertEqual(m["features"],{"lxseek-plugin-manager":["rank-cli"],"lxseek-plugin-worker":["worker"]})
        self.assertEqual(m["worker_wire"],b.WORKER_WIRE)
        for change in ({"rank_cli":False},{"kind":"host"},
                       {"features":b.FEATURES["host"]},{"features":{"lxseek-plugin-manager":["rank-cli-fixture"],"lxseek-plugin-worker":["worker"]}}):
            altered=b.canonical_tar({**f,"manifest.json":b.json_bytes({**m,**change})})
            with self.assertRaises(b.BundleError):
                b.validate_bundle(altered,b.sha(altered),"rank-host","amd64",SOURCE)
        with self.assertRaises(b.BundleError):
            b.validate_bundle(raw,b.sha(raw),"host","amd64",SOURCE)
        for wrong,other in (("rank-host","host"),("host","rank-host")):
            with self.assertRaisesRegex(b.BundleError,"feature-mode marker"):
                b.create_bundle(wrong,"amd64",SOURCE,locks(wrong),files(other,"amd64"))
    def test_strict_manifest_compatibility_and_locked_inventory(self):
        raw = bundle()
        f, m = b.validate_bundle(raw, b.sha(raw), "host", "amd64", SOURCE)
        for key, val in [("schema", True), ("contract_abi", 2), ("rank_cli", True),
                         ("worker_wire", {"request":"bad", "response":"bad"}),
                         ("locks", {"not-a-lock": "1"*64}), ("status", "released"),
                         ("features", {"lxseek-plugin-manager":["rank-execution-fixture"]})]:
            altered = {**f, "manifest.json": b.json_bytes({**m, key:val})}
            raw2 = b.canonical_tar(altered)
            with self.assertRaises(b.BundleError):
                b.validate_bundle(raw2, b.sha(raw2), "host", "amd64", SOURCE)
        altered = {**f, "manifest.json": f["manifest.json"].replace(b"{", b'{"schema":1,', 1)}
        raw2=b.canonical_tar(altered)
        with self.assertRaises(b.BundleError):
            b.validate_bundle(raw2,b.sha(raw2),"host","amd64",SOURCE)
    def test_archive_escape_links_duplicate_metadata_and_trailing_garbage(self):
        raw = bundle()
        f,_ = b.validate_bundle(raw,b.sha(raw),"host","amd64",SOURCE)
        for name, typ, link in [("../escape",tarfile.REGTYPE,""),("/tmp/escape",tarfile.REGTYPE,""),
                                ("bin/lxseek-plugin-manager",tarfile.SYMTYPE,"/tmp/escape"),
                                ("bin/lxseek-plugin-manager",tarfile.LNKTYPE,"LICENSE"),
                                ("manifest.json",tarfile.REGTYPE,""),
                                ("extra",tarfile.DIRTYPE,"")]:
            stream=io.BytesIO()
            with tarfile.open(fileobj=stream,mode="w",format=tarfile.USTAR_FORMAT) as t:
                for member,payload in f.items():
                    i=tarfile.TarInfo(member); i.size=len(payload)
                    i.mode=0o700 if member.startswith("bin/") else 0o600
                    t.addfile(i,io.BytesIO(payload))
                info=tarfile.TarInfo(name);info.type=typ;info.linkname=link;info.mode=0o600
                if typ==tarfile.REGTYPE: info.size=1
                t.addfile(info,io.BytesIO(b"x") if info.size else None)
            data=stream.getvalue()
            with self.subTest(name=name,typ=typ),self.assertRaises(b.BundleError):
                b.validate_bundle(data,b.sha(data),"host","amd64",SOURCE)
        for data in (raw+b"x",raw+raw,raw+b"\0"*512):
            with self.assertRaises(b.BundleError):
                b.validate_bundle(data,b.sha(data),"host","amd64",SOURCE)
    def test_input_fifo_or_symlink_never_blocks_or_reads_target(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            fifo=root/"fifo";os.mkfifo(fifo)
            with self.assertRaises(b.BundleError):b.bounded_file(fifo,b.MAX_ARCHIVE)
            target=root/"target";target.write_bytes(b"fixture")
            sym=root/"link";sym.symlink_to(target)
            with self.assertRaises(b.BundleError):b.bounded_file(sym,b.MAX_ARCHIVE)
            self.assertEqual(target.read_bytes(),b"fixture")
    def test_preopen_nonregular_rejection_never_calls_open(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            fifo=root/"fifo";os.mkfifo(fifo)
            link=root/"link";link.symlink_to("fifo")
            with mock.patch.object(b.os,"open",side_effect=AssertionError("nonregular open")) as opened:
                for path in (fifo,link,Path("/dev/null")):
                    with self.assertRaises(b.BundleError):b.bounded_file(path,1024)
                opened.assert_not_called()
    def test_input_open_and_postread_same_byte_replacement_or_mutation(self):
        for phase in ("open","read-replace","read-inplace"):
            with self.subTest(phase=phase),tempfile.TemporaryDirectory() as tmp:
                root=Path(tmp);path=root/"input";backup=root/"old"
                path.write_bytes(b"fixture")
                original_open=b.os.open;original_read=b.read_open_file
                def swap():
                    path.rename(backup);path.write_bytes(b"fixture")
                def opened(*args,**kwargs):
                    swap();return original_open(*args,**kwargs)
                def read(f,limit):
                    data=original_read(f,limit)
                    if phase=="read-replace":swap()
                    else:path.write_bytes(b"changed")
                    return data
                patch=mock.patch.object(b.os,"open",side_effect=opened) if phase=="open" else mock.patch.object(b,"read_open_file",side_effect=read)
                with patch,self.assertRaises(b.BundleError):b.bounded_file(path,1024)
                if phase!="read-inplace":
                    self.assertEqual(backup.read_bytes(),b"fixture")
                    self.assertEqual(path.read_bytes(),b"fixture")
                else:self.assertEqual(path.read_bytes(),b"changed")
    def test_changed_binary_bytes_without_updated_manifest_rejected(self):
        raw=bundle();f,_=b.validate_bundle(raw,b.sha(raw),"host","amd64",SOURCE)
        key="bin/lxseek-plugin-manager"
        altered={**f,key:f[key][:-1]+b"x"}
        data=b.canonical_tar(altered)
        with self.assertRaises(b.BundleError):
            b.validate_bundle(data,b.sha(data),"host","amd64",SOURCE)

@unittest.skipIf(os.geteuid()==0,"requires actual ordinary nonroot UID")
class InstallTests(unittest.TestCase):
    def setUp(self):
        self.tmp=tempfile.TemporaryDirectory(prefix="lxseek-host-fixture-")
        self.root=Path(self.tmp.name).resolve()
        self.arch=b.native_arch()
        self.raw=bundle(arch=self.arch)
    def tearDown(self): self.tmp.cleanup()
    def install(self,raw=None,source=SOURCE,kind="host",root=None):
        if raw is None: raw=self.raw
        return b.install_bundle(raw,b.sha(raw),kind,self.arch,source,root or self.root)
    def test_actual_nonroot_install_no_overwrite_and_upgrade_side_by_side(self):
        receipt=self.install()
        slot=self.root/receipt["slot"]
        self.assertEqual(receipt["status"],"installed_inactive")
        self.assertEqual(stat.S_IMODE(slot.stat().st_mode),0o700)
        self.assertEqual((slot/"bin/lxseek-plugin-manager").read_bytes(),elf(self.arch))
        self.assertEqual(stat.S_IMODE((slot/"bin/lxseek-plugin-manager").stat().st_mode),0o700)
        old=(slot/"manifest.json").read_bytes()
        with self.assertRaises(b.BundleError): self.install()
        new=self.install(bundle(arch=self.arch,source=OTHER),OTHER)
        self.assertNotEqual(receipt["slot"],new["slot"])
        self.assertEqual((slot/"manifest.json").read_bytes(),old)
        self.assertEqual(b.verify_installed(self.raw,b.sha(self.raw),"host",self.arch,SOURCE,self.root)["status"],"installed_bytes_verified")
        (slot/"bin/lxseek-plugin-manager").write_bytes(b"corruption")
        with self.assertRaises(b.BundleError):
            b.verify_installed(self.raw,b.sha(self.raw),"host",self.arch,SOURCE,self.root)
        self.assertEqual(set(p.name for p in self.root.iterdir()),{receipt["slot"],new["slot"]})
    def test_rank_host_and_metadata_same_source_separate_verified_slots(self):
        metadata=self.install()
        rank_raw=bundle("rank-host",self.arch)
        rank=self.install(rank_raw,kind="rank-host")
        self.assertIs(rank["rank_cli"],True)
        self.assertNotEqual(metadata["slot"],rank["slot"])
        self.assertEqual(b.verify_installed(rank_raw,b.sha(rank_raw),"rank-host",self.arch,SOURCE,self.root)["rank_cli"],True)
        old=b.verify_installed(self.raw,b.sha(self.raw),"host",self.arch,SOURCE,self.root)
        self.assertIs(old["rank_cli"],False)
        self.assertEqual(set(p.name for p in self.root.iterdir()),{metadata["slot"],rank["slot"]})
    def test_invalid_root_symlink_perms_and_wrong_arch(self):
        self.root.chmod(0o755)
        with self.assertRaises(b.BundleError): self.install()
        self.root.chmod(0o700)
        nested=self.root/"private";nested.mkdir(mode=0o700)
        link=self.root/"link";link.symlink_to(nested,target_is_directory=True)
        with self.assertRaises(b.BundleError): self.install(root=link)
        other="arm64" if self.arch=="amd64" else "amd64"
        raw=bundle(arch=other)
        with self.assertRaises(b.BundleError): b.install_bundle(raw,b.sha(raw),"host",other,SOURCE,self.root)
        self.assertEqual(list(nested.iterdir()),[])
    def test_failed_stage_preserves_old_and_no_publisher_implicitly(self):
        old=self.install();slot=self.root/old["slot"]
        before=(slot/"manifest.json").read_bytes()
        with mock.patch.object(b,"write_staged",side_effect=OSError("fixture disk full")):
            with self.assertRaises(OSError): self.install(bundle(arch=self.arch,source=OTHER),OTHER)
        self.assertEqual(set(p.name for p in self.root.iterdir()),{old["slot"]})
        self.assertEqual((slot/"manifest.json").read_bytes(),before)
        self.assertFalse((slot/"bin/lxseek-plugin-publisher").exists())
        pub=self.install(bundle("publisher",self.arch),kind="publisher")
        self.assertEqual(set(p.name for p in (self.root/pub["slot"]/"bin").iterdir()),{"lxseek-plugin-publisher"})
    def test_existing_symlink_and_atomic_race_refuse_overwrite(self):
        slot=f"lxseek-plugin-host-linux-{self.arch}-v{b.VERSION}-{SOURCE}"
        (self.root/slot).symlink_to("unrelated")
        with self.assertRaises(b.BundleError):self.install()
        self.assertTrue((self.root/slot).is_symlink())
        (self.root/slot).unlink()
        real=b.rename_noreplace
        def racing(fd,stage,name):
            os.mkdir(name,0o700,dir_fd=fd)
            return real(fd,stage,name)
        with mock.patch.object(b,"rename_noreplace",side_effect=racing):
            with self.assertRaises(b.BundleError):self.install()
        self.assertEqual(list((self.root/slot).iterdir()),[])
        self.assertEqual(set(p.name for p in self.root.iterdir()),{slot})
    def test_after_publish_uncertainty_preserves_slot(self):
        original=b.verify_stage
        calls=0
        def verify(*args):
            nonlocal calls
            calls+=1
            if calls==2: raise b.BundleError("fixture post-commit readback")
            return original(*args)
        with mock.patch.object(b,"verify_stage",side_effect=verify):
            with self.assertRaisesRegex(b.BundleError,"explicit verification"): self.install()
        self.assertEqual(len(list(self.root.iterdir())),1)
        with self.assertRaisesRegex(b.BundleError,"slot exists"): self.install()

    def test_prepublication_binary_swap_preserves_exact_evidence(self):
        original=b.verify_stage
        def swap(*args):
            result=original(*args)
            stage=next(self.root.glob(".stage-*"))
            target=stage/"bin/lxseek-plugin-manager"
            target.rename(stage/"bin/old-manager")
            target.write_bytes(elf(self.arch));target.chmod(0o700)
            return result
        with mock.patch.object(b,"verify_stage",side_effect=swap):
            with self.assertRaisesRegex(b.BundleError,"staged bundle needs explicit verification"):self.install()
        stage=next(self.root.glob(".stage-*"))
        self.assertEqual((stage/"bin/old-manager").read_bytes(),elf(self.arch))
        self.assertEqual((stage/"bin/lxseek-plugin-manager").read_bytes(),elf(self.arch))
        self.assertEqual(len(list(self.root.iterdir())),1)
    def test_identity_replacement_after_published_readback_never_reports_success(self):
        for what in ("root","slot","bin","binary"):
            with self.subTest(what=what):
                root=self.root/what;root.mkdir(mode=0o700)
                slot=root/f"lxseek-plugin-host-linux-{self.arch}-v{b.VERSION}-{SOURCE}"
                original=b.verify_stage;calls=0
                moved=None;visible=None
                def swap(*args):
                    nonlocal calls,moved,visible
                    calls+=1;result=original(*args)
                    if calls==2:
                        visible={"root":root,"slot":slot,"bin":slot/"bin","binary":slot/"bin/lxseek-plugin-manager"}[what]
                        moved=visible.with_name(visible.name+".old")
                        visible.rename(moved)
                        if what=="binary":
                            visible.write_bytes(elf(self.arch));visible.chmod(0o700)
                        else:
                            visible.mkdir(mode=0o700)
                            (visible/"replacement").write_bytes(b"preserve")
                    return result
                with mock.patch.object(b,"verify_stage",side_effect=swap):
                    with self.assertRaisesRegex(b.BundleError,"published slot needs explicit verification"):
                        self.install(root=root)
                self.assertTrue(moved.exists());self.assertTrue(visible.exists())
                if what=="binary":
                    self.assertEqual(moved.read_bytes(),elf(self.arch))
                    self.assertEqual(visible.read_bytes(),elf(self.arch))
                else:self.assertEqual((visible/"replacement").read_bytes(),b"preserve")
    def test_verify_installed_full_final_fence_after_readback(self):
        receipt=self.install();slot=self.root/receipt["slot"]
        target=slot/"bin/lxseek-plugin-worker";old=slot/"old-worker"
        original=b.verify_stage
        def swap(*args):
            result=original(*args)
            target.rename(old);target.write_bytes(elf(self.arch));target.chmod(0o700)
            return result
        with mock.patch.object(b,"verify_stage",side_effect=swap):
            with self.assertRaisesRegex(b.BundleError,"installed slot needs explicit verification"):
                b.verify_installed(self.raw,b.sha(self.raw),"host",self.arch,SOURCE,self.root)
        self.assertEqual(target.read_bytes(),old.read_bytes())
    def test_binary_replaced_after_open_or_after_one_member_read(self):
        for phase in ("open-read","member-read"):
            root=self.root/phase;root.mkdir(mode=0o700)
            receipt=self.install(root=root);slot=root/receipt["slot"]
            target=slot/"LICENSE";old=slot/"old-license"
            original=b.read_open_file if phase=="open-read" else b.read_staged
            changed=False
            def swap(*args):
                nonlocal changed
                result=original(*args)
                if not changed and ((phase=="open-read") or args[1]=="LICENSE"):
                    # LICENSE is first in this canonical archive inventory.
                    target.rename(old);target.write_bytes(old.read_bytes());target.chmod(0o600)
                    changed=True
                return result
            with mock.patch.object(b,"read_open_file" if phase=="open-read" else "read_staged",side_effect=swap):
                with self.assertRaises(b.BundleError):
                    b.verify_installed(self.raw,b.sha(self.raw),"host",self.arch,SOURCE,root)
            self.assertEqual(old.read_bytes(),target.read_bytes())
    def test_actual_atomic_archive_creation_and_unknown_partial_stage(self):
        path=self.root/"bundle.tar"
        b.create_new_file(path,self.raw)
        self.assertEqual(b.bounded_file(path,b.MAX_ARCHIVE),self.raw)
        with self.assertRaisesRegex(b.BundleError,"archive output exists"):b.create_new_file(path,b"other")
        self.assertEqual(path.read_bytes(),self.raw)
        new=self.root/"partial.tar"
        def partial(parent,name,data,mode):
            fd=os.open(name,os.O_WRONLY|os.O_CREAT|os.O_EXCL,0o600,dir_fd=parent)
            with os.fdopen(fd,"wb") as f:f.write(b"partial")
            raise OSError("fixture disk full")
        with mock.patch.object(b,"write_staged",side_effect=partial):
            with self.assertRaisesRegex(b.BundleError,"archive stage needs explicit verification"):
                b.create_new_file(new,self.raw)
        self.assertFalse(new.exists())
        stage=next(self.root.glob(".archive-stage-*"))
        self.assertEqual(stage.read_bytes(),b"partial")
    def test_archive_publish_race_and_same_byte_output_replacement(self):
        real=b.rename_noreplace
        path=self.root/"race.tar"
        def racing(fd,stage,slot):
            path.write_bytes(b"other")
            return real(fd,stage,slot)
        with mock.patch.object(b,"rename_noreplace",side_effect=racing):
            with self.assertRaises(b.BundleError):b.create_new_file(path,self.raw)
        self.assertEqual(path.read_bytes(),b"other")
        self.assertFalse(any(self.root.glob(".archive-stage-*")))
        path.unlink()
        moved=self.root/"actual-output"
        def replaced(fd,stage,slot):
            real(fd,stage,slot)
            path.rename(moved)
            path.write_bytes(self.raw);path.chmod(0o600)
        with mock.patch.object(b,"rename_noreplace",side_effect=replaced):
            with self.assertRaisesRegex(b.BundleError,"published archive needs explicit verification"):
                b.create_new_file(path,self.raw)
        self.assertEqual(path.read_bytes(),self.raw)
        self.assertEqual(moved.read_bytes(),self.raw)

class SourceTests(unittest.TestCase):
    def test_git_exact_commit_locks_and_clean_status(self):
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp)
            def git(*args):
                return subprocess.check_output(["git","-C",str(root),*args],stderr=subprocess.DEVNULL)
            git("init","-q")
            for crate in b.LOCKS["host"]:
                p=root/"platform"/crate
                p.mkdir(parents=True)
                (p/"Cargo.lock").write_text("# synthetic lock\n")
                toml=f'[package]\nname="lxseek-{crate}"\nversion="{b.VERSION}"\n'
                binary={"rust-plugin-manager":("lxseek-plugin-manager","local-cli"),
                        "rust-plugin-execution":("lxseek-plugin-worker","worker")}.get(crate)
                if binary:
                    toml+=f'[features]\n{binary[1]}=[]\n'
                    if crate=="rust-plugin-manager":
                        toml+='default=[]\nrank-cli=["local-cli","rank-execution"]\nrank-execution=["dep:lxseek-rust-control","dep:lxseek-rust-plugin-execution"]\n'
                    toml+=f'[[bin]]\nname="{binary[0]}"\nrequired-features=["{binary[1]}"]\n'
                    if crate=="rust-plugin-manager":
                        toml+="[target.'cfg(target_os = \"linux\")'.dependencies]\nlxseek-rust-plugin-execution={path=\"../rust-plugin-execution\",optional=true,default-features=false,features=[\"supervisor\"]}\n"
                (p/"Cargo.toml").write_text(toml)
            p=root/"platform/rust-plugin-execution/src"; p.mkdir()
            (p/"wire.rs").write_text('const REQ:&[u8]=b"LXWKIN01"; const RES:&[u8]=b"LXWKOUT1";\n')
            p=root/"platform/rust-plugin-contract/src"; p.mkdir()
            (p/"lib.rs").write_text("pub const ABI_VERSION: u16 = 1;\n")
            (root/"LICENSE").write_text("synthetic fixture license\n")
            git("add",".");git("-c","user.email=fixture@invalid","-c","user.name=fixture","commit","-qm","fixture")
            commit=git("rev-parse","HEAD").decode().strip()
            got,license=b.source_identity(root,commit,"host")
            self.assertEqual(set(got),set(locks("host")))
            self.assertEqual(license,b"synthetic fixture license\n")
            self.assertEqual(b.source_identity(root,commit,"rank-host")[0],got)
            manager=root/"platform/rust-plugin-manager/Cargo.toml"
            manager.write_text(manager.read_text().replace('features=["supervisor"]','features=["supervisor","worker"]'))
            git("add",".");git("-c","user.email=fixture@invalid","-c","user.name=fixture","commit","-qm","fixture invalid rank feature")
            bad=git("rev-parse","HEAD").decode().strip()
            with self.assertRaisesRegex(b.BundleError,"supervisor feature contract"):
                b.source_identity(root,bad,"rank-host")
            with self.assertRaises(b.BundleError):b.source_identity(root,SOURCE,"host")
            (root/"untracked").write_text("dirty")
            with self.assertRaises(b.BundleError):b.source_identity(root,bad,"host")

if __name__=="__main__":unittest.main()
