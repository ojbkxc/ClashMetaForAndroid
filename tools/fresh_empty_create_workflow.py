"""Fresh empty release evidence materializer; no mutation itself."""
from __future__ import annotations
import argparse, base64, hashlib, json, sys
from pathlib import Path
import combined_create_only_workflow as materializer
import fresh_empty_create_release as controller
import publish_dual_release as android
import release_asset_roles as roles
need=roles.need
PRODUCT=controller.PRODUCT

def decode(encoded, sha, product, delta):
    need(product==PRODUCT and android.sha_hex(delta) and android.sha_hex(sha)
         and isinstance(encoded,str) and 0<len(encoded)<=materializer.MAX_REQUEST*4//3,'invalid fresh request pins')
    raw=base64.b64decode(encoded,validate=True)
    need(0<len(raw)<=materializer.MAX_REQUEST and hashlib.sha256(raw).hexdigest()==sha,'fresh request SHA differs')
    def unique(items):
        obj={}
        for k,v in items:
            need(k not in obj,'duplicate fresh request field')
            obj[k]=v
        return obj
    request=json.loads(raw,object_pairs_hook=unique)
    need(isinstance(request,dict) and raw==android.canonical(request)
         and request.get('source')==product and request.get('controller_delta_sha')==delta,'fresh request identity differs')
    old=dict(request); del old['controller_delta_sha']; reduced=android.canonical(old)
    return materializer.parse_request(base64.b64encode(reduced).decode('ascii'),hashlib.sha256(reduced).hexdigest(),product)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    p.add_argument('phase',choices=('plan','stage-draft','verify-draft','finalize'))
    for name in ('request-base64','request-sha','source','controller-delta-sha'):
        p.add_argument('--'+name,required=True)
    for name in ('inputs','work','bt'):
        p.add_argument('--'+name,type=Path,required=True)
    p.add_argument('--stage-run',default='');p.add_argument('--stage-proof',default='')
    a=p.parse_args(); current=android.require_ci_main()
    request=decode(a.request_base64,a.request_sha,a.source,a.controller_delta_sha)
    controller.verify_controller(a.source,current,a.controller_delta_sha)
    argv=materializer.phase_args(a.phase,request,a.inputs,a.work,a.bt,a.stage_run,a.stage_proof)
    argv[0]='fresh_empty_create_release'
    argv+=['--source',a.source,'--controller-delta-sha',a.controller_delta_sha]
    materializer.materialize(controller.FreshGitHubClient(a.source),request,a.inputs)
    sys.argv=argv;controller.main()

if __name__=='__main__':
    try:main()
    except Exception as e:raise SystemExit('fresh empty workflow refused: '+type(e).__name__) from None
