import test from "node:test";
import assert from "node:assert/strict";
import { OFFLINE, normalizeProjection as normalize, availablePages, canReadRoutes,
  filterProxies, isNewerSnapshot, formatBytes, usagePercent, statusText } from "../model.mjs";
import { projection, stoppedProjection, id } from "./fixtures.mjs";

test("no adapter is unknown, not stopped/connected/zero, only home",()=>{
 assert.deepEqual(availablePages(OFFLINE),["home"]);
 assert.equal(statusText(OFFLINE).label,"无法确认状态");assert.equal(formatBytes(null),"—");
 assert.equal(canReadRoutes(OFFLINE),false);
});
test("real-shaped combined projection uses authorized read capabilities and no write abilities",()=>{
 const s=normalize(projection());
 assert.equal(s.connected,true);assert.deepEqual(availablePages(s),["home","proxies","profiles","tools"]);
 assert.equal(canReadRoutes(s),true);assert.equal(s.status.capabilities,undefined);
 assert.equal(s.profiles.active,id(2));assert.equal(s.traffic.upload,"0");
 assert(Object.isFrozen(s.proxies.rows[0]));
});
test("stopped core without proof of cleanup is not stopped-clean",()=>{
 assert.equal(statusText(normalize(stoppedProjection())).label,"核心已停止");
 assert.equal(statusText(normalize(stoppedProjection({clean:true}))).label,"已停止");
});
test("ready core without verified attachment is neutral",()=>{
 const p=projection();p.access="unknown";
 assert.equal(statusText(normalize(p)).label,"核心就绪");assert.equal(statusText(normalize(p)).tone,"neutral");
});
test("global hides purpose and headless has no system proxy menu",()=>{
 const m=normalize(projection({host:"linux_headless",global:true}));
 assert.equal(m.connected,true);assert.equal(canReadRoutes(m),false);
 assert(!m.diagnostics.some(x=>x.kind==="system_proxy"));
});
test("module and desktop capabilities are distinct",()=>{
 const m=normalize(projection({host:"android_module"}));
 assert(m.diagnostics.some(x=>x.kind==="module"));assert(!m.diagnostics.some(x=>x.kind==="system_proxy"));
});
test("null catalog is an unknown empty state and permitted read nav remains",()=>{
 const p=projection();p.proxies=null;p.profiles=null;p.routes=null;p.diagnostics=null;p.traffic=null;
 const m=normalize(p);assert(m.connected);assert.equal(m.proxies,null);assert.equal(m.traffic,null);
 assert.deepEqual(availablePages(m),["home","proxies","profiles","tools"]);
});
test("only actual region categories and combined filters",()=>{
 const p=projection();p.proxies.regions.push({id:"CA",label:"加拿大"});
 const m=normalize(p);assert.equal(m.proxies.regions.length,4);
 assert.equal(filterProxies(m,"JP","VLESS").length,2);assert.equal(filterProxies(m,"HK","日本").length,0);
 assert.equal(filterProxies(m,"all","").length,20);
});
test("unknown/error latency absent, valid numeric only",()=>{
 const m=normalize(projection());assert.equal(m.proxies.rows[0].latency,null);
 assert.equal(m.proxies.rows[1].latency.ms,71);
 const p=projection();p.proxies.rows[0].latency={ms:65535,kind:"entrance"};assert.equal(normalize(p),OFFLINE);
});
test("4096 limit actual model and search",()=>{
 const m=normalize(projection({count:4096}));assert(m.connected);
 assert.equal(m.proxies.rows.length,4096);assert.equal(filterProxies(m,"HK","").length,1024);
 assert.equal(normalize(projection({count:4097})),OFFLINE);
});
test("canonical u64 quantities and actual zero",()=>{
 assert.equal(formatBytes("0"),"0 B");assert.equal(formatBytes("1024"),"1.0 KiB");
 assert.equal(formatBytes("18446744073709551615"),"16.0 EiB");
 assert.deepEqual(usagePercent({used:"12",total:"10"}),{label:"120%",bar:100});
});
test("owner/generation/profile state high-water and explicit reset",()=>{
 const p=projection(),a=normalize(p);
 p.status.token.state_version="6";assert(isNewerSnapshot(a,normalize(p)));
 p.status.token.state_version="4";assert(!isNewerSnapshot(a,normalize(p)));
 p.status.token.state_version="6";p.status.token.generation="2";assert(!isNewerSnapshot(a,normalize(p)));
 p.status.token.generation="3";p.status.token.profile.revision="10";assert(!isNewerSnapshot(a,normalize(p)));
 p.status.token.generation="4";assert(isNewerSnapshot(a,normalize(p)));
 p.status.token.owner=id(33);assert(!isNewerSnapshot(a,normalize(p)));
 assert(isNewerSnapshot(a,OFFLINE));assert(isNewerSnapshot(OFFLINE,normalize(p)));
});
const invalids=[
 ["unknown schema",p=>p.version=2],
 ["unknown sensitive field",p=>p.raw_url="https://example.invalid"],
 ["unknown capabilities",p=>p.read_capabilities.push("exec")],
 ["duplicate capability",p=>p.read_capabilities.push("profiles")],
 ["catalog without read capability",p=>p.read_capabilities=p.read_capabilities.filter(x=>x!=="proxy_catalog")],
 ["traffic without read capability",p=>p.read_capabilities=p.read_capabilities.filter(x=>x!=="traffic_totals")],
 ["mode from nonready",p=>p.status.state="starting"],
 ["ready without profile",p=>p.status.token.profile=null],
 ["ready with generation zero",p=>p.status.token.generation="0"],
 ["cleanup claimed while ready",p=>p.stopped_clean=true],
 ["invalid/zero owner",p=>p.status.token.owner="0".repeat(32)],
 ["invalid counter leading zero",p=>p.status.token.state_version="05"],
 ["invalid counter overflow",p=>p.status.token.state_version="18446744073709551616"],
 ["numeric unsafe token",p=>p.status.token.state_version=6],
 ["invalid selected node id",p=>p.proxies.selected_id=id(99999)],
 ["duplicate node ids",p=>p.proxies.rows[1].id=p.proxies.rows[0].id],
 ["invalid region",p=>p.proxies.rows[0].region_ids=["DE"]],
 ["duplicate regions",p=>p.proxies.regions.push(p.proxies.regions[0])],
 ["credential URL",p=>p.proxies.rows[0].name="https://example.invalid/?token=secret"],
 ["hidden directional controls",p=>p.proxies.rows[0].name="node\u202e"],
 ["unsupported group latency",p=>p.proxies.rows[1].kind="group"],
 ["invalid usage total",p=>p.profiles[0].usage.total="0"],
 ["invalid active profile",p=>p.profiles[0].validation="pending"],
 ["global supplied applied route",p=>p.status.mode="global"],
 ["desktop capability in module",p=>p.host="android_module"],
 ["raw diagnostic text",p=>p.diagnostics[0].raw="sensitive"],
];
for(const [name,mutate] of invalids)test("reject "+name,()=>{
 const p=projection();mutate(p);assert.equal(normalize(p),OFFLINE);
});
