"""Offline roles/leases for a future unified release. No API calls or mutations.

The existing Android signed-pair gate remains exactly four files. This module
only models a separate, add-only desktop attachment after independent same-
source artifact, signature, architecture and public byte verification.
"""
from __future__ import annotations

from dataclasses import dataclass
from enum import Enum
import hashlib
from pathlib import Path
import re

from package_rust_desktop import expected_asset_names, VERSION_RE
from publish_dual_release import asset_names, MAX_APK

REPO = "ojbkxc/ClashMetaForAndroid"
HASH = re.compile(r"sha256:[0-9a-f]{64}")
COMMIT = re.compile(r"[0-9a-f]{40}")


class Refused(ValueError):
    pass


def need(condition, reason):
    if not condition:
        raise Refused(reason)


class Role(Enum):
    GO_APK = "android-go-apk"
    GO_SHA = "android-go-sha"
    RUST_PREVIEW = "android-rust-manual-preview"
    RUST_SHA = "android-rust-manual-preview-sha"
    DESKTOP = "desktop-portable-or-cli"
    DESKTOP_SHA = "desktop-sha"
    DESKTOP_SUMS = "desktop-sums"


def expected_roles(version: str) -> dict[str, Role]:
    need(isinstance(version, str) and VERSION_RE.fullmatch(version) is not None, "invalid release version")
    a = asset_names(version)
    roles = {a["go"]: Role.GO_APK, a["go_sha"]: Role.GO_SHA,
             a["rust"]: Role.RUST_PREVIEW, a["rust_sha"]: Role.RUST_SHA}
    for name in expected_asset_names(version):
        need(name not in roles, "duplicate release role")
        roles[name] = Role.DESKTOP_SHA if name.endswith(".sha256") else Role.DESKTOP
    roles["SHA256SUMS.txt"] = Role.DESKTOP_SUMS
    need(len(roles) == 21, "unexpected release role inventory")
    return roles


def role_names(version: str, layout: str) -> set[str]:
    roles = expected_roles(version)
    android = {n for n, r in roles.items() if r in
               (Role.GO_APK, Role.GO_SHA, Role.RUST_PREVIEW, Role.RUST_SHA)}
    desktop = set(roles) - android
    need(layout in ("android", "desktop", "combined"), "unknown release layout")
    return {"android": android, "desktop": desktop, "combined": set(roles)}[layout]


@dataclass(frozen=True)
class Asset:
    id: int
    name: str
    size: int
    digest: str
    state: str
    url: str


def asset_row(raw, tag: str, allowed: set[str]) -> Asset:
    try:
        a = Asset(raw["id"], raw["name"], raw["size"], raw["digest"],
                  raw["state"], raw["browser_download_url"])
    except (KeyError, TypeError):
        raise Refused("invalid release asset metadata") from None
    need(type(a.id) is int and a.id > 0 and isinstance(a.name, str) and a.name in allowed
         and type(a.size) is int and 0 < a.size <= MAX_APK
         and isinstance(a.digest, str) and HASH.fullmatch(a.digest) is not None
         and a.state == "uploaded"
         and a.url == f"https://github.com/{REPO}/releases/download/{tag}/{a.name}",
         "invalid release asset identity")
    return a


def asset_inventory(rows, tag: str, allowed: set[str], *, complete: bool) -> dict[str, Asset]:
    need(isinstance(rows, list), "invalid release asset list")
    items = [asset_row(raw, tag, allowed) for raw in rows]
    by_name = {a.name: a for a in items}
    need(len(items) == len(by_name) == len({a.id for a in items}), "duplicate asset name or id")
    if complete:
        need(set(by_name) == allowed, "incomplete release inventory")
    return by_name


@dataclass(frozen=True)
class Release:
    id: int
    tag: str
    source: str
    title: str
    body: str
    draft: bool
    prerelease: bool
    assets: tuple[Asset, ...]

    def metadata(self):
        return (self.id, self.tag, self.source, self.title, self.body, self.draft, self.prerelease)


def release_snapshot(raw, version: str, layout: str, *, tag_sha: str,
                     complete: bool = True) -> Release:
    names = role_names(version, layout)
    tag = f"desktop-v{version}" if layout == "desktop" else f"v{version}"
    try:
        a = release_snapshot_fields(raw, tag, tag_sha, layout)
        assets = asset_inventory(raw["assets"], tag, names, complete=complete)
    except (KeyError, TypeError):
        raise Refused("invalid release snapshot") from None
    return Release(*a, tuple(sorted(assets.values(), key=lambda x: x.name)))


def release_snapshot_fields(raw, tag, tag_sha, layout):
    need(type(raw["id"]) is int and raw["id"] > 0 and raw["tag_name"] == tag
         and isinstance(tag_sha, str) and COMMIT.fullmatch(tag_sha) is not None
         and raw["target_commitish"] == tag_sha and isinstance(raw["name"], str)
         and isinstance(raw["body"], str) and raw["draft"] is False
         and raw["prerelease"] is (layout == "desktop"), "invalid release/source identity")
    return (raw["id"], tag, tag_sha, raw["name"], raw["body"], raw["draft"], raw["prerelease"])


def check_same_source(android: Release, desktop_source: str, latest_id: int) -> None:
    # desktop_source must be independently authenticated by exact workflow run,
    # artifact digest and archive manifest; it is NOT established by this function.
    need(android.tag.startswith("v") and android.prerelease is False
         and android.id == latest_id and android.source == desktop_source,
         "desktop candidate does not match current stable source/latest")


def check_file_inventory(directory: Path, version: str, layout: str) -> dict[str, tuple[int, str]]:
    """Actual byte+sidecar checks, not signatures, headers or source provenance."""
    names = role_names(version, layout)
    files = {p.name: p for p in directory.iterdir()}
    need(set(files) == names, "unexpected local release files")
    measured = {}
    for name, path in files.items():
        need(path.is_file() and not path.is_symlink() and 0 < path.stat().st_size <= MAX_APK,
             "invalid local release file")
        with path.open("rb") as stream:
            digest = hashlib.file_digest(stream, "sha256").hexdigest()
        measured[name] = (path.stat().st_size, "sha256:" + digest)
    for name in names:
        if name.endswith(".sha256"):
            payload = name.removesuffix(".sha256")
            expected = f"{measured[payload][1].removeprefix('sha256:')}  {payload}\n".encode("ascii")
            need(files[name].read_bytes() == expected, "invalid release checksum sidecar")
    if "SHA256SUMS.txt" in names:
        roles = expected_roles(version)
        sums = "".join(f"{measured[n][1].removeprefix('sha256:')}  {n}\n"
                       for n in sorted(names) if roles[n] is Role.DESKTOP).encode("ascii")
        need(files["SHA256SUMS.txt"].read_bytes() == sums, "invalid desktop checksum index")
    return measured


def merge_receipts(old: Release, uploaded: dict[str, Asset], version: str) -> dict[str, Asset]:
    android = {a.name: a for a in old.assets}
    need(set(android) == role_names(version, "android"), "old Android assets not exact")
    need(set(uploaded) <= role_names(version, "desktop")
         and all(n == a.name for n, a in uploaded.items()), "non-desktop upload receipt")
    known = {**android, **uploaded}
    need(len({a.id for a in known.values()}) == len(known), "reused upload asset id")
    return known


def rollback_additions(old: Release, current: Release, uploaded: dict[str, Asset],
                       version: str) -> tuple[int, ...]:
    """Return only observed owned desktop IDs; caller must reverify before writes.

    Refuse any foreign metadata/assets or missing original Android asset.
    This is a pure plan, not an atomic GitHub transaction or API authorization.
    """
    known = merge_receipts(old, uploaded, version)
    observed = {a.name: a for a in current.assets}
    need(old.metadata() == current.metadata()
         and all(observed.get(a.name) == a for a in old.assets)
         and all(known.get(n) == a for n, a in observed.items()),
         "attachment ownership changed; preserve existing release")
    return tuple(sorted(a.id for n, a in observed.items() if n in uploaded))


def verify_combined(old: Release, current: Release, uploaded: dict[str, Asset],
                    version: str) -> None:
    need(set(uploaded) == role_names(version, "desktop"), "missing desktop upload receipts")
    known = merge_receipts(old, uploaded, version)
    rollback_additions(old, current, uploaded, version)
    need({a.name: a for a in current.assets} == known, "combined inventory differs from receipts")
