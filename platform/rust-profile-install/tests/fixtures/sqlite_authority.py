"""Test-only SQLite authority. NOT Android Room code or a migration."""
import hashlib
import json
import os
from pathlib import Path
import sqlite3
import sys
import tempfile

root = Path(sys.argv[1])
# Never accept a user profile or arbitrary database path.
assert root.parent == Path(tempfile.gettempdir())
assert root.name.startswith("lxseek-sqlite-install-fixture-")
assert root.is_dir() and root.resolve() == root
operation, *args = sys.argv[2:]
PROFILE = "11111111-1111-1111-1111-111111111111"
COLUMNS = "uuid,name,type,source,interval,upload,download,total,expire,createdAt"
ROW = (PROFILE, "Synthetic", "Url", "https://example.invalid/fixture",
       900000, 10, 20, 100, 2000000000, 1234)
SOURCE_HASH = hashlib.sha256((ROW[2] + "\0" + ROW[3]).encode()).digest()
ROW_HASH = hashlib.sha256(json.dumps(ROW, separators=(",", ":")).encode()).digest()

db = sqlite3.connect(root / "fixture.sqlite", isolation_level=None, timeout=0.25)
db.execute("PRAGMA journal_mode=DELETE")
db.execute("PRAGMA synchronous=FULL")


def transaction():
    db.execute("BEGIN IMMEDIATE")


def row(table):
    # table is a fixed internal literal, never an argument from a caller.
    assert table in ("imported", "pending")
    return db.execute(f"SELECT {COLUMNS} FROM {table} WHERE uuid=?", (PROFILE,)).fetchone()


def receipt():
    return db.execute(
        "SELECT operation,version,row_hash FROM fixture_install_receipt WHERE uuid=?", (PROFILE,)
    ).fetchone()


def put(table):
    assert table in ("imported", "pending")
    db.execute(f"INSERT OR REPLACE INTO {table} ({COLUMNS}) VALUES (?,?,?,?,?,?,?,?,?,?)", ROW)


def valid_version(version, new):
    if len(version) != 152 or version[8:40] != SOURCE_HASH:
        return False
    if version[:8] == bytes(8) or version[40:72] == bytes(32) or version[72:104] == bytes(32):
        return False
    return ((version[104:136] != bytes(32) and version[136:] != bytes(16))
            if new else (version[104:] == bytes(48)))


def receipt_valid(record, installed):
    if record is None or installed != ROW:
        return False
    nonce, version, digest = record
    return (digest == ROW_HASH and valid_version(version, True)
            and nonce == version[136:])


if operation == "init":
    # A Room-like fixture with the actual persisted field names and types,
    # not generated Room schema or validation of room_master_table itself.
    fields = ("uuid TEXT NOT NULL PRIMARY KEY,name TEXT NOT NULL,type TEXT NOT NULL,"
              "source TEXT NOT NULL,interval INTEGER NOT NULL,upload INTEGER NOT NULL,"
              "download INTEGER NOT NULL,total INTEGER NOT NULL,expire INTEGER NOT NULL,"
              "createdAt INTEGER NOT NULL")
    transaction()
    db.execute(f"CREATE TABLE imported({fields})")
    db.execute(f"CREATE TABLE pending({fields})")
    db.execute("CREATE TABLE selections(uuid TEXT NOT NULL,proxy TEXT NOT NULL,selected TEXT NOT NULL,"
               "PRIMARY KEY(uuid,proxy))")
    db.execute("CREATE TABLE room_master_table(id INTEGER PRIMARY KEY,identity_hash TEXT)")
    db.execute("INSERT INTO room_master_table VALUES(42,'fixture-only-not-real-room-hash')")
    db.execute("PRAGMA user_version=1")
    if args == ["old"]:
        put("imported")
    else:
        assert args == ["fresh"]
    put("pending")
    db.execute("INSERT INTO selections VALUES(?,?,?)", (PROFILE, "fixture-group", "fixture-choice"))
    db.execute("CREATE TABLE fixture_account(generation INTEGER NOT NULL)")
    db.execute("INSERT INTO fixture_account VALUES(1)")
    db.execute("COMMIT")
    # Additive-table example only; actual Room/old APK reopening not proven.
    transaction()
    db.execute("CREATE TABLE fixture_install_receipt(uuid TEXT PRIMARY KEY,operation BLOB NOT NULL,"
               "version BLOB NOT NULL,row_hash BLOB NOT NULL)")
    db.execute("COMMIT")
elif operation == "read":
    old, = args
    try:
        # New connection + writer exclusion ensures a definitive SQLite
        # observation for this single-owner synthetic fixture.
        transaction()
        installed, draft, record = row("imported"), row("pending"), receipt()
        if receipt_valid(record, installed) and draft is None:
            print(record[1].hex())
        elif record is None and draft == ROW:
            if old == "none" and installed is None:
                print("none")
            elif old != "none" and installed == ROW and valid_version(bytes.fromhex(old), False):
                # Expected old version comes from the prior independently
                # fingerprinted layout/checkpoint; not derived from callback.
                print(old)
            else:
                print("unknown")
        else:
            print("unknown")
        db.execute("COMMIT")
    except sqlite3.Error:
        print("unknown")
elif operation == "commit":
    old, candidate, phase = args
    candidate = bytes.fromhex(candidate)
    transaction()
    if ((row("imported") != (None if old == "none" else ROW))
            or row("pending") != ROW or receipt() is not None
            or db.execute("SELECT generation FROM fixture_account").fetchone() != (1,)
            or not valid_version(candidate, True)
            or (old != "none" and not valid_version(bytes.fromhex(old), False))):
        db.execute("ROLLBACK")
        sys.exit(74)
    # Identical old/new Imported fields are intentional. Their equality
    # cannot establish that this operation committed.
    put("imported")
    db.execute("DELETE FROM pending WHERE uuid=?", (PROFILE,))
    if phase == "before_receipt":
        os._exit(71)
    db.execute("INSERT INTO fixture_install_receipt VALUES(?,?,?,?)",
               (PROFILE, candidate[136:], candidate, ROW_HASH))
    if phase == "before_commit":
        os._exit(72)
    db.execute("COMMIT")
    if phase == "lost_ack":
        os._exit(73)
    assert phase == "clean"
elif operation == "mutate":
    mutation, = args
    transaction()
    if mutation == "revoke":
        db.execute("UPDATE fixture_account SET generation=2")
    elif mutation == "third_row":
        db.execute("UPDATE imported SET name='other synthetic' WHERE uuid=?", (PROFILE,))
    elif mutation == "stale_nonce":
        db.execute("UPDATE fixture_install_receipt SET operation=? WHERE uuid=?",
                   (bytes([9]) * 16, PROFILE))
    elif mutation == "pending_changed":
        db.execute("UPDATE pending SET name='different draft' WHERE uuid=?", (PROFILE,))
    else:
        raise AssertionError("unexpected synthetic mutation")
    db.execute("COMMIT")
elif operation == "hold":
    # Actual competing SQLite writer. The parent must not confuse a stale
    # readable row or a lock timeout with a definitive rollback receipt.
    transaction()
    db.execute("UPDATE fixture_account SET generation=2")
    print("locked", flush=True)
    assert sys.stdin.readline() == "release\n"
    db.execute("ROLLBACK")
elif operation == "legacy_read":
    # The properties below speak only to SQLite and old-column SQL, NOT
    # actual Room schema verification, old APK opening or Android rollback.
    assert db.execute("PRAGMA user_version").fetchone() == (1,)
    assert db.execute("SELECT identity_hash FROM room_master_table WHERE id=42").fetchone() == (
        "fixture-only-not-real-room-hash",)
    assert db.execute("SELECT proxy,selected FROM selections WHERE uuid=?", (PROFILE,)).fetchone() == (
        "fixture-group", "fixture-choice")
    print("fresh" if row("imported") is None else ("same" if row("imported") == ROW else "other"))
else:
    raise AssertionError("unknown operation")
db.close()
