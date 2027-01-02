import unittest
from copy import deepcopy
from unittest.mock import patch
import sole_environment_readback as s
class Mock:
    def __init__(self,responses):self.responses=iter(responses);self.calls=[]
    def get(self,path):self.calls.append(path);return next(self.responses)
class Test(unittest.TestCase):
    def setUp(self):
        self.e={"id":11,"name":s.ENV,"can_admins_bypass":False,
                "deployment_branch_policy":{"protected_branches":False,"custom_branch_policies":True},
                "protection_rules":[{"type":"required_reviewers","prevent_self_review":False,"reviewers":[{"type":"User","reviewer":{"id":s.OWNER}}]},{"type":"branch_policy"}]}
        self.b={"total_count":1,"branch_policies":[{"id":22,"name":"main","type":"branch"}]}
    def obs(self):
        m=Mock([{"ok":deepcopy(self.e)},{"ok":deepcopy(self.b)}]*2)
        r=s.observe(m);self.assertEqual(m.calls,list(s.PATHS)*2);return r
    def test_positive_no_authorization(self):
        r=self.obs();self.assertTrue(r["policy_verified"])
        self.assertFalse(r["publish_authorized"]);self.assertFalse(r["write_ready"])
    def test_missing_admin_and_branch_type(self):
        del self.e["can_admins_bypass"];self.assertEqual(self.obs()["observation"],"admin_bypass_unverified")
        self.e["can_admins_bypass"]=False;del self.b["branch_policies"][0]["type"]
        self.assertFalse(self.obs()["policy_verified"])
    def test_perm_denied(self):
        m=Mock([{"error":"http_refused","status":403},{"ok":self.b}]*2)
        r=s.observe(m);self.assertFalse(r["policy_verified"]);self.assertEqual(r["provider_errors"][0]["status"],403)
    def test_changed(self):
        b=deepcopy(self.b);b["branch_policies"][0]["name"]="other"
        m=Mock([{"ok":self.e},{"ok":self.b},{"ok":self.e},{"ok":b}])
        self.assertEqual(s.observe(m)["observation"],"changed_during_read")
    def test_identity_policy(self):
        self.e["protection_rules"][0]["reviewers"][0]["reviewer"]["id"]=12
        self.assertEqual(self.obs()["observation"],"reviewer_unverified")
    def test_main_only(self):
        self.b["branch_policies"][0]["type"]="tag";self.assertFalse(self.obs()["policy_verified"])
    def test_non_get_paths(self):
        r=s.Reader("mock-read-token")
        with self.assertRaises(ValueError):r.get(s.ROOT+"/approvals")
        with self.assertRaises(ValueError):r.get("https://example.com/")
    def test_duplicate_provider_json(self):
        with self.assertRaises(ValueError):s.parse(b'{"id":1,"id":2}')
    def test_no_redirect(self):
        self.assertIsNone(s.NoRedirect().redirect_request(None,None,None,None,None,None))
if __name__=="__main__":unittest.main()
