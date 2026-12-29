import test from "node:test";
import assert from "node:assert/strict";
import { OFFLINE, normalizeProjection as normalize, availablePages, canReadRoutes,
  filterProxies, isNewerSnapshot, ProjectionSessionFence, formatBytes, usagePercent, statusText, rankTotal, rankingProgress } from "../model.mjs";
import { projection, stoppedProjection, id, rankingProjection } from "./fixtures.mjs";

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
 assert(isNewerSnapshot(a,OFFLINE));assert(!isNewerSnapshot(OFFLINE,normalize(p)));
});
test("nonready live-only capabilities cannot expose active navigation",()=>{
 const p=stoppedProjection();
 p.read_capabilities=["proxy_catalog","profiles","purpose_routes","traffic_totals","diagnostics"];
 p.profiles=[];p.diagnostics=[{kind:"cleanup",state:"unknown"}];
 const m=normalize(p);assert(m.connected);
 assert.deepEqual(m.capabilities,["profiles","diagnostics"]);
 assert.deepEqual(availablePages(m),["home","profiles","tools"]);
 assert(!canReadRoutes(m));assert.equal(m.traffic,null);
 const global=normalize(projection({global:true}));assert(!global.capabilities.includes("purpose_routes"));
});
test("explicit stopped-clean and contradictory cleanup diagnostic cannot both be true",()=>{
 for(const state of ["pending","failed","unknown","unavailable"]){
  const p=stoppedProjection({clean:true});p.read_capabilities=["diagnostics"];p.diagnostics=[{kind:"cleanup",state}];
  assert.equal(normalize(p),OFFLINE);
 }
 const p=stoppedProjection();p.read_capabilities=["diagnostics"];p.diagnostics=[{kind:"cleanup",state:"verified"}];
 assert.equal(normalize(p),OFFLINE);
 p.stopped_clean=true;assert(normalize(p).connected);
});
test("applied requires actual explicit target; unknown inheritance may remain unknown",()=>{
 const p=projection();p.routes[0].target=null;
 assert.equal(normalize(p),OFFLINE);
 p.routes[0].state="unknown";assert(normalize(p).connected);
});
test("stopped generation retirement persists through other nonready observations",()=>{
 const raw=projection(); const first=normalize(raw);
 const stopped=stoppedProjection({clean:true});stopped.host=raw.host;
 stopped.status.token={...raw.status.token,state_version:"6"};
 const revived=structuredClone(raw);revived.status.token.state_version="7";
 assert(!isNewerSnapshot(normalize(stopped),normalize(revived)));
 const fence=new ProjectionSessionFence(first.status.token.owner,first.host);
 assert(fence.project(raw).connected);assert(fence.project(stopped).connected);
 const unknown=structuredClone(stopped);unknown.stopped_clean=false;unknown.status.state="unknown";unknown.status.token.state_version="7";
 assert(fence.project(unknown).connected);
 revived.status.token.state_version="8";assert.equal(fence.project(revived),null);
 revived.status.token.generation="4";assert(fence.project(revived).connected);
});
test("session retains profile high-water across profile switches and rejects owner/host replacement",()=>{
 const raw=projection(),fence=new ProjectionSessionFence(raw.status.token.owner,raw.host);
 assert(fence.project(raw).connected);
 const b=structuredClone(raw);
 b.status.token={...raw.status.token,profile:{profile:id(3),revision:"1"},generation:"4",state_version:"6"};
 b.profiles=[{...raw.profiles[1],validation:"valid"}];assert(fence.project(b).connected);
 const old=structuredClone(raw);
 old.status.token={...raw.status.token,profile:{profile:id(2),revision:"8"},generation:"5",state_version:"7"};
 assert.equal(fence.project(old),null);
 const other=structuredClone(raw);other.status.token={...raw.status.token,generation:"6",state_version:"8",owner:id(77)};
 assert.equal(fence.project(other),null);
 const otherHost=projection({host:"linux_headless"});
 otherHost.status.token={...raw.status.token,generation:"6",state_version:"8"};
 assert.equal(fence.project(otherHost),null);
 old.status.token.profile.revision="9";assert(fence.project(old).connected);
});
test("offline closes the authenticated session rather than accepting old callbacks",()=>{
 const raw=projection(),fence=new ProjectionSessionFence(raw.status.token.owner,raw.host);
 assert(fence.project(raw).connected);
 assert.equal(fence.project({unexpected:"bad payload"}),OFFLINE);
 assert.equal(fence.project(raw),null);
 const newRaw=structuredClone(raw);newRaw.status.token.state_version="6";
 assert.equal(fence.project(newRaw),null);
 // Constructing a new fence requires a proven new adapter session; no wire reset.
 const fresh=new ProjectionSessionFence(newRaw.status.token.owner,newRaw.host);
 assert(fresh.project(newRaw).connected);assert.equal(fresh.close(),OFFLINE);
 assert.equal(fresh.project(newRaw),null);
});
test("profile revision fence is bounded without evicting old high-water",()=>{
 const raw=stoppedProjection(); const own=raw.status.token.owner;
 const fence=new ProjectionSessionFence(own,raw.host);
 for(let i=1;i<=256;i++){
  const version=String(i);
  raw.status.token={owner:own,profile:{profile:id(1000+i),revision:"1"},state_version:version,generation:version};
  assert(fence.project(raw).connected);
 }
 raw.status.token={owner:own,profile:{profile:id(1257),revision:"1"},state_version:"257",generation:"257"};
 assert.equal(fence.project(raw),null);
 raw.status.token={owner:own,profile:{profile:id(1001),revision:"2"},state_version:"258",generation:"258"};
 assert(fence.project(raw).connected); // rejected capacity did not mutate admitted fence
 raw.status.token={owner:own,profile:{profile:id(1001),revision:"1"},state_version:"259",generation:"259"};
 assert.equal(fence.project(raw),null);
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

test("rank card only contains authorized positive active observations, no default/zero data",()=>{
 assert.equal(normalize(projection()).ranking,null);
 assert.equal(normalize(rankingProjection({zero:true})).ranking,null);
 assert.equal(normalize(rankingProjection({unknown:true})).ranking,null);
 const raw=rankingProjection(),r=normalize(raw).ranking;
 assert.equal(r.applications.length,5);assert.equal(r.applications[2].name,null);
 assert.equal(r.complete,false);assert.equal(r.nodes.length,0);
 assert(Object.isFrozen(r.applications[0]));
 assert.equal(rankTotal(r.applications[0]),36893488147419103230n);
 assert.equal(rankingProgress(r.applications[0],r.applications[0]),1000);
 assert.equal(rankingProgress(r.applications[1],r.applications[0]),0);
 assert.equal(rankingProgress({upload:"5",download:"5"},{upload:"20",download:"20"}),250);
 assert.equal(rankingProgress({upload:"0",download:"0"},{upload:"0",download:"0"}),0);
 raw.read_capabilities=raw.read_capabilities.filter(c=>c!=="active_traffic_ranking");
 assert.equal(normalize(raw),OFFLINE);
});
test("rank input rejects history, raw fields, unsafe names, invalid numbers, duplicates, unranked or excess rows",()=>{
 const bad=[
  p=>p.traffic_ranking.scope="session",
  p=>p.traffic_ranking.applications[0].raw_host="sensitive.invalid",
  p=>p.traffic_ranking.applications[0].name="http://private.invalid",
  p=>p.traffic_ranking.applications[0].name="a@example.invalid",
  p=>p.traffic_ranking.applications[0].name="127.0.0.1",
  p=>p.traffic_ranking.applications[0].name="2001:db8::1",
  p=>p.traffic_ranking.applications[0].name="private?token=123",
  p=>p.traffic_ranking.applications[0].name="bare/bad",
  p=>p.traffic_ranking.applications[0].name="Bearer SYNTHETIC",
  p=>p.traffic_ranking.applications[0].name="a".repeat(129),
  p=>p.traffic_ranking.applications[0].name="🤖".repeat(65),
  p=>p.traffic_ranking.applications[0].upload="18446744073709551616",
  p=>p.traffic_ranking.applications[0].upload=-1,
  p=>p.traffic_ranking.applications[0].download="00",
  p=>p.traffic_ranking.applications[0].name=null,
  p=>p.traffic_ranking.applications.reverse(),
  p=>p.traffic_ranking.applications=Array.from({length:21},(_,i)=>({name:"合成 "+i,upload:"1",download:"0"})),
 ];
 for(const invalid of bad){const raw=rankingProjection();invalid(raw);assert.equal(normalize(raw),OFFLINE);}
});
test("rank hides unavailable, pending, stopped or new-scope data and rejects old callbacks",()=>{
 const raw=rankingProjection(),fence=new ProjectionSessionFence(raw.status.token.owner,raw.host);
 assert(fence.project(raw).ranking);
 const next=rankingProjection({unknown:true});next.status.token.state_version="6";
 assert.equal(fence.project(next).ranking,null);
 assert.equal(fence.project(raw),null);
 const switched=rankingProjection({unknown:true});switched.status.token.generation="4";switched.status.token.state_version="7";
 assert.equal(fence.project(switched).ranking,null);
 const pending=rankingProjection();pending.status.write_pending=true;assert.equal(normalize(pending),OFFLINE);
 delete pending.traffic_ranking;assert(!normalize(pending).capabilities.includes("active_traffic_ranking"));
 const unverified=rankingProjection();unverified.access="unknown";assert.equal(normalize(unverified),OFFLINE);
 delete unverified.traffic_ranking;assert(!normalize(unverified).capabilities.includes("active_traffic_ranking"));
 const stop=stoppedProjection();stop.read_capabilities=["active_traffic_ranking"];
 assert.equal(normalize(stop).ranking,null);assert(!normalize(stop).capabilities.includes("active_traffic_ranking"));
 stop.traffic_ranking=raw.traffic_ranking;assert.equal(normalize(stop),OFFLINE);
 assert.equal(fence.project(null),OFFLINE);assert.equal(fence.project(switched),null);
});
