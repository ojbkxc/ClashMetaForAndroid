const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const vm = require("node:vm");

// Production shared desktop/Web IIFE, synthetic DOM and deferred API only.
class El {
  constructor() {
    this.children=[]; this.value=""; this.hidden=false; this.dataset={};
    this.classList={toggle(){},add(){},remove(){}};
  }
  set innerHTML(v){this.children=[]; this._html=v;}
  get innerHTML(){return this._html||"";}
  set textContent(v){this.children=[];this._text=String(v??"");}
  get textContent(){return this._text||"";}
  append(...xs){this.children.push(...xs);}
  setAttribute(){} removeAttribute(){} addEventListener(){} querySelector(){return null;}
}

function harness() {
  const elements=new Map(), requests=[];
  const get=id=>{if(!elements.has(id))elements.set(id,new El());return elements.get(id);};
  const context=vm.createContext({
    window:{__LXSEEK_TOKEN__:"fixture-only"},
    document:{getElementById:get,createElement:()=>new El(),querySelectorAll:()=>[],documentElement:new El()},
    console, setTimeout:()=>0, clearTimeout(){}, setInterval(){throw Error("no timer in test");},
    fetch(url,opts){return new Promise(resolve=>requests.push({
      url, method:opts.method||"GET", headers:opts.headers,
      resolve(body,status=200){resolve({ok:status===200,status,json:async()=>body});}
    }));}
  });
  const src=fs.readFileSync(path.join(__dirname,"desktop.js"),"utf8");
  const marker="  pollTelemetry();\n  refreshProfiles();\n  setInterval(";
  const i=src.lastIndexOf(marker);
  assert.ok(i>0,"production bootstrap");
  vm.runInContext(src.slice(0,i)+"  globalThis.__test={renderState,switchTab};\n})();",context);
  return { ...context.__test,get,
    pending:()=>requests.length,
    take(url){const r=requests.shift();assert.equal(r?.url,url);assert.equal(r.method,"GET");
      assert.equal(r.headers["X-Lxseek-Token"],"fixture-only");return r;},
    rows:()=>get("dns-tbody").children,
    status:()=>get("dns-status").textContent,
  };
}

const state=(id="a",running=true)=>({
  app_version:"fixture",os:"linux",arch:"x86_64",
  core:{running,pid:running?(id==="a"?101:202):null,controller_port:running?9000:null,
    core_version:"fixture",active_profile_name:id,logs:[],phase:running?"control-verified":"stopped"},
  settings:{mode:"rule"},active_profile:{id,name:id},connections_count:running?1:null,traffic:null
});
const receipt=entries=>({entries,limit:256,may_have_more:false});

test("DNS opens without background read; authenticated search shows true cache including zero TTL",async()=>{
  const h=harness();
  h.renderState(state());h.switchTab("dns");
  assert.equal(h.pending(),0);
  assert.equal(h.get("btn-read-dns").disabled,false);
  h.get("dns-search").value="fixture / test";
  const p=h.get("btn-read-dns").onclick();
  assert.equal(h.get("btn-read-dns").disabled,true);
  h.get("btn-read-dns").onclick();
  assert.equal(h.pending(),1);
  h.take("/api/dns-cache?limit=256&search=fixture%20%2F%20test").resolve(receipt([
    {name:"example.invalid",ips:["192.0.2.1","2001:db8::1"],ttl:7},
    {name:"negative.invalid",ips:[],ttl:0}
  ]));
  await p;
  assert.equal(h.rows().length,2);
  assert.equal(h.rows()[0].children[1].textContent,"192.0.2.1 · 2001:db8::1");
  assert.equal(h.rows()[1].children[1].textContent,"暂无地址");
  assert.equal(h.rows()[1].children[2].textContent,"0");
  assert.equal(h.get("dns-table-wrap").hidden,false);
  h.renderState(state());
  assert.equal(h.rows().length,2);
  assert.equal(h.pending(),0);
});

test("true empty and unavailable are different; no stale rows on error",async()=>{
  const h=harness();h.renderState(state());h.switchTab("dns");
  let p=h.get("btn-read-dns").onclick();
  h.take("/api/dns-cache?limit=256").resolve(receipt([]));await p;
  assert.equal(h.status(),"当前缓存为空。");
  assert.equal(h.get("dns-table-wrap").hidden,true);
  p=h.get("btn-read-dns").onclick();
  h.take("/api/dns-cache?limit=256").resolve({ok:false},502);await p;
  assert.equal(h.status(),"DNS 缓存暂不可用，请稍后重试。");
  assert.equal(h.rows().length,0);
});

test("late cache replies are retired across profile switch, stop and page exit",async()=>{
  for (const retire of [h=>h.renderState(state("b")),h=>h.renderState(state("a",false)),h=>h.switchTab("overview")]) {
    const h=harness();h.renderState(state());h.switchTab("dns");
    const p=h.get("btn-read-dns").onclick(),q=h.take("/api/dns-cache?limit=256");
    retire(h);
    q.resolve(receipt([{name:"old.invalid",ips:["192.0.2.2"],ttl:3}]));
    await p;
    assert.equal(h.rows().length,0);
    assert.equal(h.get("dns-table-wrap").hidden,true);
    assert.equal(h.pending(),0);
  }
  const h=harness();
  h.renderState(state("a",false));h.switchTab("dns");
  await h.get("btn-read-dns").onclick();
  assert.equal(h.pending(),0);
  assert.equal(h.get("btn-read-dns").disabled,true);
});
