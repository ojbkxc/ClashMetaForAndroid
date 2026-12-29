// Cross-language compatibility test: reads fresh output of Rust serialize_synthetic,
// not copied or manually mocked wire JSON. The WebUI is the actual sibling model.
import {readFileSync} from "node:fs";
import assert from "node:assert/strict";
import test from "node:test";
import {normalizeProjection,OFFLINE,availablePages,canReadRoutes,filterProxies,
        statusText,formatBytes,usagePercent,isNewerSnapshot,rankTotal,rankingProgress} from "../../web-ui/model.mjs";

const path=process.argv[2] || process.env.RUST_PROJECTION_GOLDEN;
assert(path,"Provide freshly generated Rust fixture JSON path");
const bundle=JSON.parse(readFileSync(path,"utf8"));
assert.equal(bundle.synthetic,true);
assert.equal(bundle.frames.length,9);
const frames=new Map(bundle.frames.map(x=>[x.name,x.projection]));
const read=name=>{
  const raw=frames.get(name);
  assert(raw,name);
  const decoded=normalizeProjection(raw);
  assert.notEqual(decoded,OFFLINE,name);
  assert.equal(decoded.connected,true,name);
  assert.deepEqual(raw.status.capabilities,[],name);
  return{raw,decoded};
};

test("Rust complete desktop projection accepted by current WebUI, no write affordance",()=>{
  const {raw,decoded:m}=read("desktop");
  assert.deepEqual(availablePages(m),["home","proxies","profiles","tools"]);
  assert(canReadRoutes(m));
  assert.equal(m.status.token.state_version,"5");
  assert.equal(m.status.token.profile.revision,"9");
  assert.equal(m.profiles.active,raw.status.token.profile.profile);
  assert.equal(m.proxies.selected,raw.proxies.selected_id);
  assert.equal(m.proxies.rows[0].latency,null);
  assert.deepEqual(m.proxies.rows[2].latency,{ms:65534,kind:"website"});
  assert.equal(m.traffic.upload,"0");
  assert.equal(formatBytes(m.traffic.download),"16.0 EiB");
  assert.deepEqual(usagePercent(m.profiles.rows[0].usage),{label:"100%",bar:100});
  assert.equal(m.routes[0].state,"applied");
  assert.equal(m.routes[1].target,null);
  assert.equal(statusText(m).tone,"positive");
  assert(m.diagnostics.some(x=>x.kind==="system_proxy"));
  assert(!m.diagnostics.some(x=>x.kind==="module"));
  assert(!Object.hasOwn(raw,"grant") && !Object.hasOwn(raw,"actor"));
  assert(!Object.hasOwn(raw.profiles[0],"revision"));
});
test("actual Rust 4096-row projection accepted and combined filter uses declared regions",()=>{
  const {decoded:m}=read("large");
  assert.equal(m.proxies.rows.length,4096);
  assert.equal(filterProxies(m,"US","").length,1365);
  assert.equal(filterProxies(m,"JP","VLESS").length,1365);
  assert.equal(filterProxies(m,"HK","VLESS").length,0);
});
test("module-only and headless-global capabilities hide unrelated menus",()=>{
  const {decoded:module}=read("module"), {raw,decoded:headless}=read("headless_global");
  assert(module.diagnostics.some(x=>x.kind==="module"));
  assert(!module.diagnostics.some(x=>x.kind==="system_proxy"));
  assert(!headless.diagnostics.some(x=>["module","system_proxy"].includes(x.kind)));
  assert.equal(headless.status.mode,"global");assert(!canReadRoutes(headless));
  assert(!raw.read_capabilities.includes("purpose_routes"));
  assert.equal(headless.routes,null);
  assert.equal(statusText(headless).tone,"neutral");
});
test("actual Unknown projection gives no telemetry, proxy menu or fake cleanup",()=>{
  const{raw,decoded:m}=read("unknown");
  assert.equal(statusText(m).label,"无法确认状态");
  assert(!Object.hasOwn(raw,"traffic"));assert(!Object.hasOwn(raw,"proxies"));
  assert.equal(m.traffic,null);
  assert(!availablePages(m).includes("proxies"));assert(!canReadRoutes(m));
  assert(!m.stoppedClean);
});
test("core-stopped and verified-clean remain distinct across real Rust serialization",()=>{
  const a=read("stopped_unclean").decoded,b=read("stopped_clean").decoded;
  assert.equal(statusText(a).label,"核心已停止");
  assert.equal(a.profiles.active,null);
  assert.equal(a.profiles.rows[0].validation,"valid");
  assert.equal(statusText(b).label,"已停止");
  assert.equal(b.diagnostics.find(x=>x.kind==="cleanup").state,"verified");
});
test("Rust u64 maxima use canonical decimal strings through actual browser model",()=>{
  const{decoded:m}=read("max_token");
  assert.equal(m.status.token.generation,"18446744073709551615");
  assert.equal(m.status.token.state_version,"18446744073709551615");
  assert.equal(m.status.token.profile.revision,"18446744073709551615");
  assert.equal(m.traffic,null);
});
test("actual stopped and prior ready projections cannot update in reverse",()=>{
  const a=read("desktop").decoded,b=read("stopped_clean").decoded;
  // Different platform host may be an additional rejection in the strengthened
  // model; reverse state version is always rejected regardless.
  assert(!isNewerSnapshot(b,a));
});

test("real Rust active ranking preserves both u64 values, orders by exact sum and excludes zeros",()=>{
  const {raw,decoded:m}=read("active_rank"),r=m.ranking;
  assert.equal(raw.traffic_ranking.scope,"active");assert.equal(r.complete,false);
  assert(!Object.hasOwn(raw.traffic_ranking,"source"));
  assert.equal(r.applications.length,4);
  assert.equal(r.applications[0].name,"合成应用 B");
  assert.equal(rankTotal(r.applications[0]),18446744073709551616n);
  assert.equal(r.applications[2].name,null);
  assert.equal(r.nodes[0].name,null);
  assert.equal(rankingProgress(r.applications[0],r.applications[0]),1000);
  assert.equal(rankingProgress(r.applications[2],r.applications[0]),0);
  assert.equal(read("desktop").decoded.ranking,null);
});
