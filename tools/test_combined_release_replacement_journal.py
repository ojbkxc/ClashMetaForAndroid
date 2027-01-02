"""Offline crash/restart tests only. No GitHub or real release bytes."""
from dataclasses import replace
import json
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import release_asset_roles as roles
import test_combined_release_replacement_model as fixture


@unittest.skipUnless(os.name == "posix", "owner-private fsync/flock required")
class JournalTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.root = Path(self.tmp.name)
        self.backup = self.root / "backup"
        self.signed = self.root / "signed"
        self.desktop = self.root / "desktop"
        old = {**fixture.android_variant(fixture.VERSION,"old"), **fixture.files(fixture.VERSION,"old")}
        fixture.write(self.backup, old)
        fixture.write(self.signed, fixture.android_variant(fixture.VERSION,"new"))
        fixture.write(self.desktop, fixture.files(fixture.VERSION,"new"))
        self.previous = model.observed(fixture.raw_release(fixture.VERSION, fixture.SOURCE,900,old,1),
            version=fixture.VERSION,tag_sha=fixture.SOURCE,latest_id=900,
            preserved_raw=fixture.raw_release("2.0.3","b"*40,901,fixture.android_files("2.0.3"),1000),
            preserved_tag_sha="b"*40)
        self.plan = model.plan_replacement(self.previous,fixture.VERSION,fixture.CODE+1,fixture.NEW,
                                            self.backup,self.signed,self.desktop)
        self.digest = self.plan.digest()
        self.fake = fixture.Simulator(self.previous)
        self.path = self.root / "journal"

    def create(self):
        return journal.Journal.create(self.path,self.plan,self.digest,self.previous,self.backup)

    def resume(self):
        return journal.Journal.open_reconciled(self.path,self.plan,self.digest,self.fake.live,self.backup)

    def inspect(self):
        return journal.Journal.inspect(self.path,self.plan,self.digest,self.fake.live,self.backup)

    def advance(self, j, count=None):
        n=0
        while count is None or n<count:
            action=j.intent(self.fake.live)
            if action is None:
                return
            receipt=self.fake.apply(action)
            j.confirm(action,self.fake.live,receipt)
            n+=1

    def finish(self,j,rollback=False):
        target=model.mapping(self.plan.backup if rollback else self.plan.candidate)
        return j.verify_finished(self.fake.live,target,target)

    def test_exact_forward_restart_never_reuses_asset_id_and_finishes_only_after_readback(self):
        with self.create() as j:
            self.advance(j,8)
        first=self.inspect()
        self.assertEqual(first["status"],"resumable-offline")
        self.assertEqual(first["new_ids"],[50001,50002,50003])
        with self.resume() as j:
            self.advance(j)
            target=model.mapping(self.plan.candidate)
            with self.assertRaises(roles.Refused):
                j.verify_finished(self.fake.live,target,{})
            self.assertFalse(self.finish(j)["actual_public_release"])
        final=self.inspect()
        self.assertEqual(final["status"],"finished")
        self.assertEqual(len(final["new_ids"]),21)
        self.assertEqual({a.id for a in self.previous.release.assets},set(self.fake.deleted))
        self.assertEqual(self.fake.live.preserved,self.previous.preserved)
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_sole_release_observation_journal_replay(self):
        raw = fixture.raw_release(fixture.VERSION, model.SOLE_BASELINE_SOURCE,900,
            {**fixture.android_variant(fixture.VERSION,"old"), **fixture.files(fixture.VERSION,"old")},1)
        raw["body"] = "<!-- android-version-code: 200052 -->"
        self.previous = model.sole_observed(raw, version=fixture.VERSION,
            tag_sha=model.SOLE_BASELINE_SOURCE, latest_id=900,
            listed_release_ids=[900], listed_tag_refs={"refs/tags/v2.0.4":model.SOLE_BASELINE_SOURCE})
        self.plan = model.plan_sole_replacement(self.previous,fixture.VERSION,200053,fixture.NEW,
            self.backup,self.signed,self.desktop)
        self.digest = self.plan.digest()
        self.fake = fixture.Simulator(self.previous)
        from dataclasses import asdict
        serialized = json.loads(journal.canonical(asdict(self.previous)))
        self.assertEqual(journal.snapshot(serialized,fixture.VERSION), self.previous)
        for name,value in [("other_release_ids",[901]),("other_tag_refs",["refs/tags/v2.0.3"])]:
            with self.assertRaises(roles.Refused):
                journal.snapshot({**serialized,name:value},fixture.VERSION)
        with self.create() as j:
            self.advance(j,4)
        with self.resume() as j:
            self.advance(j)
            target=model.mapping(self.plan.candidate)
            with self.assertRaises(roles.Refused):
                j.verify_finished(self.fake.live,target,{})
            self.assertFalse(self.finish(j)["actual_public_release"])
        self.assertEqual(self.inspect()["status"],"finished")

    def test_pending_intent_even_unchanged_observation_never_resumes(self):
        with self.create() as j:
            a=j.intent(self.fake.live)
            self.assertEqual(a.operation,"delete")
        self.assertEqual(self.inspect()["status"],"unresolved-intent")
        self.assertEqual(self.fake.live,self.previous)
        with self.assertRaisesRegex(roles.Refused,"unresolved durable intent"):
            self.resume()
        self.assertEqual(self.fake.deleted,[])

    def test_lost_upload_receipt_never_infers_id_even_if_exact_bytes_observed(self):
        with self.create() as j:
            self.advance(j,3)
            a=j.intent(self.fake.live)
            self.assertEqual(a.operation,"upload")
            self.fake.apply(a)
        result=self.inspect()
        self.assertEqual(result["status"],"unresolved-intent")
        self.assertEqual(result["new_ids"],[])
        self.assertEqual(result["pending"]["name"],a.name)
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_mismatched_receipt_is_durable_refusal_even_when_later_observation_matches(self):
        with self.create() as j:
            self.advance(j,3)
            before=self.fake.live
            a=j.intent(before)
            receipt=self.fake.apply(a)
            old=replace(receipt,id=self.previous.release.assets[0].id)
            with self.assertRaises(roles.Refused):
                j.confirm(a,self.fake.live,old)
        self.fake.live=before
        self.assertEqual(self.inspect()["status"],"refused")
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_restart_mid_rollback_deletes_only_confirmed_new_ids(self):
        with self.create() as j:
            self.advance(j,4)
            a=j.intent(self.fake.live)
            self.assertEqual(a.operation,"upload")
            j.record_definite_failure(self.fake.live)
            j.begin_rollback(self.fake.live)
            self.advance(j,1)
        result=self.inspect()
        self.assertTrue(result["rolled_back"])
        self.assertEqual(result["status"],"resumable-offline")
        before=list(self.fake.deleted)
        with self.resume() as j:
            self.advance(j)
            self.assertTrue(self.finish(j,rollback=True)["rolled_back"])
        self.assertEqual(self.fake.deleted[3:],[50001])
        self.assertEqual(self.fake.deleted[:len(before)],before)
        self.assertEqual(model.inventory(self.fake.live.release),model.inventory(self.previous.release))
        self.assertEqual(self.fake.live.release.metadata(),self.previous.release.metadata())
        self.assertEqual(self.inspect()["status"],"finished")

    def test_lost_metadata_and_tag_receipts_are_not_guessed(self):
        for operation, prior_count in [("tag",42),("metadata",43)]:
            with self.subTest(operation=operation):
                self.path=self.root/operation
                self.fake=fixture.Simulator(self.previous)
                with self.create() as j:
                    self.advance(j,prior_count)
                    a=j.intent(self.fake.live)
                    self.assertEqual(a.operation,operation)
                    self.fake.apply(a)
                self.assertEqual(self.inspect()["status"],"unresolved-intent")
                with self.assertRaises(roles.Refused):
                    self.resume()

    def test_truncated_or_tampered_journal_and_changed_backup_refuse(self):
        with self.create() as j:
            self.advance(j,2)
        p=self.path/journal.FILE
        original=p.read_bytes()
        p.write_bytes(original+b'{"partial":')
        with self.assertRaises(roles.Refused):
            self.inspect()
        p.write_bytes(original)
        lines=original.splitlines()
        item=json.loads(lines[1])
        item["payload"]["action"]["asset_id"]+=1
        lines[1]=journal.canonical(item)
        p.write_bytes(b"\n".join(lines)+b"\n")
        with self.assertRaises(roles.Refused):
            self.resume()
        p.write_bytes(original)
        next(iter(self.backup.iterdir())).write_bytes(b"foreign")
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_foreign_restart_observation_is_persisted_as_refusal(self):
        with self.create():
            pass
        self.fake.live=replace(self.previous,latest_id=123)
        self.assertEqual(self.inspect()["status"],"foreign-observation")
        with self.assertRaises(roles.Refused):
            self.resume()
        self.fake.live=self.previous
        self.assertEqual(self.inspect()["status"],"refused")
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_fsync_failure_never_returns_intent_and_partial_tail_cannot_be_retried(self):
        with self.create() as j:
            with patch.object(journal.os,"fsync",side_effect=OSError("synthetic fsync failure")):
                with self.assertRaises(OSError):
                    j.intent(self.fake.live)
            self.assertEqual(self.fake.live,self.previous)
        # The written but not confirmed durable record is still on local disk
        # in this fixture. Never assume the failed fsync meant no action.
        self.assertEqual(self.inspect()["status"],"unresolved-intent")
        with self.assertRaises(roles.Refused):
            self.resume()

    def test_private_file_modes_lock_and_symlink_rejected(self):
        with self.create():
            with self.assertRaises((BlockingIOError,roles.Refused)):
                self.resume()
        p=self.path/journal.FILE
        self.assertEqual(p.stat().st_mode&0o777,0o600)
        self.assertEqual(self.path.stat().st_mode&0o777,0o700)
        p.chmod(0o644)
        with self.assertRaises(roles.Refused):
            self.inspect()
        p.chmod(0o600)
        renamed=self.root/"saved"
        p.rename(renamed)
        p.symlink_to(renamed)
        with self.assertRaises((OSError,roles.Refused)):
            self.inspect()


class PureJournalEncodingTest(unittest.TestCase):
    def test_canonical_chain_detects_truncated_duplicate_and_modified_records(self):
        header=journal.record(0,journal.ZERO,"header",{"schema":1,"plan":"a"*64,"offline_only":True})
        event=journal.record(1,header["digest"],"refused",{"reason":"unconfirmed"})
        data=journal.canonical(header)+b"\n"+journal.canonical(event)+b"\n"
        self.assertEqual(journal.read_records(data),[header,event])
        for bad in (data[:-1], data.replace(b'"reason":"unconfirmed"',b'"reason":"changed"'),
                    data.replace(b'"seq":0',b'"seq":0,"seq":0')):
            with self.assertRaises(roles.Refused):
                journal.read_records(bad)


if __name__ == "__main__":
    unittest.main()
