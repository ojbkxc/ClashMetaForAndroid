"""Offline 21-asset replacement/recovery model; intentionally no network adapter.

This model verifies bytes, leases, transitions and rollback ownership only.
It does NOT authenticate signing, Actions provenance, or permission to publish.
Those remain separate prerequisites of any future reviewed live integration.
"""
from __future__ import annotations

from dataclasses import asdict, dataclass, replace
import hashlib
import json
import re
from pathlib import Path

import publish_dual_release as android
import release_asset_roles as roles

need = roles.need


@dataclass(frozen=True)
class Observed:
    release: roles.Release
    tag_sha: str
    latest_id: int
    preserved: roles.Release
    preserved_tag_sha: str


def observed(raw, *, version, tag_sha, latest_id, preserved_raw, preserved_tag_sha):
    # GitHub ref and target_commitish are independent during a transition.
    # Parse assets/metadata strictly without pretending these two fields agree.
    current = roles.release_snapshot(raw, version, "combined",
        tag_sha=raw["target_commitish"], complete=False)
    preserved = roles.release_snapshot(preserved_raw, "2.0.3", "android",
        tag_sha=preserved_tag_sha)
    need(roles.COMMIT.fullmatch(tag_sha) and android.oid(latest_id),
         "invalid observed tag/latest")
    return Observed(current, tag_sha, latest_id, preserved, preserved_tag_sha)


SOLE_BASELINE_SOURCE = "6ede88b049e518669a9aa5be3ecde3e4c7c0a69e"


@dataclass(frozen=True)
class SoleObserved:
    """A distinct sole-release observation, never a missing legacy receipt."""
    release: roles.Release
    tag_sha: str
    latest_id: int
    other_release_ids: tuple[int, ...]
    other_tag_refs: tuple[str, ...]


def sole_observed(raw, *, version, tag_sha, latest_id, listed_release_ids, listed_tag_refs):
    # The caller must acquire both complete inventories via authenticated live
    # enumeration. No API error or missing detail request counts as absence.
    current = roles.release_snapshot(raw, version, "combined",
        tag_sha=raw["target_commitish"], complete=False)
    need(version == "2.0.4" and android.commit_sha(tag_sha)
         and android.oid(latest_id) and latest_id == current.id
         and type(listed_release_ids) in (list, tuple)
         and tuple(listed_release_ids) == (current.id,)
         and type(listed_tag_refs) is dict
         and listed_tag_refs == {"refs/tags/v2.0.4": tag_sha},
         "not exact sole stable release/tag inventory")
    return SoleObserved(current, tag_sha, latest_id, (), ())


def inventory(release):
    return {a.name: (a.size, a.digest) for a in release.assets}


def numbered(release):
    return {a.name: a for a in release.assets}


@dataclass(frozen=True)
class Plan:
    version: str
    code: int
    source: str
    previous: Observed
    new_title: str
    new_body: str
    backup: tuple[tuple[str, int, str], ...]
    candidate: tuple[tuple[str, int, str], ...]

    def digest(self):
        data = json.dumps(asdict(self), sort_keys=True, ensure_ascii=False,
                          separators=(",", ":")).encode("utf-8")
        return hashlib.sha256(data).hexdigest()


@dataclass(frozen=True)
class SoleReleasePlan(Plan):
    """New reviewed full replacement of the sole existing 200052 release."""
    previous: SoleObserved


def sole_release_notes(version, code, source):
    need(version == "2.0.4" and code == 200053 and android.commit_sha(source),
         "wrong sole publication metadata")
    return (
        "<!-- android-version-code: 200053 -->\n\n"
        "## 蓝星网络 v2.0.4\n\n"
        f"Android ARM64 · com.lxseek.alpha · 200053 · 同源 {source}\n\n"
        "- Go/Mihomo 正式 APK 保持历史签名和原下载更新地址。\n"
        "- 纯 Rust Android 为同源手动试用版，不进入自动更新通道；尚未完成真机全功能验收。\n"
        "- Windows AMD64/ARM64 的独立 EXE 为桌面启动版：双击打开管理窗口，避免并发启动重复实例。\n"
        "- Windows、macOS、Linux 各 AMD64/ARM64 提供同源可移植包；Linux 支持无桌面 Web 管理。\n"
        "- 两个 Android APK 包名及历史签名相同，不能同时安装。切换前请先断开 VPN 并备份设置。\n"
        "- 可选插件运行时和 Magisk 正式可刷包不随本次基础版默认发布。\n"
    )


def validate_sole_plan(plan):
    need(type(plan) is SoleReleasePlan and type(plan.previous) is SoleObserved,
         "wrong sole plan/observation type")
    old = plan.previous.release
    need(plan.version == "2.0.4" and type(plan.code) is int and plan.code == 200053
         and old.tag == "v2.0.4" and old.source == SOLE_BASELINE_SOURCE
         and plan.previous.tag_sha == old.source and android.oid(old.id)
         and plan.previous.latest_id == old.id and old.draft is False
         and old.prerelease is False and plan.previous.other_release_ids == ()
         and plan.previous.other_tag_refs == () and isinstance(old.body, str)
         and isinstance(old.title, str)
         and old.body.count("<!-- android-version-code:") == 1
         and "<!-- android-version-code: 200052 -->" in old.body
         and "<!-- android-rust-version-code:" not in old.body
         and "<!-- android-rust-pure-version-code:" not in old.body
         and android.commit_sha(plan.source) and plan.source != old.source,
         "wrong exact sole release baseline")
    allowed = roles.role_names(plan.version, "combined")
    checked = roles.asset_inventory(
        [{"id": a.id, "name": a.name, "size": a.size, "digest": a.digest,
          "state": a.state, "browser_download_url": a.url} for a in old.assets],
        old.tag, allowed, complete=True)
    need(tuple(sorted(checked.values(), key=lambda a: a.name)) == old.assets
         and len(plan.backup) == len(plan.candidate) == 21
         and set(mapping(plan.backup)) == set(mapping(plan.candidate)) == allowed
         and mapping(plan.backup) == inventory(old)
         and all(type(size) is int and 0 < size <= android.MAX_APK
                 and isinstance(dg, str) and roles.HASH.fullmatch(dg)
                 for _, size, dg in plan.candidate)
         and plan.new_title == android.asset_names(plan.version)["title"]
         and plan.new_body == sole_release_notes(plan.version, plan.code, plan.source),
         "bad sole replacement inventory")


def plan_sole_replacement(previous, version, code, source, backup_dir, signed_pair_dir, desktop_dir):
    backup = roles.check_file_inventory(backup_dir, version, "combined")
    candidate = {**roles.check_file_inventory(signed_pair_dir, version, "android"),
                 **roles.check_file_inventory(desktop_dir, version, "desktop")}
    plan = SoleReleasePlan(version, code, source, previous,
        android.asset_names(version)["title"], sole_release_notes(version, code, source),
        rows(backup), rows(candidate))
    validate_sole_plan(plan)
    return plan


@dataclass(frozen=True)
class AndroidPartialPlan(Plan):
    """Distinct reviewed plan type. Original desktop asset IDs are immutable."""
    desktop_source: str
    signed_pair_receipt_sha256: str
    signing_preflight_sha256: str
    preserved_backup: tuple[tuple[str, int, str], ...]


def verify_plan_backup(plan, backup_dir):
    need(roles.check_file_inventory(backup_dir, plan.version, "combined") == mapping(plan.backup),
         "backup no longer matches reviewed plan")
    if type(plan) is AndroidPartialPlan:
        need(roles.check_file_inventory(backup_dir.parent / "preserved-v203", "2.0.3", "android")
             == mapping(plan.preserved_backup), "preserved backup no longer matches plan")


def android_partial_notes(version, code, source, desktop_source):
    need(android.commit_sha(source) and android.commit_sha(desktop_source) and source != desktop_source,
         "invalid partial generation sources")
    return android.release_notes(version, code, source) + (
        "\n## 各平台构建来源\n\n"
        f"- Android Go 和纯 Rust：本次源码 {source}，内部版本 {code}。\n"
        f"- Windows、macOS、Linux：保留先前已验证的桌面制品，源码 {desktop_source}。"
        "本次未重新构建或替换这些平台，桌面校验清单及资产保持原样。\n"
        "- 发布标签指向 Android 新源码；桌面制品不是本次同源新构建。\n"
        f"<!-- desktop-source: {desktop_source} -->\n"
    )


def validate_partial_plan(plan):
    android_names = roles.role_names(plan.version, "android")
    desktop_names = roles.role_names(plan.version, "desktop")
    backup, candidate = mapping(plan.backup), mapping(plan.candidate)
    need(plan.version == "2.0.4" and plan.code == 200050
         and plan.previous.release.body.count("<!-- android-version-code:") == 1
         and "<!-- android-version-code: 200049 -->" in plan.previous.release.body
         and "<!-- android-rust-version-code:" not in plan.previous.release.body
         and "<!-- android-rust-pure-version-code:" not in plan.previous.release.body
         and plan.previous.release.tag == "v2.0.4"
         and plan.previous.tag_sha == plan.previous.release.source
         and plan.previous.latest_id == plan.previous.release.id
         and plan.previous.preserved.tag == "v2.0.3"
         and plan.previous.preserved_tag_sha == plan.previous.preserved.source
         and plan.source != plan.previous.release.source
         and set(backup) == set(candidate) == android_names | desktop_names
         and all(candidate[n] == backup[n] for n in desktop_names)
         and backup == inventory(plan.previous.release)
         and mapping(plan.preserved_backup) == inventory(plan.previous.preserved)
         and android.sha_hex(plan.signed_pair_receipt_sha256)
         and android.sha_hex(plan.signing_preflight_sha256)
         and plan.new_title == android.asset_names(plan.version)["title"]
         and plan.new_body == android_partial_notes(plan.version, plan.code, plan.source, plan.desktop_source),
         "invalid Android-only review plan")


def rows(measured):
    return tuple((name, size, digest) for name, (size, digest) in sorted(measured.items()))


def mapping(value):
    return {name: (size, digest) for name, size, digest in value}


def plan_replacement(previous, version, code, source, backup_dir, signed_pair_dir, desktop_dir):
    """Pure offline checks; callers must separately authenticate source artifacts.

    Each directory is independently exact and every sidecar/index is verified.
    The returned digest binds all hashes and the full observed old generation,
    not just tag/version strings. No passed-in 'verified' booleans authorize IO.
    """
    old = previous.release
    # Validate even callers constructing Observed directly rather than through
    # observed(): normalized immutable asset identities, not trusted dataclasses.
    for release, layout, ver in ((old, "combined", version),
                                  (previous.preserved, "android", "2.0.3")):
        allowed = roles.role_names(ver, layout)
        need(android.oid(release.id) and roles.COMMIT.fullmatch(release.source)
             and not release.draft and not release.prerelease
             and release.tag == "v" + ver and isinstance(release.title, str)
             and isinstance(release.body, str), "invalid stable release identity")
        canonical = roles.asset_inventory(
            [{"id": a.id, "name": a.name, "size": a.size, "digest": a.digest,
              "state": a.state, "browser_download_url": a.url} for a in release.assets],
            release.tag, allowed, complete=True)
        need(tuple(sorted(canonical.values(), key=lambda a: a.name)) == release.assets,
             "noncanonical stable asset identity")
    markers = re.findall(r"<!-- android-version-code: ([0-9]+) -->", old.body)
    need(type(code) is int and len(markers) == 1
         and old.body.count("<!-- android-version-code:") == 1
         and android.MIN_CODE < int(markers[0]) < code
         and "<!-- android-rust-version-code:" not in old.body
         and "<!-- android-rust-pure-version-code:" not in old.body,
         "existing updater marker differs")
    need(version != "2.0.3" and android.MIN_CODE < code <= android.MAX_CODE
         and type(code) is int and roles.COMMIT.fullmatch(source)
         and source != old.source and old.tag == "v" + version and not old.draft
         and not old.prerelease and previous.tag_sha == old.source
         and previous.latest_id == old.id and previous.preserved.id != old.id
         and previous.preserved.tag == "v2.0.3"
         and previous.preserved_tag_sha == previous.preserved.source,
         "old release/source lease not eligible")
    need(set(numbered(old)) == roles.role_names(version, "combined")
         and len(old.assets) == 21 and len({a.id for a in old.assets}) == 21,
         "old release inventory must be exact 21")
    backup = roles.check_file_inventory(backup_dir, version, "combined")
    need(backup == inventory(old), "backup bytes differ from old release")
    candidate = {**roles.check_file_inventory(signed_pair_dir, version, "android"),
                 **roles.check_file_inventory(desktop_dir, version, "desktop")}
    need(set(candidate) == roles.role_names(version, "combined"), "new inventory must be exact 21")
    # Require all four APK role files and all desktop role files even if a
    # digest happens to stay the same; that does not prove a new source.
    return Plan(version, code, source, previous, android.asset_names(version)["title"],
                android.release_notes(version, code, source), rows(backup), rows(candidate))


@dataclass(frozen=True)
class Action:
    operation: str  # delete, upload, metadata, tag
    name: str | None = None
    asset_id: int | None = None
    size: int | None = None
    digest: str | None = None
    source: str | None = None
    title: str | None = None
    body: str | None = None


class Lease:
    """Pure one-write-at-a-time model; no method performs remote or disk writes.

    Each action is computed from the exact preceding state. A caller may only
    confirm it with another complete observed snapshot and (for uploads) its
    exact immutable receipt. Any unknown state poisons the lease and suppresses
    all automatic rollback. Real APIs cannot provide an atomic multi-asset CAS.
    """
    def __init__(self, plan, approved_digest, initial):
        need(type(plan) in (Plan, AndroidPartialPlan, SoleReleasePlan), "unknown replacement plan type")
        if type(plan) is SoleReleasePlan:
            validate_sole_plan(plan)
        else:
            need(type(plan.previous) is Observed, "legacy plan requires preserved observation")
            if type(plan) is AndroidPartialPlan:
                validate_partial_plan(plan)
        need(approved_digest == plan.digest(), "unapproved replacement plan")
        need(initial == plan.previous, "old lease changed since plan")
        self.plan = plan
        self.current = initial
        self.pending = None
        self.rollback_mode = False
        self.poisoned = False
        self.new = {}
        self.restored = {}
        self.seen_ids = {a.id for a in initial.release.assets}
        if type(plan) is not SoleReleasePlan:
            self.seen_ids.update(a.id for a in initial.preserved.assets)
        self.records = []
        self.complete = False

    def _safe(self, live):
        need(not self.poisoned and not self.complete, "lease closed")
        if live != self.current:
            self.poisoned = True
            raise roles.Refused("release identity changed; preserve backup, refuse automatic writes")

    def _files(self):
        return numbered(self.current.release)

    def next(self, live):
        self._safe(live)
        need(self.pending is None, "pending write must be reconciled")
        p = self.plan
        have = self._files()
        baseline = numbered(p.previous.release)
        target = mapping(p.backup if self.rollback_mode else p.candidate)
        mutable = (roles.role_names(p.version, "android")
                   if type(p) is AndroidPartialPlan else set(target))
        # A preserved desktop row must retain its ID, bytes, state and URL.
        if type(p) is AndroidPartialPlan:
            need(all(have.get(n) == baseline[n] for n in set(target) - mutable),
                 "immutable desktop asset changed")
        def desired(name):
            return self.restored.get(name, baseline[name]) if self.rollback_mode else self.new.get(name)

        def delete_owned(name):
            current = have[name]
            owned = self.new.get(name) if self.rollback_mode else baseline[name]
            # Rollback may delete only acknowledged new uploads.
            need(current == owned, "unowned asset refuses deletion")
            return Action("delete", name, current.id)

        def one(name):
            current = have.get(name)
            if current is not None and current == desired(name):
                return None
            if current is not None:
                return delete_owned(name)
            size, digest = target[name]
            return Action("upload", name, size=size, digest=digest)

        if type(p) is AndroidPartialPlan:
            names = android.asset_names(p.version)
            # The manual Rust pair is handled first on forward. During
            # rollback hide the Go checksum first if that pair was changed.
            engines = ("go", "rust") if self.rollback_mode else ("rust", "go")
            for engine in engines:
                apk, checksum = names[engine], names[engine + "_sha"]
                if have.get(apk) != desired(apk) or have.get(apk) is None:
                    # Never expose a checksum while its canonical APK is being
                    # replaced. Restore it only after the intended APK exists.
                    if checksum in have:
                        self.pending = delete_owned(checksum)
                    else:
                        self.pending = one(apk)
                else:
                    self.pending = one(checksum)
                if self.pending is not None:
                    return self.pending
        else:
            # Index certifies the complete desktop set; invalidate it before
            # touching any covered payload or sidecar. Keep Go intact until
            # desktop and manual Rust pairs are completely replaced.
            def pair(payload):
                checksum = payload + ".sha256"
                if have.get(payload) is None or have[payload] != desired(payload):
                    if checksum in have:
                        return delete_owned(checksum)
                    return one(payload)
                return one(checksum)

            def desktop():
                payloads = sorted(n for n, role in roles.expected_roles(p.version).items()
                                  if role is roles.Role.DESKTOP)
                covered = set(payloads) | {n + ".sha256" for n in payloads}
                if any(n not in have or have[n] != desired(n) for n in covered):
                    if "SHA256SUMS.txt" in have:
                        return delete_owned("SHA256SUMS.txt")
                    for payload in payloads:
                        action = pair(payload)
                        if action is not None:
                            return action
                return one("SHA256SUMS.txt")

            names = android.asset_names(p.version)
            groups = ("go", "rust", "desktop") if self.rollback_mode else ("desktop", "rust", "go")
            for group in groups:
                self.pending = desktop() if group == "desktop" else pair(names[group])
                if self.pending is not None:
                    return self.pending

        want_source = p.previous.release.source if self.rollback_mode else p.source
        want_title = p.previous.release.title if self.rollback_mode else p.new_title
        want_body = p.previous.release.body if self.rollback_mode else p.new_body
        current = self.current.release
        # Keep the old Go updater marker until all intended canonical bytes
        # and the tag are replaced. This is still not atomic; callers must
        # verify all public bytes and durable receipts before each operation.
        if self.current.tag_sha != want_source:
            self.pending = Action("tag", source=want_source)
        elif (current.source, current.title, current.body) != (want_source, want_title, want_body):
            self.pending = Action("metadata", source=want_source, title=want_title, body=want_body)
        return self.pending

    def confirm(self, action, after, receipt=None):
        need(not self.poisoned and self.pending is not None and action == self.pending,
             "unexpected write receipt")
        have = self._files()
        expected = self.current
        upload = None
        if action.operation == "delete":
            need(receipt is None and have[action.name].id == action.asset_id, "bad delete receipt")
            del have[action.name]
        elif action.operation == "upload":
            # Do not accept a lost receipt by guessing the current asset ID.
            if not (isinstance(receipt, roles.Asset) and receipt.name == action.name
                    and android.oid(receipt.id) and receipt.id not in self.seen_ids
                    and receipt.state == "uploaded" and receipt.size == action.size
                    and receipt.digest == action.digest
                    and receipt.url == f"https://github.com/{roles.REPO}/releases/download/{self.current.release.tag}/{action.name}"
                    and action.name not in have):
                self.poisoned = True
                raise roles.Refused("unknown upload receipt; preserve backup")
            have[action.name] = receipt
            upload = receipt
        elif action.operation == "metadata":
            need(receipt is None, "unexpected metadata receipt")
            expected = replace(expected, release=replace(expected.release, source=action.source,
                                                          title=action.title, body=action.body))
        elif action.operation == "tag":
            need(receipt is None, "unexpected tag receipt")
            expected = replace(expected, tag_sha=action.source)
        else:
            raise roles.Refused("invalid action")

        expected = replace(expected, release=replace(expected.release,
                           assets=tuple(sorted(have.values(), key=lambda a: a.name))))
        if after != expected:
            self.poisoned = True
            raise roles.Refused("unexpected post-write identity; preserve backup")
        if upload is not None:
            (self.restored if self.rollback_mode else self.new)[upload.name] = upload
            self.seen_ids.add(upload.id)
        self.records.append((action, receipt))
        self.current = after
        self.pending = None

    def failed_before_change(self, live):
        """A failed command is recoverable only if every observed field is unchanged."""
        self._safe(live)
        need(self.pending is not None, "no pending failed write")
        self.pending = None

    def begin_rollback(self, live, backup_dir):
        self._safe(live)
        need(self.pending is None and not self.rollback_mode, "cannot reconcile pending/second rollback")
        verify_plan_backup(self.plan, backup_dir)
        self.rollback_mode = True

    def verify_finished(self, live, api_bytes, public_bytes):
        """Both independent measured inventories required; no partial success."""
        need(self.next(live) is None, "writes remain before readback")
        p = self.plan
        target = mapping(p.backup if self.rollback_mode else p.candidate)
        # Do not infer a good public read by comparing only API metadata.
        need(inventory(live.release) == target and api_bytes == target and public_bytes == target,
             "complete API/public readback differs")
        self.complete = True
        return {"source": live.tag_sha, "release_id": live.release.id,
                "asset_count": len(target), "rolled_back": self.rollback_mode,
                "offline_model_only": True, "actual_public_release": False}
