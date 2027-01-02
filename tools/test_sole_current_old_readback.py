"""Synthetic current-old proof entrypoint, no actual network."""
from dataclasses import replace
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import sole_current_old_readback as cli
import sole_full21_readonly_runtime as runtime
import test_sole_full21_readonly_runtime as fixtures
import release_asset_roles as roles
import combined_release_replacement_model as model


class Tests(unittest.TestCase):
    def setUp(self):
        tmp=tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.x=fixtures.Fixture(Path(tmp.name).resolve())
        old=model.numbered(self.x.plan.previous.release)["SHA256SUMS.txt"]
        self.final={"reviewed_plan_matched":True,"actual_public_readback_verified":True,
                    "write_ready":False,"publish_authorized":False,
                    "execution_block":"SOLE_FULL_EXTERNAL_EXECUTOR_NOT_REVIEWED"}
        self.initial={**self.final,"reviewed_plan_matched":False}
        self.i={"id":1}
        self.f={"id":2}
        for module,key,value in (
            (cli,"PLAN_SHA",self.x.plan.digest()),(cli,"RELEASE_ID",self.x.plan.previous.release.id),
            (runtime,"RELEASE_ID",self.x.plan.previous.release.id),
            (cli,"INDEX_ID",old.id),(cli,"INDEX_SIZE",old.size),(cli,"INDEX_DIGEST",old.digest)):
            p=patch.object(module,key,value)
            p.start()
            self.addCleanup(p.stop)

    def prove(self,final=None):
        return cli.prove_current_old(self.x.plan,self.initial,
            self.final if final is None else final,self.i,self.f,self.x)

    def test_old_bytes_readback_not_publication(self):
        result=self.prove()
        self.assertTrue(result["actual_current_public_and_api_readback_verified"])
        self.assertFalse(result["actual_missing_asset_test_executed"])
        self.assertFalse(result["publish_authorized"])
        self.assertFalse(result["write_ready"])
        self.assertEqual(len(result["readback"]["api"]),21)

    def test_review_flag_or_current_old_state_changed(self):
        with self.assertRaises(roles.Refused):
            self.prove({**self.final,"publish_authorized":True})
        self.x.live=replace(self.x.live,latest_id=99999)
        with self.assertRaises(roles.Refused):
            self.prove()

    def test_distinct_current_public_readback_mismatch(self):
        self.x.public_bytes["SHA256SUMS.txt"]+=b"bad"
        with self.assertRaises(roles.Refused):
            self.prove()

if __name__=="__main__":
    unittest.main()
