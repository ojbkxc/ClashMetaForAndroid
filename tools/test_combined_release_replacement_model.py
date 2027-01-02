"""Synthetic state machine tests; never use GitHub or actual release bytes."""
from dataclasses import replace
from pathlib import Path
import tempfile
import unittest
import hashlib

import combined_release_replacement_model as model
import release_asset_roles as roles
from test_verify_unified_release_preflight import raw_release, android_files, VERSION, CODE, SOURCE


NEW = "c" * 40


def sha(b):
    return hashlib.sha256(b).hexdigest()


def files(version, variant):
    desktop = roles.role_names(version, "desktop")
    values = {}
    for name in desktop:
        if name.endswith(".sha256") or name == "SHA256SUMS.txt":
            continue
        data = (variant + ":" + name).encode()
        values[name] = data
        values[name + ".sha256"] = f"{sha(data)}  {name}\n".encode()
    values["SHA256SUMS.txt"] = "".join(
        f"{sha(values[n])}  {n}\n" for n in sorted(values) if not n.endswith(".sha256")).encode()
    return values


def android_variant(version, variant):
    base = android_files(version)
    values = {}
    for n,b in base.items():
        if n.endswith(".sha256"):
            continue
        values[n] = variant.encode() + b
        values[n + ".sha256"] = f"{sha(values[n])}  {n}\n".encode()
    return values


def write(root, values):
    root.mkdir()
    for n, data in values.items():
        (root / n).write_bytes(data)


class Simulator:
    """Exact local fake transition adapter, no API capability."""
    def __init__(self, previous):
        self.live = previous
        self.id = 50_000
        self.deleted = []

    def apply(self, action):
        current = self.live.release
        have = model.numbered(current)
        receipt = None
        if action.operation == "delete":
            assert have[action.name].id == action.asset_id
            self.deleted.append(action.asset_id)
            del have[action.name]
        elif action.operation == "upload":
            self.id += 1
            receipt = roles.Asset(self.id, action.name, action.size, action.digest, "uploaded",
                f"https://github.com/{roles.REPO}/releases/download/{current.tag}/{action.name}")
            have[action.name] = receipt
        elif action.operation == "metadata":
            current = replace(current, source=action.source, title=action.title, body=action.body)
        elif action.operation == "tag":
            self.live = replace(self.live, tag_sha=action.source)
        else:
            assert False
        self.live = replace(self.live, release=replace(current,
            assets=tuple(sorted(have.values(), key=lambda x:x.name))))
        return receipt

    def advance(self, lease, count=None):
        n = 0
        while count is None or n < count:
            a = lease.next(self.live)
            if a is None:
                return
            receipt = self.apply(a)
            lease.confirm(a, self.live, receipt)
            n += 1


class CombinedReplacementTest(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        root = Path(self.tmp.name)
        self.backup = root / "backup"
        self.signed = root / "signed"
        self.desktop = root / "desktop"
        old = {**android_variant(VERSION,"old"), **files(VERSION,"old")}
        write(self.backup, old)
        write(self.signed, android_variant(VERSION,"new"))
        write(self.desktop, files(VERSION,"new"))
        self.raw = raw_release(VERSION, SOURCE, 900, old, 1)
        self.raw_prior = raw_release("2.0.3", "b"*40, 901, android_files("2.0.3"), 1000)
        self.previous = model.observed(self.raw, version=VERSION, tag_sha=SOURCE, latest_id=900,
                                       preserved_raw=self.raw_prior, preserved_tag_sha="b"*40)
        self.plan = self.make_plan()
        self.lease = model.Lease(self.plan, self.plan.digest(), self.previous)
        self.fake = Simulator(self.previous)

    def make_plan(self):
        return model.plan_replacement(self.previous, VERSION, CODE + 1, NEW, self.backup,
                                      self.signed, self.desktop)

    def test_from_exact_21_to_new_21_and_two_download_inventories_required(self):
        self.assertEqual(len(self.plan.backup), 21)
        self.fake.advance(self.lease)
        target = model.mapping(self.plan.candidate)
        bad = dict(target)
        bad.pop(next(iter(bad)))
        for api, public in ((bad, target), (target, bad)):
            with self.assertRaises(roles.Refused):
                self.lease.verify_finished(self.fake.live, api, public)
        result = self.lease.verify_finished(self.fake.live, target, target)
        self.assertEqual(result["source"], NEW)
        self.assertFalse(result["actual_public_release"])
        self.assertEqual(self.fake.live.release.id, 900)
        self.assertEqual(self.fake.live.preserved, self.previous.preserved)
        self.assertEqual(len(self.fake.deleted), 21)
        self.assertTrue(set(self.fake.deleted) == {a.id for a in self.previous.release.assets})

    def test_partial_replacement_rollback_restores_bytes_and_only_deletes_owned_upload_ids(self):
        # Delete index, sidecar and payload, upload new payload; fail uploading sidecar.
        self.fake.advance(self.lease, 4)
        pending = self.lease.next(self.fake.live)
        self.assertEqual(pending.operation, "upload")
        self.lease.failed_before_change(self.fake.live)
        old_deleted = list(self.fake.deleted)
        self.lease.begin_rollback(self.fake.live, self.backup)
        self.fake.advance(self.lease)
        target = model.mapping(self.plan.backup)
        result = self.lease.verify_finished(self.fake.live, target, target)
        self.assertTrue(result["rolled_back"])
        self.assertEqual(result["source"], SOURCE)
        self.assertEqual(self.fake.live.release.metadata(), self.previous.release.metadata())
        self.assertEqual(self.fake.deleted[:len(old_deleted)], old_deleted)
        self.assertEqual(self.fake.deleted[len(old_deleted):], [50_001])
        # GitHub re-uploaded original bytes use new IDs; never claim old IDs preserved.
        self.assertNotEqual(self.fake.live.release.assets, self.previous.release.assets)
        self.assertEqual(model.inventory(self.fake.live.release), model.inventory(self.previous.release))

    def test_full_order_preserves_go_and_checksum_consistency_in_both_directions(self):
        old = model.mapping(self.plan.backup)
        new = model.mapping(self.plan.candidate)
        declared = roles.expected_roles(VERSION)
        desktop = roles.role_names(VERSION, "desktop")
        go = {n for n, r in declared.items() if r in (roles.Role.GO_APK, roles.Role.GO_SHA)}
        rust = roles.role_names(VERSION, "android") - go
        original = model.numbered(self.previous.release)

        def exact(state, names, wanted):
            return all(state.get(n) == wanted[n] for n in names)

        def coherent(state):
            for name in state:
                if name.endswith(".sha256"):
                    payload = name.removesuffix(".sha256")
                    self.assertIn(payload, state)
                    self.assertTrue(any(exact(state, {payload, name}, generation)
                                        for generation in (old, new)))
            if "SHA256SUMS.txt" in state:
                self.assertTrue(any(exact(state, desktop, generation)
                                    for generation in (old, new)))

        def drive(reverse=False):
            writes = []
            wanted = old if reverse else new
            while (action := self.lease.next(self.fake.live)) is not None:
                before = model.inventory(self.fake.live.release)
                coherent(before)
                if not reverse and not exact(before, desktop | rust, new):
                    self.assertTrue(all(model.numbered(self.fake.live.release).get(n) == original[n] for n in go))
                if not reverse and action.name in go:
                    self.assertTrue(exact(before, desktop | rust, new))
                if reverse and action.name in rust | desktop:
                    self.assertTrue(exact(before, go, old))
                if reverse and action.name in desktop:
                    self.assertTrue(exact(before, rust, old))
                if action.operation in ("tag", "metadata"):
                    self.assertEqual(before, wanted)
                if action.operation == "metadata":
                    self.assertEqual(self.fake.live.tag_sha, SOURCE if reverse else NEW)
                receipt = self.fake.apply(action)
                self.lease.confirm(action, self.fake.live, receipt)
                coherent(model.inventory(self.fake.live.release))
                writes.append((action.operation, action.name))
            self.assertEqual([op for op, _ in writes[-2:]], ["tag", "metadata"])
            self.assertEqual(model.inventory(self.fake.live.release), wanted)
            return writes

        forward = drive()
        self.assertEqual(forward[0], ("delete", "SHA256SUMS.txt"))
        self.assertEqual(len(forward), 44)
        self.lease.begin_rollback(self.fake.live, self.backup)
        reverse = drive(reverse=True)
        self.assertEqual(len(reverse), 44)
        self.assertIn(reverse[0][1], go)
        self.assertTrue(self.lease.verify_finished(self.fake.live, old, old)["rolled_back"])

    def test_complete_new_generation_public_mismatch_can_rollback_all_owned_ids(self):
        self.fake.advance(self.lease)
        with self.assertRaises(roles.Refused):
            self.lease.verify_finished(self.fake.live, model.mapping(self.plan.candidate), {})
        forward_ids = {a.id for a in self.fake.live.release.assets}
        self.lease.begin_rollback(self.fake.live, self.backup)
        self.fake.advance(self.lease)
        self.assertEqual(set(self.fake.deleted[21:]), forward_ids)
        target = model.mapping(self.plan.backup)
        self.assertTrue(self.lease.verify_finished(self.fake.live, target, target)["rolled_back"])

    def test_sole_200052_to_200053_forward_rollback_and_explicit_absence(self):
        raw = {**self.raw, "target_commitish": model.SOLE_BASELINE_SOURCE,
               "body": "<!-- android-version-code: 200052 -->"}
        def obs(ids=(900,), refs=None):
            return model.sole_observed(raw, version=VERSION, tag_sha=model.SOLE_BASELINE_SOURCE,
                latest_id=900, listed_release_ids=ids, listed_tag_refs=refs if refs is not None
                else {"refs/tags/v2.0.4": model.SOLE_BASELINE_SOURCE})
        previous = obs()
        for ids, refs in [((900,901),None),((900,900),None),((),None),((900,),{}),
                ((900,),{"refs/tags/v2.0.4":model.SOLE_BASELINE_SOURCE,
                         "refs/tags/v2.0.3":"b"*40})]:
            with self.assertRaises(roles.Refused):
                obs(ids,refs)
        plan = model.plan_sole_replacement(previous,VERSION,200053,NEW,
                                           self.backup,self.signed,self.desktop)
        self.assertNotIn("v2.0.3", plan.new_body)
        self.assertIn("<!-- android-version-code: 200053 -->", plan.new_body)
        for bad in (replace(plan,code=200052),
                    replace(plan,previous=replace(previous,other_release_ids=(901,))),
                    replace(plan,previous=replace(previous,other_tag_refs=("refs/tags/v2.0.3",))),
                    replace(plan,previous=replace(previous,tag_sha="a"*40))):
            with self.assertRaises(roles.Refused):
                model.Lease(bad,bad.digest(),bad.previous)
        lease = model.Lease(plan,plan.digest(),previous)
        fake = Simulator(previous)
        fake.advance(lease)
        self.assertEqual(model.inventory(fake.live.release),model.mapping(plan.candidate))
        lease.begin_rollback(fake.live,self.backup)
        fake.advance(lease)
        self.assertEqual(fake.live.other_release_ids,())
        self.assertEqual(fake.live.other_tag_refs,())
        target = model.mapping(plan.backup)
        self.assertTrue(lease.verify_finished(fake.live,target,target)["rolled_back"])
        lease = model.Lease(plan,plan.digest(),previous)
        with self.assertRaises(roles.Refused):
            lease.next(replace(previous,other_release_ids=(901,)))
        self.assertTrue(lease.poisoned)
        # Legacy plan must never silently adopt a sole observation.
        legacy=replace(self.plan,previous=previous)
        with self.assertRaises(roles.Refused):
            model.Lease(legacy,legacy.digest(),previous)

    def test_unknown_upload_never_auto_rolls_back(self):
        self.fake.advance(self.lease, 3)
        a = self.lease.next(self.fake.live)
        self.fake.apply(a)  # remote success simulated, receipt lost
        with self.assertRaises(roles.Refused):
            self.lease.failed_before_change(self.fake.live)
        with self.assertRaises(roles.Refused):
            self.lease.begin_rollback(self.fake.live, self.backup)
        self.assertTrue(self.lease.poisoned)

    def test_foreign_changes_at_any_step_refuse_writes(self):
        for altered in (replace(self.previous, latest_id=123),
                        replace(self.previous, tag_sha="9"*40),
                        replace(self.previous, release=replace(self.previous.release, body="foreign")),
                        replace(self.previous, release=replace(self.previous.release,
                            assets=self.previous.release.assets[1:])),
                        replace(self.previous, preserved=replace(self.previous.preserved, title="foreign"))):
            with self.subTest(altered=altered):
                lease = model.Lease(self.plan, self.plan.digest(), self.previous)
                with self.assertRaises(roles.Refused):
                    lease.next(altered)
                self.assertTrue(lease.poisoned)

    def test_refuse_wrong_plan_hash_backup_mutation_and_new_inventory(self):
        with self.assertRaises(roles.Refused):
            model.Lease(self.plan, "0"*64, self.previous)
        self.fake.advance(self.lease, 2)
        first = next(iter(self.backup.iterdir()))
        first.write_bytes(b"changed")
        with self.assertRaises(roles.Refused):
            self.lease.begin_rollback(self.fake.live, self.backup)
        with self.assertRaises(roles.Refused):
            self.make_plan()

    def test_non_increment_or_invalid_updater_marker_refused(self):
        for code in (CODE - 1, CODE):
            with self.subTest(code=code), self.assertRaises(roles.Refused):
                model.plan_replacement(self.previous, VERSION, code, NEW, self.backup,
                                       self.signed, self.desktop)
        valid = self.previous
        for body in ("missing marker", "<!-- android-version-code: 0 -->",
                     f"<!-- android-version-code: {CODE + 1} -->",
                     valid.release.body + f"\n<!-- android-version-code: {CODE} -->",
                     valid.release.body + "\n<!-- android-rust-version-code: 200050 -->",
                     valid.release.body + "\n<!-- android-rust-pure-version-code: 200050 -->"):
            self.previous = replace(valid, release=replace(valid.release, body=body))
            with self.subTest(body=body), self.assertRaises(roles.Refused):
                self.make_plan()

    def test_existing_four_or_twentieth_asset_refuse(self):
        old = self.previous
        for take in (4,20):
            self.previous = replace(old, release=replace(old.release, assets=old.release.assets[:take]))
            with self.assertRaises(roles.Refused):
                self.make_plan()


if __name__ == "__main__":
    unittest.main()
