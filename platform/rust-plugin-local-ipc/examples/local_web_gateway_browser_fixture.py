"""Explicit synthetic native fixture. No production browser authentication.

Real browser navigation and POST go to the actual Rust TCP listener. Native
test-only route continuation injects headers; it never fulfills/fakes HTTP.
Secret material stays in this isolated fixture process/transport, not page JS,
URL, DOM, storage, logs or output.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
from playwright.sync_api import sync_playwright

def main():
    h=json.load(sys.stdin)
    origin=h["origin"]
    assert origin.startswith("http://127.0.0.1:") and origin[len("http://127.0.0.1:"):].isdigit()
    auth=dict(h["headers"])
    with sync_playwright() as pw:
        browser=pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_BINARY"),headless=True,
            args=["--no-sandbox","--disable-background-networking","--disable-component-update",
                  "--disable-sync","--no-first-run","--no-proxy-server"])
        context=browser.new_context(service_workers="block")
        page=context.new_page()
        seen=[]
        def route(r):
            if r.request.url==origin+"/" and r.request.method=="GET":
                seen.append("boot")
                r.continue_()
            elif r.request.url==origin+"/v1/plugin-inventory" and r.request.method=="POST":
                seen.append("read")
                # Exact request only, actual browser-generated Host/Origin.
                # No header values exposed to page JS or any other URL.
                r.continue_(headers={**r.request.headers,**auth})
            else:
                r.abort()
        page.route("**/*",route)
        page.goto(origin+"/",wait_until="domcontentloaded",timeout=5000)
        assert page.title()=="Local read-only session"
        assert "Local read-only session" in page.locator("body").inner_text()
        assert all(secret not in page.content() and secret not in page.url for secret in auth.values())
        reply=page.evaluate("""async()=>{
          const r=await fetch('/v1/plugin-inventory',{method:'POST',credentials:'omit',cache:'no-store'});
          return {status:r.status,type:r.headers.get('content-type'),cache:r.headers.get('cache-control'),
                  cors:r.headers.get('access-control-allow-origin'),body:await r.text()};
        }""")
        assert reply["status"]==200 and reply["type"]=="application/json"
        assert "no-store" in reply["cache"] and reply["cors"] is None
        projection=json.loads(reply["body"])
        assert projection["inventory"]["digest"]==h["inventoryDigest"]
        assert seen==["boot","read"]
        assert page.evaluate("()=>localStorage.length===0&&sessionStorage.length===0")
        assert all(v not in page.content() for v in (auth["authorization"],auth["x-lxseek-csrf"]))
        page.unroute("**/*")
        page.route("**/*",lambda r: r.continue_() if r.request.url==origin+"/v1/plugin-inventory" else r.abort())
        rejected=page.evaluate("""async()=>{
          try {await fetch('/v1/plugin-inventory',{method:'POST',credentials:'omit'});return false}
          catch {return true}
        }""")
        assert rejected
        context.close();browser.close()
    model=Path(sys.argv[1]).resolve().as_uri()
    js=r'''
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const [module]=process.argv.slice(1);
const {PluginPageSession,pluginStatus}=await import(module);
const {owner,session,body}=JSON.parse(readFileSync(0,"utf8"));
const p=new PluginPageSession(owner,session);
assert.equal(p.observe(body),true);
assert.equal(p.snapshot.visible,true);
assert.equal(p.snapshot.manageable,false);
assert.equal(p.snapshot.rows.length,1);
assert.equal(pluginStatus(p.snapshot.rows[0]),"installed_metadata_only");
assert.deepEqual(p.snapshot.rows[0].actions,[]);
assert.equal(p.review("blueplanet.rank","disable"),null);
p.close();assert.equal(p.snapshot.visible,false);
assert.equal(p.observe(body),false);
'''
    subprocess.run(["node","--input-type=module","-e",js,model],
                   input=json.dumps({"owner":h["owner"],"session":h["session"],"body":projection}),text=True,check=True,capture_output=True,timeout=5)
    print("real localhost Chromium GET/POST, no replay and exact existing Web view model PASS")

if __name__=="__main__":
    main()
