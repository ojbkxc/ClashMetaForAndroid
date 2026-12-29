#!/usr/bin/env python3
"""Verify the packaged home globe texture, compiled connection view and JNI.
Exact JPEG content is checked after ZIP decompression (store/deflate both OK).
AAPT2 resource metadata, not a guessed resource pathname, binds it into APK.
This is a packaging gate, not a device/rendering or network availability test.
"""
import argparse
from collections import Counter
from dataclasses import dataclass, field
import hashlib
import importlib.util
from pathlib import Path
import re
import shutil
import struct
import subprocess
import tempfile
from zipfile import ZipFile, BadZipFile

_spec = importlib.util.spec_from_file_location(
    "globe_connection_gate", Path(__file__).with_name("verify-connection-jni.py")
)
_jni = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(_jni)
APK_PACKAGE = "com.lxseek.alpha"
TEXTURE_SHA = "5703db162a3da480e75d184bd28dbb2c6d46dd4bb0893f40e4e85cfc881f18c2"
TEXTURE_SIZE = 33753
TEXTURE_NAME = "home_globe_earth_texture"
COLLAPSED = "0_resource_name_obfuscated"
VIEW = "com.github.kr328.clash.design.view.HomeGlobeButton"
VIEW_DEX = "L" + VIEW.replace(".", "/") + ";"
JNI_MEMBER = "nativeQueryHomeRegionNames"
JNI_SYMBOL = "Java_com_github_kr328_clash_core_bridge_Bridge_" + JNI_MEMBER
GO_SYMBOL = "queryHomeRegionNames"
STRING = "Ljava/lang/String;"
ANDROID_URI = "http://schemas.android.com/apk/res/android"
MAX_LAYOUT = 2 * 1024 * 1024


@dataclass
class Resource:
    package: str
    ident: int
    kind: str
    name: str
    values: list = field(default_factory=list)  # (configuration, file path or None)


def parse_resources(dump):
    """Actual AAPT2 dump resources grammar (including collapsed resource names)."""
    package = None
    resource = None
    records = []
    for line in dump.splitlines():
        match = re.match(r"^\s*Package name=(\S+) id=([0-9a-fA-F]+)\b", line)
        if match:
            package = match.group(1)
            resource = None
            continue
        if re.match(r"^\s*type\s+", line):
            resource = None
            continue
        match = re.match(r"^\s*resource\s+(0x[0-9a-fA-F]{8})\s+([\w-]+)/([^\s]+)", line)
        if match:
            if package is None:
                raise ValueError("resource record outside package")
            resource = Resource(package, int(match.group(1), 16), match.group(2), match.group(3))
            records.append(resource)
            continue
        if resource is None:
            continue
        match = re.match(r"^\s*\(([^)]*)\)\s+(.*)$", line)
        if match:
            file = re.match(r"^\(file\)\s+(\S+)(?:\s|$)", match.group(2))
            resource.values.append((match.group(1), file.group(1) if file else None))
    app = [r for r in records if r.package == APK_PACKAGE]
    if not app or len({r.ident for r in app}) != len(app):
        raise ValueError("missing/duplicate app resource IDs")
    return app


def jpeg_dimensions(data):
    """Bounded header-only JPEG dimensions; never decode untrusted image data."""
    if not data.startswith(b"\xff\xd8"):
        raise ValueError("canonical globe resource is not JPEG")
    i = 2
    while i + 4 <= len(data):
        if data[i] != 0xff:
            raise ValueError("malformed JPEG marker")
        while i < len(data) and data[i] == 0xff:
            i += 1
        if i >= len(data):
            break
        marker = data[i]
        i += 1
        if marker in (0xd9, 0xda):
            break
        if marker in (0x01, 0xd8, *range(0xd0, 0xd8)):
            continue
        length = struct.unpack_from(">H", data, i)[0]
        if length < 2 or i + length > len(data):
            raise ValueError("bad JPEG segment size")
        if marker in (0xc0, 0xc1, 0xc2, 0xc3, 0xc5, 0xc6, 0xc7, 0xc9, 0xca, 0xcb, 0xcd, 0xce, 0xcf):
            if length < 8:
                raise ValueError("bad JPEG frame")
            height, width = struct.unpack_from(">HH", data, i + 3)
            return width, height
        i += length
    raise ValueError("JPEG missing a frame header")


def verify_texture(archive, records):
    entries = [i for i in archive.infolist() if not i.is_dir()]
    counts = Counter(i.filename for i in entries)
    if counts["resources.arsc"] != 1:
        raise ValueError("missing/duplicate APK resource table")
    # Size prefilter is exact and keeps work bounded even for large native libs.
    found = []
    for info in entries:
        if info.file_size != TEXTURE_SIZE:
            continue
        data = archive.read(info)
        if hashlib.sha256(data).hexdigest() == TEXTURE_SHA:
            if jpeg_dimensions(data) != (512, 256):
                raise ValueError("globe texture must be 512x256")
            found.append(info.filename)
    if len(found) != 1 or counts[found[0]] != 1:
        raise ValueError("expected one exact 512x256 globe JPEG; re-encoding needs explicit reviewed canonical update")
    path = found[0]
    # A loose duplicate asset or dead ZIP entry cannot satisfy a drawable gate.
    linked = [r for r in records if any(v[1] == path for v in r.values)]
    named = [r for r in records if r.kind == "drawable" and r.name == TEXTURE_NAME]
    if (len(linked) != 1 or linked[0].kind != "drawable" or
            linked[0].name not in (TEXTURE_NAME, COLLAPSED) or
            (named and named != linked)):
        raise ValueError("canonical globe JPEG not exclusively bound to app drawable")
    values = linked[0].values
    if len(values) != 1 or not re.fullmatch(r"nodpi(?:-v\d+)?", values[0][0]):
        raise ValueError("globe drawable missing unique nodpi configuration")
    return path, linked[0].ident


def parse_xmltree(text):
    """Return each actual element with its own attributes, never a neighbor's."""
    elements = []
    current = None
    for line in text.splitlines():
        node = re.match(r"^\s*E:\s+(\S+)", line)
        if node:
            current = (node.group(1), {})
            elements.append(current)
            continue
        attr = re.match(r"^\s*A:\s+(?:http://schemas.android.com/apk/res/android:|android:)([\w_]+)\(0x[0-9a-fA-F]+\)=(.*)$", line)
        if attr and current is not None:
            name, val = attr.groups()
            if name in current[1]:
                raise ValueError("duplicate compiled XML attribute")
            current[1][name] = val.strip()
    return elements


def verify_layout(archive, records, dump_xml):
    counts = Counter(archive.namelist())
    named_layouts = [r for r in records if r.kind == "layout" and r.name == "design_main"]
    layouts = [r for r in records if r.kind == "layout"]
    # Read only actual layout files registered in the resource table. A raw
    # string-pool prefilter is an optimization, never the acceptance proof.
    paths = {p for r in layouts for _, p in r.values if p}
    matches = []
    for path in sorted(paths):
        if counts[path] != 1:
            raise ValueError("missing/duplicate registered layout file")
        info = archive.getinfo(path)
        if info.file_size > MAX_LAYOUT:
            raise ValueError("oversized compiled layout")
        raw = archive.read(info)
        if VIEW.encode() not in raw and VIEW.encode("utf-16le") not in raw:
            continue
        elements = parse_xmltree(dump_xml(path))
        globes = [attrs for tag, attrs in elements if tag == VIEW]
        if globes:
            matches.append((path, elements, globes))
    if not matches or any(len(m[2]) != 1 for m in matches):
        raise ValueError("expected one compiled globe view per home layout configuration")
    matched_paths = {m[0] for m in matches}
    linked = [r for r in layouts if any(v[1] in matched_paths for v in r.values)]
    if (len(linked) != 1 or linked[0].name not in ("design_main", COLLAPSED) or
            (named_layouts and named_layouts != linked)):
        raise ValueError("compiled globe outside the single home layout")
    # AAPT2 can create API-qualified layout variants. Every actual config
    # of the same logical home layout must have the one valid globe.
    vals = linked[0].values
    if ({path for _, path in vals} != matched_paths or
            len({config for config, _ in vals}) != len(vals)):
        raise ValueError("a compiled home layout configuration has no globe")
    verified_ids = set()
    named_ids = [r for r in records if r.kind == "id" and r.name == "status_icon"]
    for path, elements, (attrs,) in matches:
        match = re.fullmatch(r"@(0x[0-9a-fA-F]{8})", attrs.get("id", ""))
        if not match:
            raise ValueError("home globe has no actual compiled ID")
        ident = int(match.group(1), 16)
        verified_ids.add(ident)
        ids = [r for r in records if r.ident == ident and r.kind == "id"]
        if (len(ids) != 1 or ids[0].name not in ("status_icon", COLLAPSED) or
                (named_ids and named_ids != ids) or
                sum(element_attrs.get("id") == attrs["id"] for _, element_attrs in elements) != 1):
            raise ValueError("home globe ID missing, misbound or duplicated")
        for dimension in ("layout_width", "layout_height"):
            if not re.fullmatch(r"132(?:\.0+)?dp", attrs.get(dimension, "")):
                raise ValueError("home globe touch dimensions changed")
        for flag in ("enabled", "clickable", "focusable"):
            if attrs.get(flag) != "false":
                raise ValueError("home globe must wait for actual runtime state")
    if len(verified_ids) != 1:
        raise ValueError("home globe ID differs by layout configuration")
    # Data Binding extracts android:onClick into generated code; compiled
    # resource checks must not mistake a plain onClick string for that proof.
    return ", ".join(sorted(matched_paths))


class GlobeDex(_jni.NativeDex):
    def view_constructors(self):
        for index in range(self.u32(0x60)):
            off = self.item(0x60, index, 32)
            if self.type(self.u32(off)) != VIEW_DEX:
                continue
            class_access = self.u32(off + 4)
            cursor = self.u32(off + 24)
            methods = []
            if cursor:
                counts = []
                for _ in range(4):
                    count, cursor = self.uleb(cursor)
                    counts.append(count)
                for count in counts[:2]:
                    for _ in range(count):
                        _, cursor = self.uleb(cursor)
                        _, cursor = self.uleb(cursor)
                for count in counts[2:]:
                    member = 0
                    for _ in range(count):
                        delta, cursor = self.uleb(cursor)
                        member += delta
                        access, cursor = self.uleb(cursor)
                        code, cursor = self.uleb(cursor)
                        owner, name, result, args = self.method(member)
                        if owner != VIEW_DEX:
                            raise ValueError("globe DEX method owner mismatch")
                        if name == "<init>" and result == "V" and args == ("Landroid/content/Context;", "Landroid/util/AttributeSet;"):
                            concrete = (code and code + 16 <= len(self.data) and self.u32(code + 12)
                                        and code + 16 + 2 * self.u32(code + 12) <= len(self.data))
                            methods.append(bool(concrete and access & 0x50f == 0x001))
            yield class_access, methods


def verify_dex(archive):
    names = [n for n in archive.namelist()
             if re.fullmatch(r"classes(?:[2-9]|[1-9][0-9]+)?\.dex", n)]
    if not names or len(names) != len(set(names)):
        raise ValueError("missing/duplicate DEX")
    bridges, views = [], []
    for name in names:
        dex = GlobeDex(archive.read(name))
        bridges.extend(dex.bridge_methods(JNI_MEMBER))
        views.extend(dex.view_constructors())
    if len(bridges) != 1 or len(bridges[0]) != 1:
        raise ValueError("home globe JNI Bridge method missing/duplicated")
    result, args, flags, code = bridges[0][0]
    if result != STRING or args != (STRING,) or flags & 0x50f != 0x101 or code != 0:
        raise ValueError("home globe JNI must be public instance native (String)String")
    if len(views) != 1:
        raise ValueError("packaged HomeGlobeButton class missing/duplicated")
    flags, constructors = views[0]
    if flags & 0x601 != 0x001 or constructors != [True]:
        raise ValueError("packaged HomeGlobeButton must have a concrete public inflation constructor")


def verify_symbols(bridge, clash):
    if (not _jni.contains_symbol(bridge, JNI_SYMBOL, True) or
            not _jni.contains_symbol(bridge, GO_SYMBOL, False) or
            not _jni.contains_symbol(clash, GO_SYMBOL, True)):
        raise ValueError("home globe JNI bridge/Go dynamic symbol linkage missing")


def verify_native(archive):
    with tempfile.TemporaryDirectory() as directory:
        symbols = []
        for lib in ("libbridge.so", "libclash.so"):
            member = _jni.NATIVE + lib
            if archive.namelist().count(member) != 1:
                raise ValueError("missing/duplicate home globe JNI library")
            path = Path(directory) / lib
            with archive.open(member) as src, path.open("wb") as dst:
                shutil.copyfileobj(src, dst)
            symbols.append(subprocess.check_output(
                ["readelf", "--wide", "--dyn-syms", str(path)], text=True))
        verify_symbols(*symbols)


def verify(apk, aapt2):
    def dump(*args):
        return subprocess.check_output([str(aapt2), "dump", *args], text=True)
    records = parse_resources(dump("resources", str(apk)))
    with ZipFile(apk) as archive:
        texture_path, ident = verify_texture(archive, records)
        layout_path = verify_layout(archive, records,
                                    lambda p: dump("xmltree", str(apk), "--file", p))
        verify_dex(archive)
        verify_native(archive)
    print(f"Home globe APK: verified canonical 512x256 drawable 0x{ident:08x}; "
          f"registered layout {layout_path}; JNI/DEX definitions and linked ELF symbols. "
          "This is not a device or animation test.")


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--aapt2", required=True)
    parser.add_argument("apk")
    args = parser.parse_args()
    try:
        verify(args.apk, args.aapt2)
    except (OSError, ValueError, IndexError, KeyError, struct.error, BadZipFile,
            subprocess.CalledProcessError) as error:
        parser.exit(1, f"Home globe APK gate failed: {error}\n")
