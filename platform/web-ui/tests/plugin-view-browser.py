"""Actual loopback Chromium acceptance for a synthetic, nondeployable view."""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
import argparse
import os
import json
import threading
from playwright.sync_api import sync_playwright
ROOT=Path(__file__).resolve().parents[1]
ALLOWED={"styles.css","plugin-view.css","plugin-view.mjs","plugin-model.mjs","plugin-transfer-model.mjs",
 "tests/plugin-view-preview.html","tests/plugin-view-preview.mjs","plugin-local-port.mjs"}
@contextmanager
def site():
 class Handler(BaseHTTPRequestHandler):
  def do_GET(self):
   rel=self.path.lstrip("/")
   if rel not in ALLOWED:
    self.send_error(404);return
   p=ROOT/rel;b=p.read_bytes()
   mime={"html":"text/html; charset=utf-8","css":"text/css; charset=utf-8","mjs":"text/javascript; charset=utf-8"}[p.suffix[1:]]
   self.send_response(200);self.send_header("Content-Type",mime)
   self.send_header("Content-Length",str(len(b)));self.end_headers();self.wfile.write(b)
  def log_message(self,*a):pass
 server=ThreadingHTTPServer(("127.0.0.1",0),Handler)
 thread=threading.Thread(target=server.serve_forever,daemon=True);thread.start()
 try:yield f"http://127.0.0.1:{server.server_port}"
 finally:server.shutdown();server.server_close();thread.join()
def inspect(page,url):
 page.goto(url+"/tests/plugin-view-preview.html")
 page.locator(".plugin-center").wait_for()
 assert page.locator(".plugin-center").is_visible()
 assert page.get_by_text("离线合成界面预览").is_visible()
 assert page.locator("body").evaluate("(n)=>n.scrollWidth<=innerWidth")
 assert page.locator(".plugin-row").count()==4
 assert all(v["height"]>=48 for v in page.locator(".plugin-tab,.plugin-row,.plugin-actions button").evaluate_all("(ns)=>ns.filter(n=>!!n.getClientRects().length).map(n=>({height:n.getBoundingClientRect().height}))"))
def main():
 p=argparse.ArgumentParser();p.add_argument("--screenshots",type=Path);p.add_argument("--manager-fixture",type=Path);a=p.parse_args()
 checks=0
 with site() as url,sync_playwright() as pw:
  chrome=pw.chromium.launch(executable_path=os.environ.get("CHROMIUM_BINARY"),headless=True,args=["--no-sandbox"])
  for w,h,theme,scale in [(320,720,"light",1),(360,780,"dark",1),(393,800,"light",1.3),
                          (412,850,"dark",1.5),(700,360,"light",1.3),(1100,700,"dark",1)]:
   page=chrome.new_page(viewport={"width":w,"height":h},color_scheme=theme,reduced_motion="reduce")
   external=[];errors=[]
   page.on("request",lambda req:external.append(req.url) if not req.url.startswith(url+"/") else None)
   page.on("pageerror",lambda e:errors.append(str(e)))
   inspect(page,url);page.evaluate("(x)=>document.documentElement.style.fontSize=(x*100)+'%'",scale)
   assert page.locator("body").evaluate("(n)=>n.scrollWidth<=innerWidth")
   page.get_by_role("button",name="预览更新",exact=True).click()
   dialog=page.get_by_role("dialog",name="扩展权限确认")
   assert dialog.is_visible() and dialog.get_by_text("新增 1").is_visible()
   assert dialog.get_by_text("读取宿主审核后的状态摘要").count()>=1
   assert dialog.locator("details summary").count()==2
   dialog.locator("details summary").first.click();assert dialog.locator("details").first.get_by_text("a"*64,exact=True).is_visible()
   dialog.locator("details summary").first.click()
   assert dialog.get_by_role("button",name="交由宿主确认").count()==0
   assert dialog.evaluate("(n)=>n.scrollWidth<=n.clientWidth+1")
   dialog.evaluate("(n)=>n.scrollTop=0")
   if a.screenshots:
    a.screenshots.mkdir(parents=True,exist_ok=True)
    page.screenshot(path=a.screenshots/f"plugin-review-{w}-{theme}-{scale}.png")
   page.keyboard.press("Escape");assert not dialog.is_visible()
   assert page.locator("button:focus").text_content()=="预览更新"
   page.get_by_role("button",name="可发现",exact=True).click()
   page.get_by_role("searchbox").fill("offline-check")
   assert page.locator(".plugin-row").count()==1
   page.get_by_role("button",name="预览安装",exact=True).click()
   assert dialog.get_by_text("安装或更新后不会自动启用",exact=False).is_visible()
   dialog.get_by_role("button",name="关闭").click()
   if a.screenshots:page.screenshot(path=a.screenshots/f"plugin-catalog-{w}-{theme}-{scale}.png")
   assert not external and not errors
   page.close();checks+=1
  page=chrome.new_page(viewport={"width":393,"height":800})
  inspect(page,url)
  # Real component's injected review port is exercised with a synthetic in-memory
  # callback only. It is not a production host, confirmation or installation.
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const {PluginPageSession}=await import("../plugin-model.mjs");
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    const hidden=new PluginPageSession("x","y"),view=createPluginCenter({session:hidden});
    stage.append(view.element);window.testView=view;
  }""")
  assert not page.locator(".plugin-center").is_visible()
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const row=f.rows[0], readonly={...row,actions:[]};
    const s=f.testSession(f.snapshot([readonly],"1","read_only"));
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    const view=createPluginCenter({session:s,onReview:()=>{throw new Error("must not call");}});
    stage.append(view.element);
  }""")
  assert page.locator(".plugin-center").is_visible() and page.locator(".plugin-actions button").count()==0
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const s=f.testSession(f.snapshot([f.rows[0]]));
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    window.requests=[];window.s=s;window.f=f;
    const view=createPluginCenter({session:s,onReview:p=>{window.requests.push(p);window.q=s.confirm(p,"native-req")}});
    stage.append(view.element);window.v=view;
  }""")
  page.get_by_role("button",name="更新",exact=True).click()
  page.evaluate("s.observe(f.snapshot([f.rows[0]],'2'));v.refresh()")
  assert not page.get_by_role("dialog").is_visible() and page.evaluate("requests.length")==0
  page.get_by_role("button",name="更新",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  assert page.evaluate("requests.length")==1 and page.get_by_text("已安装 · 未启用",exact=True).count()>=1
  assert page.evaluate("requests[0].revision")=="2"
  assert page.locator(".plugin-actions button").count()==0
  assert page.evaluate("s.pending")
  # Explicit failing readback at unchanged revision ends pending without fake
  # operation success, and permits a new deliberate user review.
  page.evaluate("""()=>{s.settle(q,{owner:q.owner,session:q.session,requestId:q.requestId,outcome:"failed"},f.snapshot([f.rows[0]],"2"));v.refresh()}""")
  assert page.get_by_text("宿主报告操作失败",exact=False).is_visible()
  assert page.get_by_role("button",name="更新",exact=True).is_visible()
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const s=f.testSession(f.snapshot([f.rows[0]]));
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    window.requests=[];window.s=s;
    const view=createPluginCenter({session:s,onReview:p=>window.requests.push(p)});
    stage.append(view.element);window.v=view;
  }""")
  page.get_by_role("button",name="更新",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  page.get_by_text("当前扩展状态未确认",exact=False).wait_for()
  assert page.evaluate("requests.length")==1 and page.locator(".plugin-actions button").count()==0
  assert page.locator(".plugin-row").count()==0
  # Contradictory receipt plus applied resulting state also closes authority,
  # rather than displaying a failure while enabling repeat submission.
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const old=f.rows[0],next=old.catalog.package;
    const s=f.testSession(f.snapshot([old]));
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    const view=createPluginCenter({session:s,onReview:p=>{
      const q=s.confirm(p,"native-contradiction");
      if(!q)throw new Error("missing request");
      const changed={...old,catalog:null,installed:{state:"installed",package:next},
        activation:{state:"inactive",pack_sha:next.pack_sha,manifest_sha:next.manifest_sha},actions:["enable","remove"]};
      s.settle(q,{owner:q.owner,session:q.session,requestId:q.requestId,outcome:"failed"},f.snapshot([changed],"2"));
    }});
    stage.append(view.element);
  }""")
  page.get_by_role("button",name="更新",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  page.get_by_text("当前扩展状态未确认",exact=False).wait_for()
  assert page.locator(".plugin-actions button").count()==0 and page.locator(".plugin-row").count()==0
  checks+=1
  # Actual component->local port flow, only a synthetic in-process native
  # adapter. No network, authenticated endpoint, real install or runtime.
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const {PluginLocalHostPort}=await import("../plugin-local-port.mjs");
    const candidate=f.rows.find(r=>!r.installed),offered={...candidate,management_only:true};
    const pkg=offered.catalog.package;
    const meta={...offered,catalog:null,installed:{state:"installed",package:pkg},activation:null,actions:["disable","remove"]};
    const disabled={...meta,installed:{state:"disabled",package:pkg},actions:["remove"]};
    let current=f.snapshot([offered],"1"),plan=null,serial=0;
    const calls=[];
    const bridge={
      read:async(scope)=>{calls.push("read");return current;},
      review:async(scope,p)=>{calls.push("native-reviewed");plan=p;
        return {...scope,decision:"approved",requestId:"native-"+(++serial),reviewed:p};},
      commit:async(scope,requestId)=>{calls.push("native-commit");if(!plan||requestId!=="native-"+serial)throw new Error("fixture");
        const next=plan.action==="install"?[meta]:plan.action==="disable"?[disabled]:[];
        current=f.snapshot(next,String(serial+1));plan=null;
        return {receipt:{...scope,requestId,outcome:"applied"},projection:current};},
      retire:()=>{calls.push("retired");}
    };
    const port=new PluginLocalHostPort(bridge,current.owner,current.session);
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
    await port.read();
    const view=createPluginCenter({session:port.presentation,onReview:p=>port.review(p)});
    stage.append(view.element);window.calls=calls;window.port=port;window.v=view;
  }""")
  page.get_by_role("button",name="可发现",exact=True).click()
  page.get_by_role("button",name="安装",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  page.get_by_role("button",name="已安装",exact=True).click()
  page.get_by_text("已安装 · 尚无使用宿主",exact=True).wait_for()
  assert page.get_by_role("button",name="启用",exact=True).count()==0
  page.get_by_role("button",name="停用授权",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  page.get_by_text("已停用",exact=True).wait_for()
  page.get_by_role("button",name="移除扩展",exact=True).click()
  page.get_by_role("button",name="交由宿主确认",exact=True).click()
  page.get_by_text("尚未安装扩展",exact=True).wait_for()
  assert page.evaluate("calls.filter(x=>x==='native-commit').length")==3
  page.evaluate("port.close();v.refresh()")
  assert page.locator(".plugin-row").count()==0
  checks+=1
  # Inject only synthetic host readbacks; transport completion is not success.
  page.evaluate("""async()=>{
    const f=await import("./plugin-view-preview.mjs");
    const {createPluginCenter}=await import("../plugin-view.mjs");
    const {PluginTransferSession}=await import("../plugin-transfer-model.mjs");
    const row=f.rows[0],s=f.testSession(f.snapshot([row]));
    const t=new PluginTransferSession(s.snapshot.owner,s.snapshot.session),p=row.catalog.package;
    const read=(phase,revision,received,actions)=>({schema:1,owner:s.snapshot.owner,session:s.snapshot.session,revision,inventory_revision:s.snapshot.inventory.revision,inventory_digest:s.snapshot.inventory.digest,rows:[{id:row.id,operation_id:"transfer-1",pack_sha:p.pack_sha,phase,received_bytes:received,total_bytes:p.bytes,error:null,actions}]});
    t.observe(read("downloading","1","256000",["pause","cancel"]),s.snapshot);
    const stage=document.querySelector("#fixture-stage");stage.replaceChildren();window.transferRequests=[];
    const view=createPluginCenter({session:s,transferSession:t,onTransferReview:async p=>{window.transferRequests.push(p);}});
    stage.append(view.element);window.transferRead=(phase,rev,received,actions)=>{t.observe(read(phase,rev,received,actions),s.snapshot);view.refresh();};
  }""")
  assert page.get_by_role("progressbar").get_attribute("value")=="50"
  page.get_by_role("button",name="暂停下载",exact=True).click()
  assert page.evaluate("transferRequests.length")==1
  assert page.get_by_text("操作等待实际回执",exact=False).is_visible()
  assert page.get_by_role("button",name="继续下载",exact=True).count()==0
  page.evaluate("transferRead('paused','2','256000',['resume','cancel'])")
  page.get_by_role("button",name="继续下载",exact=True).click()
  assert page.evaluate("transferRequests.length")==2
  page.evaluate("transferRead('downloading','3','384000',['pause','cancel'])")
  assert page.get_by_role("progressbar").get_attribute("value")=="75"
  page.evaluate("transferRead('verifying','4','512000',[])")
  assert page.get_by_role("progressbar").get_attribute("value")=="100"
  assert page.get_by_text("验证签名和摘要",exact=True).is_visible()
  page.evaluate("transferRead('verified','5','512000',[])")
  assert page.get_by_text("下载并验证完成 · 未安装",exact=True).is_visible()
  checks+=1
  if a.manager_fixture:
   # Rust generates these test-only projections by actual signed Store /
   # LocalManager install, disable, remove. Replay the immutable test readbacks
   # through the real Web port; never issue another mutation from the browser.
   fixture=json.loads(a.manager_fixture.read_text())
   page.evaluate("""async(fixture)=>{
     const {createPluginCenter}=await import("../plugin-view.mjs");
     const {PluginLocalHostPort}=await import("../plugin-local-port.mjs");
     let step=0,current=fixture.initial,pending=false;
     const canonical=v=>Array.isArray(v)?v.map(canonical):v&&typeof v==="object"?
       Object.fromEntries(Object.keys(v).sort().map(k=>[k,canonical(v[k])])):v;
     const equal=(a,b)=>JSON.stringify(canonical(a))===JSON.stringify(canonical(b));
     const scope={owner:current.owner,session:current.session};
     const bridge={
       read:async(s)=>{if(!equal(s,scope))throw new Error("scope");return current;},
       review:async(s,p)=>{if(pending||!equal(s,scope)||!equal(p,fixture.steps[step].proposal))throw new Error("review");
         pending=true;return fixture.steps[step].review;},
       commit:async(s,id)=>{const exact=fixture.steps[step];if(!pending||!equal(s,scope)||id!==exact.review.requestId)throw new Error("commit");
         pending=false;step++;window.realFixtureStep=step;current=exact.result.projection;return exact.result;},
       retire:()=>{pending=false;}
     };
     window.realFixtureStep=0;
     const port=new PluginLocalHostPort(bridge,scope.owner,scope.session);
     const stage=document.querySelector("#fixture-stage");stage.replaceChildren();
     if(!await port.read())throw new Error("real fixture projection invalid");
     const view=createPluginCenter({session:port.presentation,onReview:p=>port.review(p)});
     stage.append(view.element);window.realFixturePort=port;
   }""",fixture)
   page.get_by_role("button",name="可发现",exact=True).click()
   page.get_by_role("button",name="安装",exact=True).click()
   page.get_by_role("button",name="交由宿主确认",exact=True).click()
   page.get_by_role("button",name="已安装",exact=True).click()
   page.get_by_text("已安装 · 尚无使用宿主",exact=True).wait_for()
   assert page.get_by_role("button",name="启用",exact=True).count()==0
   page.get_by_role("button",name="停用授权",exact=True).click()
   page.get_by_role("button",name="交由宿主确认",exact=True).click()
   page.get_by_text("已停用",exact=True).wait_for()
   page.get_by_role("button",name="移除扩展",exact=True).click()
   page.get_by_role("button",name="交由宿主确认",exact=True).click()
   page.get_by_text("尚未安装扩展",exact=True).wait_for()
   assert page.evaluate("realFixtureStep")==len(fixture["steps"])
   page.evaluate("realFixturePort.close()")
   checks+=1
  chrome.close()
 print(f"PASS: {checks} Chromium scenarios; all fixtures local/synthetic, no host execution")
if __name__=="__main__":main()
