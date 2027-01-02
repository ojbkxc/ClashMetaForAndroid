"""Fresh controller wrapper schema guard; no API calls."""
import base64,hashlib,unittest
from copy import deepcopy
import fresh_empty_create_workflow as fresh
import publish_dual_release as android
import release_asset_roles as roles
from test_combined_create_only_workflow import make_request
DELTA='f'*64

def encode(obj):
    b=android.canonical(obj)
    return base64.b64encode(b).decode(),hashlib.sha256(b).hexdigest()

class WrapperTest(unittest.TestCase):
    def new(self):
        r=make_request(); r["source"]=fresh.PRODUCT; r["controller_delta_sha"]=DELTA
        r["desktop_pins"]["source"]=fresh.PRODUCT; r["desktop_pins"]["version"]="2.0.4"
        r["desktop_pins_sha"]=hashlib.sha256(android.canonical(r["desktop_pins"])).hexdigest()
        return r
    def test_projection_and_full_digest(self):
        r=self.new(); b,h=encode(r); got=fresh.decode(b,h,fresh.PRODUCT,DELTA)
        self.assertEqual(got,{k:v for k,v in r.items() if k!="controller_delta_sha"})
        for expected,product,delta in [("a"*64,fresh.PRODUCT,DELTA),(h,"c"*40,DELTA),(h,fresh.PRODUCT,"b"*64)]:
            with self.assertRaises(roles.Refused): fresh.decode(b,expected,product,delta)
    def test_unknown_or_duplicate_key(self):
        r=self.new(); r["alien"]=1; b,h=encode(r)
        with self.assertRaises(roles.Refused): fresh.decode(b,h,fresh.PRODUCT,DELTA)
        raw=b'{"source":"a","source":"b"}'
        with self.assertRaises(roles.Refused): fresh.decode(base64.b64encode(raw).decode(),hashlib.sha256(raw).hexdigest(),fresh.PRODUCT,DELTA)

if __name__=="__main__": unittest.main()
