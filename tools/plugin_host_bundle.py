#!/usr/bin/env python3
"""Explicit candidate-only Linux host archive and nonroot side-by-side installer.

No network, trust enrollment, binary execution, activation, privilege elevation,
or modification of existing slots. A digest MUST come from an independently
authenticated source; an archive and its adjacent checksum are not trust.
"""
import argparse
import ctypes
import errno
import hashlib
import io
import json
import os
from pathlib import Path
import platform
import re
import secrets
import stat
import struct
import subprocess
import tarfile
import tomllib

SCHEMA = 1
VERSION = "0.1.0"
CONTRACT_ABI = 1
WORKER_WIRE = {"request": "LXWKIN01", "response": "LXWKOUT1"}
ARCH = {
    "amd64": (62, "/lib64/ld-linux-x86-64.so.2", "x86_64-unknown-linux-gnu"),
    "arm64": (183, "/lib/ld-linux-aarch64.so.1", "aarch64-unknown-linux-gnu"),
}
HOST_BINARIES = ("lxseek-plugin-manager", "lxseek-plugin-worker")
HOST_LOCKS = ("rust-plugin-contract", "rust-plugin-package", "rust-plugin-manager",
              "rust-plugin-execution", "rust-plugin-runtime")
KINDS = {"host": HOST_BINARIES, "rank-host": HOST_BINARIES,
         "publisher": ("lxseek-plugin-publisher",)}
LOCKS = {"host": HOST_LOCKS, "rank-host": HOST_LOCKS,
         "publisher": ("rust-plugin-contract", "rust-plugin-package")}
FEATURES = {
    "host": {"lxseek-plugin-manager": ["local-cli"], "lxseek-plugin-worker": ["worker"]},
    "rank-host": {"lxseek-plugin-manager": ["rank-cli"], "lxseek-plugin-worker": ["worker"]},
    "publisher": {"lxseek-plugin-publisher": ["offline-publisher"]},
}
MAX_FILE = 24 * 1024 * 1024
MAX_ARCHIVE = 52 * 1024 * 1024
MAX_MANIFEST = 16 * 1024
MAX_LICENSE = 128 * 1024
HEX = re.compile(r"^[a-f0-9]{64}$")
COMMIT = re.compile(r"^[a-f0-9]{40}$")

class BundleError(Exception):
    """Fixed messages only, no source bytes, paths, keys or user data."""

def need(condition, error):
    if not condition:
        raise BundleError(error)

def sha(data):
    return hashlib.sha256(data).hexdigest()

def json_bytes(value):
    return (json.dumps(value, ensure_ascii=True, sort_keys=True, separators=(",", ":")) + "\n").encode("ascii")

def exact_json(data):
    need(0 < len(data) <= MAX_MANIFEST, "manifest size")
    def unique(rows):
        value = {}
        for k, v in rows:
            need(k not in value, "duplicate manifest key")
            value[k] = v
        return value
    try:
        parsed = json.loads(data.decode("ascii"), object_pairs_hook=unique)
    except (UnicodeError, ValueError, RecursionError) as exc:
        raise BundleError("invalid manifest") from exc
    need(json_bytes(parsed) == data, "noncanonical manifest")
    return parsed

def hex_digest(v):
    return isinstance(v, str) and HEX.fullmatch(v) is not None

def file_stamp(m):
    # Access time may legitimately change on read; size, modification/change
    # time, mode, owner, link count and inode must not.
    return (m.st_dev, m.st_ino, m.st_mode, m.st_uid, m.st_gid, m.st_nlink,
            m.st_size, m.st_mtime_ns, m.st_ctime_ns)

def path_stat(name, parent=None):
    return os.stat(name, dir_fd=parent, follow_symlinks=False)

def read_open_file(f, limit):
    return f.read(limit + 1)

def stable_file_read(name, limit, parent=None, mode=None, uid=None):
    # lstat BEFORE opening: never open an already-observed device/FIFO/link.
    before = path_stat(name, parent)
    need(stat.S_ISREG(before.st_mode) and 0 < before.st_size <= limit, "invalid file size/type")
    if mode is not None:
        need(before.st_uid == uid and before.st_nlink == 1 and
             stat.S_IMODE(before.st_mode) == mode, "staged file identity")
    stamp = file_stamp(before)
    fd = os.open(name, os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK,
                 dir_fd=parent)
    with os.fdopen(fd, "rb") as f:
        need(file_stamp(os.fstat(f.fileno())) == stamp, "input identity changed")
        data = read_open_file(f, limit)
        need(len(data) == before.st_size and
             file_stamp(os.fstat(f.fileno())) == stamp and
             file_stamp(path_stat(name, parent)) == stamp, "input changed during read")
        return data, stamp

def bounded_file(path, limit):
    return stable_file_read(path, limit)[0]

def native_arch():
    need(platform.system() == "Linux", "Linux required")
    machine = platform.machine()
    need(machine in ("x86_64", "aarch64"), "unsupported native architecture")
    return "amd64" if machine == "x86_64" else "arm64"

def verify_elf(data, arch):
    """Bounded native GNU Linux ELF64 PIE shape, not code-signing attestation."""
    need(arch in ARCH and 64 <= len(data) <= MAX_FILE, "ELF size/architecture")
    machine, interpreter, _ = ARCH[arch]
    need(data[:7] == b"\x7fELF\x02\x01\x01" and data[7] in (0, 3), "ELF class/endian/ABI")
    typ, mach, version, entry, phoff, _, flags, ehsize, phsize, phnum, *_ = struct.unpack_from("<HHIQQQIHHHHHH", data, 16)
    need(typ == 3 and mach == machine and version == 1 and entry != 0 and flags == 0,
         "ELF native machine/PIE")
    need(ehsize == 64 and phsize == 56 and 1 <= phnum <= 128 and phoff >= ehsize
         and phoff + phnum * phsize <= len(data), "ELF program headers")
    interpreters = []
    entry_load = False
    for off in range(phoff, phoff + phnum * phsize, phsize):
        pt, pf, offset, vaddr, _, filesz, memsz, _ = struct.unpack_from("<IIQQQQQQ", data, off)
        need(offset <= len(data) and filesz <= len(data) - offset, "ELF segment bounds")
        if pt == 1:
            need(filesz <= memsz and not (pf & 2 and pf & 1), "ELF unsafe load")
            entry_load |= bool(pf & 1 and vaddr <= entry < vaddr + filesz)
        if pt == 3:
            need(1 <= filesz <= 128, "ELF interpreter size")
            interpreters.append(data[offset:offset + filesz])
    need(entry_load and interpreters == [interpreter.encode("ascii") + b"\0"], "ELF GNU loader/entry")

def git_bytes(root, *args):
    try:
        return subprocess.check_output(["git", "-C", str(root), *args], stderr=subprocess.DEVNULL, timeout=15)
    except (OSError, subprocess.SubprocessError) as exc:
        raise BundleError("source verification failed") from exc

def source_identity(root, commit, kind):
    need(COMMIT.fullmatch(commit) is not None and git_bytes(root, "rev-parse", "HEAD").strip().decode() == commit,
         "source commit mismatch")
    # Architecture builds must use a clean exact tree; no generated binary in
    # this tree. Ignored dependencies/build outputs are not accepted as source.
    need(not git_bytes(root, "status", "--porcelain", "--untracked-files=normal"), "source tree not clean")
    locks = {}
    for crate in LOCKS[kind]:
        base = "platform/" + crate
        lock = git_bytes(root, "show", "HEAD:" + base + "/Cargo.lock")
        crate_info = tomllib.loads(git_bytes(root, "show", "HEAD:" + base + "/Cargo.toml").decode())
        package = crate_info["package"]
        binary = {"rust-plugin-manager": "lxseek-plugin-manager", "rust-plugin-execution": "lxseek-plugin-worker",
                  "rust-plugin-package": "lxseek-plugin-publisher"}.get(crate)
        if binary in FEATURES[kind]:
            required = FEATURES[kind][binary]
            features = crate_info.get("features", {})
            # The manager binary's minimum Cargo feature remains local-cli;
            # rank-host explicitly requests rank-cli, with its reviewed
            # no-VM supervisor expansion. Never use a fixture feature.
            minimum = ["local-cli"] if binary == "lxseek-plugin-manager" else required
            need(all(f in features for f in required) and
                 any(row.get("name") == binary and row.get("required-features") == minimum
                     for row in crate_info.get("bin", [])), "host binary feature contract mismatch")
            if kind == "rank-host" and binary == "lxseek-plugin-manager":
                deps = crate_info.get("target", {}).get('cfg(target_os = "linux")', {}).get("dependencies", {})
                need(features.get("default") == [] and features.get("local-cli") == []
                     and features.get("rank-cli") == ["local-cli", "rank-execution"]
                     and features.get("rank-execution") == ["dep:lxseek-rust-control", "dep:lxseek-rust-plugin-execution"]
                     and deps.get("lxseek-rust-plugin-execution") == {
                         "path": "../rust-plugin-execution", "optional": True,
                         "default-features": False, "features": ["supervisor"]},
                     "rank host supervisor feature contract mismatch")
        need(package["version"] == VERSION and package["name"] == "lxseek-" + crate, "host crate version mismatch")
        locks[base + "/Cargo.lock"] = sha(lock)
    contract = git_bytes(root, "show", "HEAD:platform/rust-plugin-contract/src/lib.rs")
    need(b"pub const ABI_VERSION: u16 = 1;" in contract, "contract ABI mismatch")
    if kind in ("host", "rank-host"):
        wire = git_bytes(root, "show", "HEAD:platform/rust-plugin-execution/src/wire.rs")
        need(b'b"LXWKIN01"' in wire and b'b"LXWKOUT1"' in wire, "worker wire mismatch")
    license_bytes = git_bytes(root, "show", "HEAD:LICENSE")
    need(0 < len(license_bytes) <= MAX_LICENSE, "license size")
    return locks, license_bytes

def create_manifest(kind, arch, source_commit, locks, files):
    need(kind in KINDS and arch in ARCH and COMMIT.fullmatch(source_commit) is not None, "bundle identity")
    need(set(locks) == {"platform/" + crate + "/Cargo.lock" for crate in LOCKS[kind]}
         and all(hex_digest(v) for v in locks.values()), "lock inventory")
    names = {"LICENSE", *("bin/" + n for n in KINDS[kind])}
    need(set(files) == names, "archive file inventory")
    need(0 < len(files["LICENSE"]) <= MAX_LICENSE, "license size")
    for name in KINDS[kind]:
        verify_elf(files["bin/" + name], arch)
    if kind in ("host", "rank-host"):
        # Defensive feature-mode marker check catches stale/reused Cargo
        # outputs without launching arbitrary input. It is NOT independent
        # executable provenance; same-source locked CI and native help/owner
        # fixture still establish the actual candidate mode.
        manager = files["bin/lxseek-plugin-manager"]
        rank_markers = b"rank-once" in manager and b"Optional rank-cli build only" in manager
        metadata_marker = b"Metadata only; no plugin execution." in manager
        need(rank_markers if kind == "rank-host" else
             (metadata_marker and b"rank-once" not in manager and b"Optional rank-cli build only" not in manager),
             "manager feature-mode marker mismatch")
    return {
        "schema": SCHEMA, "status": "candidate", "kind": kind,
        "platform": "linux-gnu", "arch": arch, "target": ARCH[arch][2],
        "host_version": VERSION, "contract_abi": CONTRACT_ABI,
        "worker_wire": WORKER_WIRE if kind in ("host", "rank-host") else None,
        "rank_cli": kind == "rank-host", "features": FEATURES[kind], "rust_toolchain": "1.100.1",
        "source_commit": source_commit, "locks": locks,
        "files": {n: {"sha256": sha(payload), "bytes": len(payload),
                      "mode": "0700" if n.startswith("bin/") else "0600"}
                  for n, payload in sorted(files.items())},
    }

def canonical_tar(files):
    buf = io.BytesIO()
    with tarfile.open(fileobj=buf, mode="w", format=tarfile.USTAR_FORMAT) as t:
        for name, payload in sorted(files.items()):
            info = tarfile.TarInfo(name)
            info.size = len(payload)
            info.mode = 0o700 if name.startswith("bin/") else 0o600
            info.mtime = 0
            info.uid = info.gid = 0
            t.addfile(info, io.BytesIO(payload))
    result = buf.getvalue()
    need(len(result) <= MAX_ARCHIVE, "archive size")
    return result

def create_bundle(kind, arch, commit, locks, files):
    manifest = create_manifest(kind, arch, commit, locks, files)
    return canonical_tar({**files, "manifest.json": json_bytes(manifest)})

def validate_bundle(data, expected_sha, kind, arch, source_commit, version=VERSION):
    need(hex_digest(expected_sha) and 0 < len(data) <= MAX_ARCHIVE and sha(data) == expected_sha,
         "archive digest/size mismatch")
    need(kind in KINDS and arch in ARCH and version == VERSION and COMMIT.fullmatch(source_commit) is not None,
         "unsupported expected identity")
    allowed = {"manifest.json", "LICENSE", *("bin/" + n for n in KINDS[kind])}
    files = {}
    try:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:") as t:
            for m in t:
                need(m.name in allowed and m.name not in files and m.type == tarfile.REGTYPE
                     and not m.linkname and not m.pax_headers, "unsafe archive member")
                mode = 0o700 if m.name.startswith("bin/") else 0o600
                limit = MAX_MANIFEST if m.name == "manifest.json" else MAX_LICENSE if m.name == "LICENSE" else MAX_FILE
                need(m.mode == mode and m.uid == m.gid == m.mtime == 0 and
                     not m.uname and not m.gname and 0 < m.size <= limit, "archive member metadata")
                with t.extractfile(m) as f:
                    payload = f.read(limit + 1)
                need(len(payload) == m.size, "archive member size")
                files[m.name] = payload
    except (tarfile.TarError, OSError, ValueError) as exc:
        raise BundleError("invalid archive") from exc
    need(set(files) == allowed, "missing archive member")
    # Reject PAX/GNU hidden headers, noncanonical metadata, nonzero padding,
    # duplicate zero blocks/trailing archives and ignored garbage, regardless
    # of how a permissive tar reader normalized the input.
    need(canonical_tar(files) == data, "noncanonical archive")
    manifest = exact_json(files["manifest.json"])
    need(isinstance(manifest, dict) and isinstance(manifest.get("locks"), dict), "manifest shape")
    authored = create_manifest(kind, arch, source_commit, manifest["locks"],
                               {k: v for k, v in files.items() if k != "manifest.json"})
    # Compare canonical bytes (Python bool/int ordinary equality is not strict).
    need(json_bytes(authored) == files["manifest.json"], "manifest identity or compatibility mismatch")
    return files, authored

def same_directory(fd, path, uid):
    a, b = os.fstat(fd), os.lstat(path)
    return (stat.S_ISDIR(a.st_mode) and stat.S_ISDIR(b.st_mode) and a.st_uid == b.st_uid == uid
            and stat.S_IMODE(a.st_mode) == stat.S_IMODE(b.st_mode) == 0o700
            and (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino))

def private_root(root):
    uid = os.geteuid()
    need(uid != 0 and uid == os.getuid(), "ordinary nonroot user required")
    need(root.is_absolute() and root.resolve(strict=True) == root, "canonical private XDG root required")
    for parent in root.parents:
        m = parent.lstat()
        need(stat.S_ISDIR(m.st_mode) and m.st_uid in (0, uid)
             and (not m.st_mode & 0o022 or m.st_mode & stat.S_ISVTX), "unsafe XDG ancestry")
    fd = os.open(root, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    try:
        need(same_directory(fd, root, uid), "private XDG root required")
    except (OSError, BundleError):
        os.close(fd)
        raise
    return uid, fd

def open_dir(name, parent, uid):
    fd = os.open(name, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC, dir_fd=parent)
    m = os.fstat(fd)
    if m.st_uid != uid or stat.S_IMODE(m.st_mode) != 0o700:
        os.close(fd)
        raise BundleError("unsafe staged directory")
    return fd

def write_staged(parent, name, data, mode):
    fd = os.open(name, os.O_WRONLY | os.O_CREAT | os.O_EXCL | os.O_NOFOLLOW | os.O_CLOEXEC,
                 mode, dir_fd=parent)
    with os.fdopen(fd, "wb") as f:
        os.fchmod(f.fileno(), mode)
        f.write(data)
        f.flush()
        os.fsync(f.fileno())
        stamp = file_stamp(os.fstat(f.fileno()))
        need(file_stamp(path_stat(name, parent)) == stamp, "staged output identity changed")
        return stamp

def read_staged(parent, name, expected, mode, uid):
    actual, stamp = stable_file_read(name, len(expected), parent, mode, uid)
    need(actual == expected, "staged byte readback")
    return stamp

def identity_in_parent(fd, parent, name, uid):
    try:
        a, b = os.fstat(fd), path_stat(name, parent)
        return (stat.S_ISDIR(a.st_mode) and stat.S_ISDIR(b.st_mode)
                and a.st_uid == b.st_uid == uid
                and stat.S_IMODE(a.st_mode) == stat.S_IMODE(b.st_mode) == 0o700
                and (a.st_ino, a.st_dev) == (b.st_ino, b.st_dev))
    except OSError:
        return False

def anchored_slot(root_fd, root, uid, slot, slot_fd, bin_fd):
    need(same_directory(root_fd, root, uid)
         and identity_in_parent(slot_fd, root_fd, slot, uid)
         and identity_in_parent(bin_fd, slot_fd, "bin", uid), "caller-visible slot identity changed")

def member_location(stage_fd, bin_fd, name):
    return (bin_fd, name[4:], 0o700) if name.startswith("bin/") else (stage_fd, name, 0o600)

def verify_member_stamps(stage_fd, bin_fd, files, stamps, anchor):
    anchor()
    need(set(os.listdir(stage_fd)) == {"manifest.json", "LICENSE", "bin"}, "staged root inventory")
    need(set(os.listdir(bin_fd)) == {n[4:] for n in files if n.startswith("bin/")}, "staged bin inventory")
    need(set(stamps) == set(files), "staged stamp inventory")
    for name, stamp in stamps.items():
        parent, leaf, _ = member_location(stage_fd, bin_fd, name)
        need(file_stamp(path_stat(leaf, parent)) == stamp, "staged file changed after read")
    anchor()

def verify_stage(stage_fd, bin_fd, files, uid, anchor):
    anchor()
    stamps = {}
    for name, data in files.items():
        parent, leaf, mode = member_location(stage_fd, bin_fd, name)
        stamps[name] = read_staged(parent, leaf, data, mode, uid)
    # An earlier file can change while a later file is being read. Recheck
    # the complete set, and caller-visible directories AFTER all file reads.
    verify_member_stamps(stage_fd, bin_fd, files, stamps, anchor)
    return stamps

def rename_noreplace(root_fd, stage, slot):
    # Linux renameat2 is the sole publishing mechanism; never substitute
    # check-then-rename (which can replace an existing empty directory).
    libc = ctypes.CDLL(None, use_errno=True)
    try:
        rename = libc.renameat2
    except AttributeError as exc:
        raise BundleError("atomic no-replace unavailable") from exc
    rename.argtypes = [ctypes.c_int, ctypes.c_char_p, ctypes.c_int, ctypes.c_char_p, ctypes.c_uint]
    rename.restype = ctypes.c_int
    if rename(root_fd, os.fsencode(stage), root_fd, os.fsencode(slot), 1) != 0:
        code = ctypes.get_errno()
        if code == errno.EEXIST:
            raise BundleError("install slot exists; never overwritten")
        raise BundleError("atomic no-replace failed")

def cleanup_stage(root_fd, root, stage, stage_fd, bin_fd, uid, created):
    # Verify ALL current entries before removing any. A replaced path,
    # partial unknown file or moved directory is preserved as evidence.
    if stage_fd is None:
        return False
    try:
        need(same_directory(root_fd, root, uid)
             and identity_in_parent(stage_fd, root_fd, stage, uid), "stage moved")
        root_names = set(os.listdir(stage_fd))
        bin_names = set()
        if bin_fd is not None:
            need(identity_in_parent(bin_fd, stage_fd, "bin", uid), "stage moved")
            bin_names = set(os.listdir(bin_fd))
            root_names.remove("bin")
        need(root_names == {n for n in created if not n.startswith("bin/")}
             and bin_names == {n[4:] for n in created if n.startswith("bin/")}, "stage changed")
        for name, stamp in created.items():
            parent, leaf, _ = member_location(stage_fd, bin_fd, name)
            need(file_stamp(path_stat(leaf, parent)) == stamp, "stage changed")
        # Recheck each exact owned entry just before its removal.
        for name, stamp in created.items():
            need(same_directory(root_fd, root, uid)
                 and identity_in_parent(stage_fd, root_fd, stage, uid), "stage moved")
            if bin_fd is not None:
                need(identity_in_parent(bin_fd, stage_fd, "bin", uid), "stage moved")
            parent, leaf, _ = member_location(stage_fd, bin_fd, name)
            need(file_stamp(path_stat(leaf, parent)) == stamp, "stage changed")
            os.unlink(leaf, dir_fd=parent)
        if bin_fd is not None:
            need(identity_in_parent(bin_fd, stage_fd, "bin", uid), "stage moved")
            os.rmdir("bin", dir_fd=stage_fd)
        need(same_directory(root_fd, root, uid)
             and identity_in_parent(stage_fd, root_fd, stage, uid), "stage moved")
        os.rmdir(stage, dir_fd=root_fd)
        os.fsync(root_fd)
        return True
    except (OSError, BundleError, KeyError):
        return False

def install_bundle(data, expected_sha, kind, arch, source_commit, root, version=VERSION):
    need(arch == native_arch(), "bundle is not native to this Linux system")
    files, manifest = validate_bundle(data, expected_sha, kind, arch, source_commit, version)
    uid, root_fd = private_root(root)
    slot = f"lxseek-plugin-{kind}-linux-{arch}-v{version}-{source_commit}"
    stage = ".stage-" + secrets.token_hex(16)
    stage_fd = bin_fd = None
    committed = stage_created = False
    created = {}
    try:
        # Fast existing-slot refusal; atomic RENAME_NOREPLACE remains authority.
        try:
            os.stat(slot, dir_fd=root_fd, follow_symlinks=False)
        except FileNotFoundError:
            pass
        else:
            raise BundleError("install slot exists; never overwritten")
        os.mkdir(stage, 0o700, dir_fd=root_fd)
        stage_created = True
        stage_fd = open_dir(stage, root_fd, uid)
        os.mkdir("bin", 0o700, dir_fd=stage_fd)
        bin_fd = open_dir("bin", stage_fd, uid)
        for name, payload in files.items():
            parent, leaf, mode = member_location(stage_fd, bin_fd, name)
            created[name] = write_staged(parent, leaf, payload, mode)
        def stage_anchor():
            anchored_slot(root_fd, root, uid, stage, stage_fd, bin_fd)
        readback = verify_stage(stage_fd, bin_fd, files, uid, stage_anchor)
        need(readback == created, "stage changed after writing")
        os.fsync(bin_fd)
        os.fsync(stage_fd)
        verify_member_stamps(stage_fd, bin_fd, files, created, stage_anchor)
        rename_noreplace(root_fd, stage, slot)
        committed = True
        # Any failure from here means uncertain published durability. Never
        # remove/replace a visible slot or automatically reattempt install.
        try:
            os.fsync(root_fd)
            def published_anchor():
                anchored_slot(root_fd, root, uid, slot, stage_fd, bin_fd)
            readback = verify_stage(stage_fd, bin_fd, files, uid, published_anchor)
            need(readback == created, "published file identity changed")
            verify_member_stamps(stage_fd, bin_fd, files, readback, published_anchor)
        except (OSError, BundleError) as exc:
            raise BundleError("published slot needs explicit verification; no retry") from exc
        return {"status": "installed_inactive", "slot": slot, "archive_sha256": expected_sha,
                "source_commit": manifest["source_commit"], "arch": arch, "kind": kind,
                "rank_cli": kind == "rank-host"}
    except (OSError, BundleError) as exc:
        if stage_created and not committed and not cleanup_stage(root_fd, root, stage, stage_fd, bin_fd, uid, created):
            raise BundleError("staged bundle needs explicit verification; no retry") from exc
        raise
    finally:
        for fd in (bin_fd, stage_fd, root_fd):
            if fd is not None:
                os.close(fd)

def verify_installed(data, expected_sha, kind, arch, source_commit, root, version=VERSION):
    need(arch == native_arch(), "bundle is not native to this Linux system")
    files, _ = validate_bundle(data, expected_sha, kind, arch, source_commit, version)
    uid, root_fd = private_root(root)
    slot = f"lxseek-plugin-{kind}-linux-{arch}-v{version}-{source_commit}"
    slot_fd = bin_fd = None
    try:
        slot_fd = open_dir(slot, root_fd, uid)
        bin_fd = open_dir("bin", slot_fd, uid)
        def installed_anchor():
            anchored_slot(root_fd, root, uid, slot, slot_fd, bin_fd)
        readback = verify_stage(slot_fd, bin_fd, files, uid, installed_anchor)
        verify_member_stamps(slot_fd, bin_fd, files, readback, installed_anchor)
        return {"status": "installed_bytes_verified", "slot": slot, "archive_sha256": expected_sha,
                "arch": arch, "kind": kind, "source_commit": source_commit, "rank_cli": kind == "rank-host"}
    except (OSError, BundleError) as exc:
        raise BundleError("installed slot needs explicit verification; no retry") from exc
    finally:
        for fd in (bin_fd, slot_fd, root_fd):
            if fd is not None:
                os.close(fd)

def output_parent_anchor(fd, path, uid):
    a, b = os.fstat(fd), path_stat(path)
    need(stat.S_ISDIR(a.st_mode) and stat.S_ISDIR(b.st_mode)
         and a.st_uid == b.st_uid == uid and not a.st_mode & 0o022
         and a.st_mode == b.st_mode and (a.st_dev, a.st_ino) == (b.st_dev, b.st_ino),
         "archive output parent changed")

def create_new_file(path, data):
    # Create a private sibling first. No partial archive can appear under
    # the requested output name; only exact atomic no-replace promotion.
    path = path.absolute()
    parent = path.parent
    uid = os.geteuid()
    need(uid != 0 and uid == os.getuid() and parent.resolve(strict=True) == parent,
         "ordinary user canonical archive parent required")
    parent_fd = os.open(parent, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW | os.O_CLOEXEC)
    stage = ".archive-stage-" + secrets.token_hex(16)
    stamp = None
    committed = stage_attempted = False
    try:
        output_parent_anchor(parent_fd, parent, uid)
        try:
            path_stat(path.name, parent_fd)
        except FileNotFoundError:
            pass
        else:
            raise BundleError("archive output exists; never overwritten")
        stage_attempted = True
        stamp = write_staged(parent_fd, stage, data, 0o600)
        need(read_staged(parent_fd, stage, data, 0o600, uid) == stamp, "archive stage identity changed")
        output_parent_anchor(parent_fd, parent, uid)
        need(file_stamp(path_stat(stage, parent_fd)) == stamp, "archive stage changed")
        rename_noreplace(parent_fd, stage, path.name)
        committed = True
        try:
            os.fsync(parent_fd)
            # rename updates ctime on Linux; prove exact same inode and all
            # bytes after promotion, allowing only that rename metadata.
            readback = read_staged(parent_fd, path.name, data, 0o600, uid)
            need(readback[:-1] == stamp[:-1], "archive output identity changed")
            output_parent_anchor(parent_fd, parent, uid)
            need(file_stamp(path_stat(path.name, parent_fd)) == readback, "archive output changed")
        except (OSError, BundleError) as exc:
            raise BundleError("published archive needs explicit verification; no retry") from exc
    except (OSError, BundleError) as exc:
        if not committed:
            try:
                current = file_stamp(path_stat(stage, parent_fd))
            except FileNotFoundError:
                current = None
            except OSError:
                raise BundleError("archive stage needs explicit verification; no retry") from exc
            if current is None and stage_attempted:
                # Cannot prove a failed creation/rename did not move the
                # stage or publish a target between syscalls. Report unknown.
                raise BundleError("archive stage needs explicit verification; no retry") from exc
            if current is not None:
                try:
                    output_parent_anchor(parent_fd, parent, uid)
                    need(stamp is not None and current == stamp and
                         file_stamp(path_stat(stage, parent_fd)) == stamp, "archive stage changed")
                    os.unlink(stage, dir_fd=parent_fd)
                    os.fsync(parent_fd)
                except (OSError, BundleError):
                    raise BundleError("archive stage needs explicit verification; no retry") from exc
        raise
    finally:
        os.close(parent_fd)

def main():
    p = argparse.ArgumentParser(description=__doc__)
    sub = p.add_subparsers(dest="op", required=True)
    for action in ("create", "verify", "install", "verify-installed"):
        s = sub.add_parser(action)
        s.add_argument("--kind", required=True, choices=KINDS)
        s.add_argument("--arch", required=True, choices=ARCH)
        s.add_argument("--source-commit", required=True)
        s.add_argument("--archive", required=True, type=Path)
        if action == "create":
            s.add_argument("--source-root", required=True, type=Path)
            s.add_argument("--bin-dir", required=True, type=Path)
        else:
            s.add_argument("--expected-sha256", required=True)
            s.add_argument("--host-version", required=True)
        if action in ("install", "verify-installed"):
            s.add_argument("--private-xdg-root", required=True, type=Path)
    a = p.parse_args()
    try:
        if a.op == "create":
            locks, license_bytes = source_identity(a.source_root, a.source_commit, a.kind)
            files = {"LICENSE": license_bytes, **{
                "bin/" + n: bounded_file(a.bin_dir / n, MAX_FILE) for n in KINDS[a.kind]}}
            data = create_bundle(a.kind, a.arch, a.source_commit, locks, files)
            create_new_file(a.archive, data)
            print(json_bytes({"status": "candidate_created", "bytes": len(data), "sha256": sha(data)}).decode(), end="")
        elif a.op == "verify":
            data = bounded_file(a.archive, MAX_ARCHIVE)
            _, m = validate_bundle(data, a.expected_sha256, a.kind, a.arch, a.source_commit, a.host_version)
            print(json_bytes({"status": "candidate_verified", "manifest": m}).decode(), end="")
        else:
            data = bounded_file(a.archive, MAX_ARCHIVE)
            operation = install_bundle if a.op == "install" else verify_installed
            receipt = operation(data, a.expected_sha256, a.kind, a.arch, a.source_commit,
                                a.private_xdg_root, a.host_version)
            print(json_bytes(receipt).decode(), end="")
    except BundleError as exc:
        p.exit(2, str(exc) + "\n")
    except (OSError, ValueError, KeyError, TypeError, RuntimeError, RecursionError):
        p.exit(2, "bundle operation failed; preserve existing installations\n")
if __name__ == "__main__":
    main()
