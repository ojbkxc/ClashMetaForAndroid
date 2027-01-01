"""TEST ONLY: fake Android-partial delivery integration contract.

No network, API client, credentials, or production adapter. The driver accepts
the exact local FakePort class only. Its ordering/negative tests are a design
reference for a future separately approved implementation, not a mutation path.
"""
from dataclasses import replace
import hashlib
from pathlib import Path
import unittest
from unittest.mock import patch

import combined_release_replacement_journal as journal
import combined_release_replacement_model as model
import release_asset_roles as roles
import verify_desktop_artifact_provenance as evidence
import test_android_partial_release_model as fixture
import test_combined_release_replacement_model as old_fixture


class DefiniteNoWrite(Exception):
    pass


class UnknownOutcome(Exception):
    pass


def measured(data):
    return len(data), "sha256:" + hashlib.sha256(data).hexdigest()


class FakePort:
    """All assets are local in-memory synthetic byte strings."""
    def __init__(self, plan, backup, preserved, fault=None):
        self.sim = old_fixture.Simulator(plan.previous)
        self.plan = plan
        self.blobs = {a.id:(backup/a.name).read_bytes() for a in plan.previous.release.assets}
        self.prior_blobs = {a.id:(preserved/a.name).read_bytes() for a in plan.previous.preserved.assets}
        self.log = []
        self.read_log = []
        self.fault = fault
        self.fired = False
        self.desktop = {a.name:a for a in plan.previous.release.assets
                        if a.name in roles.role_names(plan.version,"desktop")}

    def observe(self):
        return self.sim.live

    def api_bytes(self):
        self.read_log.append(("api",len(self.log)))
        return {a.name:measured(self.blobs[a.id]) for a in self.observe().release.assets}

    def public_bytes(self):
        self.read_log.append(("public",len(self.log)))
        result = {a.name:measured(self.blobs[a.id]) for a in self.observe().release.assets}
        changed = self.observe().release.source == self.plan.source
        if self.fault == "public-after-marker" and changed and not self.fired:
            self.fired = True
            result[next(iter(result))] = measured(b"stale public CDN response")
        if self.fault == "public-before-marker" and len(self.log) == 8 and not self.fired:
            self.fired = True
            result[next(iter(result))] = measured(b"stale before marker")
        return result

    def preserved_readback(self):
        # Separate simulated API and public evidence.
        a = {x.name:measured(self.prior_blobs[x.id]) for x in self.observe().preserved.assets}
        b = {x.name:measured(self.prior_blobs[x.id]) for x in self.observe().preserved.assets}
        return a, b

    def exact_asset(self, ident):
        return next(a for a in self.observe().release.assets if a.id == ident)

    def apply(self, action, payload=None):
        assert action.operation in ("delete","upload","tag","metadata")
        assert action.name is None or action.name in roles.role_names(self.plan.version,"android")
        if self.fault == "definite" and len(self.log) == 3 and not self.fired:
            self.fired = True
            raise DefiniteNoWrite("synthetic failure before write")
        receipt = self.sim.apply(action)
        if action.operation == "upload":
            assert measured(payload) == (action.size,action.digest)
            self.blobs[receipt.id] = payload
        elif action.operation == "delete":
            del self.blobs[action.asset_id]
        self.log.append((action, self.observe().release.body))
        assert {a.name:a for a in self.observe().release.assets if a.name in self.desktop} == self.desktop
        if self.fault == "lost" and action.operation == "upload" and not self.fired:
            self.fired = True
            raise UnknownOutcome("synthetic successful upload lost receipt")
        return receipt


def stage_candidate(plan, signed_files, out):
    expected = {n:model.mapping(plan.candidate)[n] for n in roles.role_names(plan.version,"android")}
    roles.need(roles.check_file_inventory(signed_files,plan.version,"android") == expected,
               "candidate bytes differ from approved Android plan")
    out.mkdir(mode=0o700)
    for n,(size,digest) in expected.items():
        evidence.copy_exact(signed_files/n, out/n, fixture.android.MAX_APK,
                            digest.removeprefix("sha256:"),size)
    roles.need(roles.check_file_inventory(out,plan.version,"android") == expected,
               "private staged Android bytes differ")
    return expected


def readback(port, plan, expected):
    before = port.observe()
    a = port.api_bytes()
    b = port.public_bytes()
    pa,pb = port.preserved_readback()
    roles.need(port.observe() == before, "identity changed during readback")
    roles.need(pa == pb == model.mapping(plan.preserved_backup), "preserved readback differs")
    return a,b


def advance_fake(port, j, stage, backup, expected):
    """A returned intent is fsynced; no adapter call before that durable intent."""
    while True:
        live = port.observe()
        a = j.intent(live)
        if a is None:
            return True
        # An unknown or foreign outcome is NOT recovered by guessing a write.
        if port.observe() != live:
            raise UnknownOutcome("identity changed between durable intent and adapter call")
        try:
            if j.lease.rollback_mode:
                model.verify_plan_backup(j.plan, backup)
            else:
                roles.need(roles.check_file_inventory(stage,j.plan.version,"android") == expected,
                           "staged bytes changed")
            payload = None
            if a.operation == "delete":
                roles.need(port.exact_asset(a.asset_id) == model.numbered(live.release)[a.name],
                           "delete identity changed")
            elif a.operation == "upload":
                path = (backup if j.lease.rollback_mode else stage) / a.name
                payload = path.read_bytes()
                roles.need(measured(payload) == (a.size,a.digest), "upload bytes changed")
                if a.name.endswith(".sha256"):
                    # Re-examine exact uploaded APK ID and real independently
                    # measured API/public bytes before restoring its checksum.
                    name = a.name.removesuffix(".sha256")
                    apk = model.numbered(live.release)[name]
                    target = model.mapping(j.plan.backup if j.lease.rollback_mode else j.plan.candidate)
                    api,public = readback(port,j.plan,target)
                    roles.need(port.exact_asset(apk.id) == apk and api.get(name) == public.get(name) == target[name],
                               "APK identity or public bytes differ before restoring checksum")
            else:
                # Before changing tag and especially the updater marker, prove
                # all target asset bytes through both independent readbacks.
                target = model.mapping(j.plan.backup if j.lease.rollback_mode else j.plan.candidate)
                api, public = readback(port,j.plan,target)
                roles.need(api == public == target, "pre-marker/tag readback differs")
        except roles.Refused:
            # No transport write called; can record definite failure only if
            # exact live observation is still the previously journaled state.
            j.record_definite_failure(port.observe())
            return False
        if port.observe() != live:
            raise UnknownOutcome("identity changed after exact pre-write checks")
        try:
            receipt = port.apply(a,payload)
        except DefiniteNoWrite:
            j.record_definite_failure(port.observe())
            return False
        # Unknown transport/errors intentionally propagate leaving durable
        # unresolved intent; no automatic rollback or synthetic receipt.
        j.confirm(a,port.observe(),receipt)


def simulate_delivery(port, plan, approved, backup, signed_files, stage, journal_dir):
    roles.need(type(port) is FakePort and type(plan) is model.AndroidPartialPlan,
               "test-only local fake adapter required")
    roles.need(plan.digest() == approved and port.observe() == plan.previous,
               "unapproved or stale plan")
    model.verify_plan_backup(plan,backup)
    target = stage_candidate(plan,signed_files,stage)
    old = model.mapping(plan.backup)
    a,b = readback(port,plan,old)
    roles.need(a == b == old, "initial API/public backup bytes differ")
    with journal.Journal.create(journal_dir,plan,approved,port.observe(),backup) as j:
        forward = advance_fake(port,j,stage,backup,target)
        if forward:
            try:
                api,public = readback(port,plan,model.mapping(plan.candidate))
                return j.verify_finished(port.observe(),api,public)
            except roles.Refused:
                if j.lease.pending is not None or j.lease.poisoned:
                    raise
        j.begin_rollback(port.observe())
        roles.need(advance_fake(port,j,stage,backup,target), "rollback failed; preserve journal")
        api,public = readback(port,plan,old)
        return j.verify_finished(port.observe(),api,public)


class DeliveryContractTest(unittest.TestCase):
    def setUp(self):
        self.f = fixture.AndroidPartialTest()
        self.f.setUp()
        self.addCleanup(self.f.doCleanups)
        self.root = self.f.root
        self.plan = self.f.plan
        self.stage = self.root/"delivery-stage"
        self.journal = self.root/"delivery-journal"

    def port(self,fault=None):
        return FakePort(self.plan,self.f.backup,self.f.preserved,fault)

    def run_it(self,port):
        return simulate_delivery(port,self.plan,self.plan.digest(),self.f.backup,
                                 self.f.pair/"files",self.stage,self.journal)

    def inspect(self,port):
        return journal.Journal.inspect(self.journal,self.plan,self.plan.digest(),port.observe(),self.f.backup)

    def test_success_marker_last_with_all_assets_verified_before_metadata(self):
        port=self.port()
        result=self.run_it(port)
        self.assertFalse(result["actual_public_release"])
        self.assertEqual([a.operation for a,_ in port.log][-2:],["tag","metadata"])
        for _,body in port.log[:-1]:
            self.assertIn("<!-- android-version-code: 200049 -->",body)
        self.assertIn("<!-- android-version-code: 200050 -->",port.log[-1][1])
        self.assertEqual(len(port.log),10)
        names = fixture.android.asset_names(self.plan.version)
        self.assertEqual([(a.operation,a.name) for a,_ in port.log[:8]], [
            ("delete",names["rust_sha"]),("delete",names["rust"]),("upload",names["rust"]),("upload",names["rust_sha"]),
            ("delete",names["go_sha"]),("delete",names["go"]),("upload",names["go"]),("upload",names["go_sha"])])
        self.assertIn(("public",7),port.read_log)
        self.assertIn(("api",8),port.read_log)
        self.assertIn(("public",9),port.read_log)
        self.assertIn(("public",10),port.read_log)
        self.assertEqual(self.inspect(port)["status"],"finished")

    def test_definite_failure_and_stale_readbacks_roll_back_only_four_scope(self):
        for fault in ("definite","public-before-marker","public-after-marker"):
            with self.subTest(fault=fault):
                self.stage=self.root/("stage-"+fault)
                self.journal=self.root/("journal-"+fault)
                port=self.port(fault)
                result=self.run_it(port)
                self.assertTrue(result["rolled_back"])
                self.assertEqual(port.observe().release.metadata(),self.plan.previous.release.metadata())
                self.assertEqual(port.observe().tag_sha,self.plan.previous.tag_sha)
                self.assertEqual(port.api_bytes(),model.mapping(self.plan.backup))
                self.assertEqual(port.public_bytes(),model.mapping(self.plan.backup))
                self.assertEqual(self.inspect(port)["status"],"finished")
                if fault == "public-after-marker":
                    names = fixture.android.asset_names(self.plan.version)
                    self.assertEqual([(a.operation,a.name) for a,_ in port.log[10:14]], [
                        ("delete",names["go_sha"]),("delete",names["go"]),("upload",names["go"]),("upload",names["go_sha"])])
                    self.assertEqual([a.operation for a,_ in port.log][-2:], ["tag","metadata"])

    def test_lost_upload_receipt_stops_without_rollback_or_ownership_guess(self):
        port=self.port("lost")
        with self.assertRaises(UnknownOutcome):
            self.run_it(port)
        self.assertEqual(len(port.log),3)
        observation=self.inspect(port)
        self.assertEqual(observation["status"],"unresolved-intent")
        self.assertEqual(observation["new_ids"],[])
        with self.assertRaises(roles.Refused):
            journal.Journal.open_reconciled(self.journal,self.plan,self.plan.digest(),
                                            port.observe(),self.f.backup)

    def test_candidate_tamper_refused_before_any_write_or_journal(self):
        port=self.port()
        next(iter((self.f.pair/"files").iterdir())).write_bytes(b"tampered")
        with self.assertRaises(roles.Refused):
            self.run_it(port)
        self.assertFalse(port.log)
        self.assertFalse(self.journal.exists())

    def test_foreign_observation_after_intent_never_calls_adapter(self):
        port=self.port()
        original=journal.Journal.intent
        def foreign(j,live):
            action=original(j,live)
            if action:
                port.sim.live=replace(port.sim.live,latest_id=777)
            return action
        with patch.object(journal.Journal,"intent",foreign), self.assertRaises(UnknownOutcome):
            self.run_it(port)
        self.assertFalse(port.log)
        self.assertEqual(self.inspect(port)["status"],"unresolved-intent")


if __name__ == "__main__":
    unittest.main()
