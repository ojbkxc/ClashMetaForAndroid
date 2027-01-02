"""Durable offline receipt journal for the combined-release model.

No network/API adapter, command execution, CLI or publication capability.
A recovered lease is useful only to this offline model. A successful local
replay is not release authorization, signature or artifact provenance.
"""
from __future__ import annotations

from dataclasses import asdict
import hashlib
import json
import os
from pathlib import Path
import stat

import combined_release_replacement_model as model
import release_asset_roles as roles

need = roles.need
MAX_BYTES = 16 << 20
MAX_RECORD = 256 << 10
MAX_ROWS = 256  # two records/action, full forward+rollback <= 176 records
ZERO = "0" * 64
FILE = "journal.ndjson"


def canonical(value):
    return json.dumps(value, ensure_ascii=False, sort_keys=True,
                      separators=(",", ":"), allow_nan=False).encode("utf-8")


def hash_value(value):
    return hashlib.sha256(canonical(value)).hexdigest()


def strict_json(raw):
    def pairs(items):
        result = {}
        for k, v in items:
            need(k not in result, "duplicate journal key")
            result[k] = v
        return result
    try:
        value = json.loads(raw.decode("utf-8"), object_pairs_hook=pairs,
                           parse_constant=lambda _: (_ for _ in ()).throw(roles.Refused("invalid journal number")))
        need(canonical(value) == raw, "noncanonical journal record")
        return value
    except (UnicodeError, TypeError, ValueError, RecursionError):
        raise roles.Refused("invalid journal record") from None


def record(seq, prev, kind, payload):
    unsigned = {"seq": seq, "prev": prev, "kind": kind, "payload": payload}
    return {**unsigned, "digest": hash_value(unsigned)}


def read_records(raw):
    need(isinstance(raw, bytes) and 0 < len(raw) <= MAX_BYTES and raw.endswith(b"\n"),
         "incomplete or oversized journal; preserve it")
    lines = raw[:-1].split(b"\n")
    need(0 < len(lines) <= MAX_ROWS, "journal record count")
    prev = ZERO
    records = []
    for seq, line in enumerate(lines):
        need(0 < len(line) <= MAX_RECORD, "journal record bounds")
        value = strict_json(line)
        need(isinstance(value, dict) and set(value) == {"seq","prev","kind","payload","digest"}
             and type(value["seq"]) is int and value["seq"] == seq and value["prev"] == prev
             and isinstance(value["kind"], str)
             and value == record(seq, prev, value["kind"], value["payload"]),
             "broken journal hash chain; preserve it")
        records.append(value)
        prev = value["digest"]
    return records


def snapshot(value, version):
    """Reparse through the original model's exact release/asset identity gates."""
    def raw_release(r):
        need(isinstance(r, dict) and set(r) == {"id","tag","source","title","body","draft","prerelease","assets"},
             "journal release schema")
        need(isinstance(r["assets"], list), "journal assets schema")
        assets = []
        for a in r["assets"]:
            need(isinstance(a, dict) and set(a) == {"id","name","size","digest","state","url"},
                 "journal asset schema")
            assets.append({"id":a["id"],"name":a["name"],"size":a["size"],"digest":a["digest"],
                           "state":a["state"],"browser_download_url":a["url"]})
        return {"id":r["id"],"tag_name":r["tag"],"target_commitish":r["source"],
                "name":r["title"],"body":r["body"],"draft":r["draft"],
                "prerelease":r["prerelease"],"assets":assets}
    try:
        need(isinstance(value, dict), "journal observation schema")
        if set(value) == {"release","tag_sha","latest_id","other_release_ids","other_tag_refs"}:
            need(value["other_release_ids"] == [] and value["other_tag_refs"] == [],
                 "journal sole absence schema")
            # Replay of an already checked observation, not evidence of a
            # new live enumeration. The external adapter must reobserve.
            result = model.sole_observed(raw_release(value["release"]), version=version,
                tag_sha=value["tag_sha"], latest_id=value["latest_id"],
                listed_release_ids=[value["release"]["id"]],
                listed_tag_refs={"refs/tags/v2.0.4": value["tag_sha"]})
        else:
            need(set(value) == {"release","tag_sha","latest_id","preserved","preserved_tag_sha"},
                 "journal legacy observation schema")
            result = model.observed(raw_release(value["release"]), version=version,
                     tag_sha=value["tag_sha"], latest_id=value["latest_id"],
                     preserved_raw=raw_release(value["preserved"]), preserved_tag_sha=value["preserved_tag_sha"])
        need(canonical(asdict(result)) == canonical(value), "noncanonical journal observation")
        return result
    except (KeyError, TypeError, ValueError):
        raise roles.Refused("invalid journal observation") from None


def upload_receipt(value, version, tag):
    if value is None:
        return None
    need(isinstance(value, dict) and set(value) == {"id","name","size","digest","state","url"},
         "journal upload schema")
    return roles.asset_row({"id":value["id"],"name":value["name"],"size":value["size"],
        "digest":value["digest"],"state":value["state"],"browser_download_url":value["url"]},
        tag, roles.role_names(version,"combined"))


def exact_rows(value):
    need(isinstance(value, list) and len(value) == 21, "journal inventory schema")
    measured = {}
    for row in value:
        need(isinstance(row, list) and len(row) == 3 and isinstance(row[0], str)
             and row[0] not in measured and type(row[1]) is int and row[1] > 0
             and isinstance(row[2], str) and roles.HASH.fullmatch(row[2]) is not None,
             "journal inventory row")
        measured[row[0]] = (row[1], row[2])
    need(canonical(model.rows(measured)) == canonical(value), "noncanonical journal inventory")
    return measured


def replay(plan, approved_digest, records, backup_dir):
    need(approved_digest == plan.digest(), "unapproved journal plan")
    header = records[0]
    need(header["kind"] == "header" and canonical(header["payload"]) == canonical({"schema":1,"plan":approved_digest,
         "offline_only":True}), "journal plan/header mismatch")
    # Original backup must still independently match the reviewed old bytes.
    model.verify_plan_backup(plan, backup_dir)
    lease = model.Lease(plan, approved_digest, plan.previous)
    for event in records[1:]:
        kind, payload = event["kind"], event["payload"]
        need(not lease.complete and not lease.poisoned and isinstance(payload, dict),
             "journal event after terminal state")
        if kind == "intent":
            need(set(payload) == {"before","action"} and
                 payload["before"] == hash_value(asdict(lease.current)), "intent before-state mismatch")
            action = lease.next(lease.current)
            need(action is not None and canonical(asdict(action)) == canonical(payload["action"]),
                 "intent does not match exact owned action")
        elif kind == "receipt":
            need(set(payload) == {"after","receipt"} and lease.pending is not None,
                 "receipt without exact durable intent")
            after = snapshot(payload["after"], plan.version)
            receipt = upload_receipt(payload["receipt"], plan.version, lease.current.release.tag)
            lease.confirm(lease.pending, after, receipt)
        elif kind == "definite-failure":
            need(set(payload) == {"before"} and lease.pending is not None,
                 "failed operation without exact durable intent")
            lease.failed_before_change(snapshot(payload["before"], plan.version))
        elif kind == "rollback":
            need(payload == {"before":hash_value(asdict(lease.current))},
                 "rollback before-state mismatch")
            lease.begin_rollback(lease.current, backup_dir)
        elif kind == "finished":
            need(set(payload) == {"after","api","public"}, "journal final readback schema")
            lease.verify_finished(snapshot(payload["after"], plan.version),
                                  exact_rows(payload["api"]), exact_rows(payload["public"]))
        elif kind == "refused":
            need(payload == {"reason":"unconfirmed"}, "journal refusal schema")
            lease.poisoned = True
        else:
            raise roles.Refused("unknown journal event")
    return lease


def _private_dir(path):
    meta = path.lstat()
    need(stat.S_ISDIR(meta.st_mode) and meta.st_uid == os.geteuid() and
         stat.S_IMODE(meta.st_mode) == 0o700, "journal directory must be private")


def _sync_dir(path):
    fd = os.open(path, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


class Journal:
    """Single-writer local durable event log, deliberately POSIX-only.

    The only caller in this slice is an offline synthetic simulator. An intent
    is returned only after record bytes are fsynced; no API operation exists.
    Do not remove or truncate an incomplete journal to recover.
    """
    def __init__(self, directory, plan, approved_digest, backup_dir, *, create, writable=True):
        need(os.name == "posix" and hasattr(os,"O_NOFOLLOW"), "private journal platform unavailable")
        import fcntl
        self.directory = Path(directory)
        self.plan = plan
        self.backup_dir = Path(backup_dir)
        self.fd = None
        self.events = []
        self.dead = False
        self.writable = writable
        self.length = 0
        need(not create or writable, "journal creation requires writer")
        need(approved_digest == plan.digest(), "unapproved journal plan")
        try:
            if create:
                self.directory.mkdir(mode=0o700)
                _sync_dir(self.directory.parent)
            _private_dir(self.directory)
            # Never silently reuse a partial/new/foreign journal directory.
            need(set(p.name for p in self.directory.iterdir()) == (set() if create else {FILE}),
                 "unexpected local journal files")
            flags = (os.O_RDWR | os.O_APPEND if writable else os.O_RDONLY) | os.O_NOFOLLOW
            if create:
                flags |= os.O_CREAT | os.O_EXCL
            self.fd = os.open(self.directory / FILE, flags, 0o600)
            meta = os.fstat(self.fd)
            need(stat.S_ISREG(meta.st_mode) and meta.st_uid == os.geteuid() and meta.st_nlink == 1
                 and stat.S_IMODE(meta.st_mode) == 0o600 and meta.st_size <= MAX_BYTES,
                 "journal file ownership or bounds invalid")
            fcntl.flock(self.fd, (fcntl.LOCK_EX if writable else fcntl.LOCK_SH) | fcntl.LOCK_NB)
            if create:
                self.lease = model.Lease(plan, approved_digest, plan.previous)
                model.verify_plan_backup(plan, self.backup_dir)
                self._append("header", {"schema":1,"plan":approved_digest,"offline_only":True})
                _sync_dir(self.directory)
            else:
                os.lseek(self.fd, 0, os.SEEK_SET)
                raw = bytearray()
                while chunk := os.read(self.fd, min(65536, MAX_BYTES + 1 - len(raw))):
                    raw.extend(chunk)
                    need(len(raw) <= MAX_BYTES, "journal too large")
                self.length = len(raw)
                self.events = read_records(bytes(raw))
                self.lease = replay(plan, approved_digest, self.events, self.backup_dir)
        except BaseException:
            self.close()
            raise

    @classmethod
    def create(cls, directory, plan, approved_digest, initial, backup_dir):
        need(initial == plan.previous, "initial lease changed")
        return cls(directory, plan, approved_digest, backup_dir, create=True)

    @classmethod
    def open_reconciled(cls, directory, plan, approved_digest, live, backup_dir):
        obj = cls(directory, plan, approved_digest, backup_dir, create=False)
        try:
            # Crucial distinction: an intent without a durable receipt is
            # unknowable even if current observed bytes still equal before.
            # Never synthesize an upload ID or a definite failure on restart.
            need(not obj.lease.poisoned and not obj.lease.complete,
                 "journal is terminal; preserve it")
            need(obj.lease.pending is None, "unresolved durable intent; manual reconciliation required")
            if live != obj.lease.current:
                obj._refuse()
                raise roles.Refused("restarted observed identity changed; preserve journal and backup")
            return obj
        except BaseException:
            obj.close()
            raise

    @classmethod
    def inspect(cls, directory, plan, approved_digest, live, backup_dir):
        """Read-only reconciliation receipt; never acquires write authority."""
        with cls(directory, plan, approved_digest, backup_dir, create=False, writable=False) as obj:
            lease = obj.lease
            if lease.poisoned:
                status = "refused"
            elif lease.pending is not None:
                status = "unresolved-intent"
            elif live != lease.current:
                status = "foreign-observation"
            elif lease.complete:
                status = "finished"
            else:
                status = "resumable-offline"
            return {"status":status, "record_count":len(obj.events), "tip":obj.events[-1]["digest"],
                "plan":approved_digest, "pending":asdict(lease.pending) if lease.pending else None,
                "new_ids":sorted(a.id for a in lease.new.values()),
                "restored_ids":sorted(a.id for a in lease.restored.values()),
                "rolled_back":lease.rollback_mode, "actual_public_release":False}

    def _append(self, kind, payload):
        try:
            need(self.writable and not self.dead and self.fd is not None and len(self.events) < MAX_ROWS,
                 "journal unavailable")
            prev = self.events[-1]["digest"] if self.events else ZERO
            item = record(len(self.events), prev, kind, payload)
            raw = canonical(item) + b"\n"
            need(len(raw) <= MAX_RECORD + 1 and os.fstat(self.fd).st_size == self.length
                 and self.length + len(raw) <= MAX_BYTES, "journal bounds or length changed")
            pending = memoryview(raw)
            while pending:
                count = os.write(self.fd, pending)
                if count <= 0:
                    raise OSError("short journal write")
                pending = pending[count:]
            os.fsync(self.fd)
            self.length += len(raw)
            need(os.fstat(self.fd).st_size == self.length, "journal length changed")
            self.events.append(item)
        except BaseException:
            # The partial/uncertain tail must survive and block replay.
            self.close()
            raise

    def _refuse(self):
        if not self.lease.poisoned:
            self.lease.poisoned = True
        self._append("refused", {"reason":"unconfirmed"})
        self.dead = True

    def _active(self):
        need(not self.dead and self.fd is not None and not self.lease.poisoned
             and not self.lease.complete, "journal lease closed")

    def intent(self, live):
        self._active()
        try:
            action = self.lease.next(live)
        except roles.Refused:
            if self.lease.poisoned:
                self._refuse()
            raise
        if action is not None:
            self._append("intent", {"before":hash_value(asdict(live)), "action":asdict(action)})
        return action

    def confirm(self, action, after, receipt=None):
        self._active()
        try:
            self.lease.confirm(action, after, receipt)
            payload = {"after":asdict(after),"receipt":asdict(receipt) if receipt is not None else None}
        except (roles.Refused, KeyError, TypeError, AttributeError):
            self._refuse()
            raise roles.Refused("unconfirmed durable receipt") from None
        self._append("receipt", payload)

    def record_definite_failure(self, live):
        """Only for a definite synchronous failure in this original session.

        open_reconciled refuses all unresolved intents; this method cannot be
        used on a restart to guess that an attempted operation failed.
        """
        self._active()
        try:
            self.lease.failed_before_change(live)
        except roles.Refused:
            self._refuse()
            raise
        self._append("definite-failure", {"before":asdict(live)})

    def begin_rollback(self, live):
        self._active()
        try:
            self.lease.begin_rollback(live, self.backup_dir)
        except roles.Refused:
            if self.lease.poisoned:
                self._refuse()
            raise
        self._append("rollback", {"before":hash_value(asdict(live))})

    def verify_finished(self, live, api_bytes, public_bytes):
        self._active()
        # A failed readback may explicitly enter rollback in the original
        # session. Do not mark success until both full inventories agree.
        need(self.lease.pending is None, "pending durable intent")
        try:
            result = self.lease.verify_finished(live, api_bytes, public_bytes)
        except roles.Refused:
            if self.lease.poisoned or self.lease.pending is not None:
                self._refuse()
            raise
        self._append("finished", {"after":asdict(live),"api":model.rows(api_bytes),
                                  "public":model.rows(public_bytes)})
        return result

    def close(self):
        self.dead = True
        if self.fd is not None:
            os.close(self.fd)
            self.fd = None

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.close()
