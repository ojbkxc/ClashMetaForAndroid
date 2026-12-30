#!/usr/bin/env python3
"""Offline verifier for the separately approved official x86_64 Meow control
fixture ONLY. This is not the project's prior source-built offline pin, a
release installer, a downloader, or an executable runner.
"""
import argparse
import gzip
import hashlib
import io
import json
import os
from pathlib import Path
import stat
import struct
import sys
import tarfile
import tempfile

SOURCE = "5ace53975cb654b8d26b7359bbe7390cb2c7ef61"
VERSION = "v0.34.1"
PREFIX = "meow-v0.34.1-x86_64-unknown-linux-gnu"
ARCHIVE_BYTES = 11_432_991
ARCHIVE_SHA256 = "d67704df941b612aa70fdc93a61bd3dfac850c6d3a6c69ee75f5b7efb0edf7a3"
TAR_BYTES = 25_958_400
BINARY_BYTES = 23_846_056
BINARY_SHA256 = "b6973d000b285343db527a0015a75d69203d353218c6a26f34f8bb78142edfca"
MEMBERS = {
    PREFIX: (0o755, 0, None),
    PREFIX + "/README.md": (0o644, 41_823, "2a003007df540e7b2120b917bec9294641548b0290516ccbb5d369edb95f986b"),
    PREFIX + "/skills": (0o755, 0, None),
    PREFIX + "/skills/meow-cli": (0o755, 0, None),
    PREFIX + "/skills/meow-cli/SKILL.md": (0o644, 13_759, "1ae28cdcb4da2c1a5325360d25a1c3c7651aa6be9fd1475891d8b387df421647"),
    PREFIX + "/meow": (0o755, BINARY_BYTES, BINARY_SHA256),
    PREFIX + "/meow-cli": (0o755, 2_046_920, "d2f05fcbf54f045596b63ecd30d862ed653c4c71669b8b9dfea77bca51522623"),
    PREFIX + "/LICENSE": (0o644, 1_057, "b7a39018faacfd98597da373045fbacf2c3f134fd755e553894a6a9adad38db5"),
}


class Reject(ValueError):
    pass


def require(condition, reason):
    if not condition:
        raise Reject(reason)


def sha(data):
    return hashlib.sha256(data).hexdigest()


def inspect_tar(raw, members, wanted):
    """Private bounded structural checker; official caller passes only pins above."""
    seen = set()
    cursor = 0
    payload = None
    with tarfile.open(fileobj=io.BytesIO(raw), mode="r:") as archive:
        for member in archive:
            # tarfile normalizes the trailing slash of directory names; no
            # other path normalization, metadata extensions or hidden records.
            name = member.name.rstrip("/") if member.isdir() else member.name
            require(name in members and name not in seen, "unexpected tar member")
            require(member.offset == cursor and member.offset_data == cursor + 512,
                    "hidden tar records")
            require(not member.pax_headers and not member.linkname and not member.sparse,
                    "extended/link/sparse tar member")
            mode, size, digest = members[name]
            require(member.mode == mode and member.size == size, "unexpected member metadata")
            if digest is None:
                require(member.type == tarfile.DIRTYPE and size == 0, "unexpected member type")
            else:
                require(member.type in (tarfile.REGTYPE, tarfile.AREGTYPE), "unexpected member type")
                file = archive.extractfile(member)
                require(file is not None, "missing member bytes")
                with file:
                    data = file.read(size + 1)
                require(len(data) == size and sha(data) == digest, "member digest/size mismatch")
                if name == wanted:
                    payload = data
            cursor = member.offset_data + ((size + 511) // 512) * 512
            seen.add(name)
    require(seen == set(members) and payload is not None, "incomplete official inventory")
    require(len(raw) - cursor >= 1024 and all(b == 0 for b in raw[cursor:]),
            "nonzero/missing tar termination")
    return payload


def verified_binary(compressed):
    require(len(compressed) == ARCHIVE_BYTES and sha(compressed) == ARCHIVE_SHA256,
            "official compressed archive identity mismatch")
    # Never stream arbitrary compressed input into a filesystem. Read only the
    # exact pinned archive and bound the inflated bytes before tar parsing.
    with gzip.GzipFile(fileobj=io.BytesIO(compressed), mode="rb") as f:
        raw = f.read(TAR_BYTES + 1)
        require(len(raw) == TAR_BYTES and f.read(1) == b"", "official expanded size mismatch")
    binary = inspect_tar(raw, MEMBERS, PREFIX + "/meow")
    require(len(binary) == BINARY_BYTES and sha(binary) == BINARY_SHA256,
            "official binary identity mismatch")
    require(binary.startswith(b"\x7fELF\x02\x01\x01")
            and struct.unpack_from("<H", binary, 18)[0] == 62
            and struct.unpack_from("<H", binary, 16)[0] in (2, 3),
            "unexpected ELF64 x86_64 native artifact")
    return binary


def exact_archive(path):
    require(path.is_absolute() and path.resolve(strict=True) == path, "explicit canonical archive required")
    flags = os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW | os.O_NONBLOCK
    fd = os.open(path, flags)
    with os.fdopen(fd, "rb") as f:
        before = os.fstat(f.fileno())
        require(stat.S_ISREG(before.st_mode) and before.st_size == ARCHIVE_BYTES, "archive size/type")
        data = f.read(ARCHIVE_BYTES + 1)
        after = os.fstat(f.fileno())
        named = path.lstat()
        require((before.st_dev, before.st_ino, before.st_size, before.st_mode)
                == (after.st_dev, after.st_ino, after.st_size, after.st_mode)
                == (named.st_dev, named.st_ino, named.st_size, named.st_mode),
                "archive identity changed")
    return verified_binary(data)


def private_parent(path):
    require(os.getuid() == os.geteuid() != 0, "ordinary non-root owner required")
    require(path.is_absolute() and path.parent.resolve(strict=True) == path.parent, "explicit private output required")
    require(path.name == "meow-control-fixture", "fixed fixture executable basename required")
    m = path.parent.lstat()
    require(stat.S_ISDIR(m.st_mode) and m.st_uid == os.geteuid() and stat.S_IMODE(m.st_mode) == 0o700,
            "private owner directory mode")
    for ancestor in path.parent.parents:
        meta = ancestor.lstat()
        require(stat.S_ISDIR(meta.st_mode) and meta.st_uid in (0, os.geteuid())
                and (meta.st_mode & 0o022 == 0 or meta.st_mode & stat.S_ISVTX),
                "unsafe output ancestry")
    return m


def publish(path, binary):
    parent = private_parent(path)
    require(len(binary) == BINARY_BYTES and sha(binary) == BINARY_SHA256, "binary prepublish mismatch")
    # Fresh private sibling, verify complete bytes before granting execute,
    # then atomic no-overwrite hard link in our single owner-only directory.
    # No archive extraction or overwrite; failed publication keeps the old file.
    fd, name = tempfile.mkstemp(prefix=".control-fixture-", dir=path.parent)
    staged = Path(name)
    created = os.fstat(fd)
    try:
        with os.fdopen(fd, "w+b") as f:
            f.write(binary)
            f.flush()
            os.fsync(f.fileno())
            f.seek(0)
            require(sha(f.read(BINARY_BYTES + 1)) == BINARY_SHA256, "staged binary readback mismatch")
            os.fchmod(f.fileno(), 0o500)
            os.fsync(f.fileno())
            before = os.fstat(f.fileno())
            actual_parent = private_parent(path)
            require((parent.st_dev, parent.st_ino) == (actual_parent.st_dev, actual_parent.st_ino),
                    "private directory changed")
            named = staged.lstat()
            require((before.st_dev, before.st_ino) == (named.st_dev, named.st_ino)
                    and before.st_nlink == 1 and stat.S_IMODE(before.st_mode) == 0o500,
                    "staged binary identity changed")
            os.link(staged, path, follow_symlinks=False)
            # After promotion, preserve visible file on uncertain outcome.
            staged.unlink()
            actual = path.lstat()
            require(stat.S_ISREG(actual.st_mode) and actual.st_uid == os.geteuid()
                    and actual.st_nlink == 1 and stat.S_IMODE(actual.st_mode) == 0o500
                    and (actual.st_dev, actual.st_ino) == (before.st_dev, before.st_ino)
                    and actual.st_size == BINARY_BYTES, "published binary identity changed")
            f.seek(0)
            require(sha(f.read(BINARY_BYTES + 1)) == BINARY_SHA256, "published binary readback mismatch")
        parent_fd = os.open(path.parent, os.O_DIRECTORY | os.O_RDONLY | os.O_CLOEXEC | os.O_NOFOLLOW)
        try:
            os.fsync(parent_fd)
        finally:
            os.close(parent_fd)
    finally:
        # Only the uniquely owned staging file, never an existing destination.
        try:
            leftover = staged.lstat()
        except FileNotFoundError:
            leftover = None
        if leftover is not None and stat.S_ISREG(leftover.st_mode) and (
            leftover.st_dev, leftover.st_ino
        ) == (created.st_dev, created.st_ino):
            staged.unlink()


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--archive", type=Path, required=True)
    p.add_argument("--output", type=Path, required=True)
    a = p.parse_args()
    try:
        binary = exact_archive(a.archive)
        publish(a.output, binary)
    except (Reject, OSError, EOFError, tarfile.TarError, gzip.BadGzipFile) as e:
        sys.exit(str(e) if isinstance(e, Reject) else "official control fixture verification failed")
    print(json.dumps({
        "kind": "official_public_control_fixture",
        "source_commit": SOURCE,
        "version": VERSION,
        "arch": "amd64",
        "archive_bytes": ARCHIVE_BYTES,
        "archive_sha256": ARCHIVE_SHA256,
        "binary_bytes": BINARY_BYTES,
        "binary_sha256": BINARY_SHA256,
        "production_default": False,
        "old_source_build_equivalent": False,
        "executed": False,
    }, sort_keys=True, separators=(",", ":")))


if __name__ == "__main__":
    main()
