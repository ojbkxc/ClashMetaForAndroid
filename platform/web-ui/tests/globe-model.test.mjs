import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
import {REGION_CODES,REGION_PAIR_COUNT,LAND_PAIR_COUNT,PACKED_LE_I16} from "../globe-atlas.mjs";
import {atlasCodes,atlasCoordinate,buildGlobeScene,writeParticlePositions,globePresentation,
    AggregateTrafficPulse,MAX_MARKERS,MAX_ARCS,MAX_PARTICLES,MIN_SEPARATION,MAX_SAMPLE_GAP_MS,
    PULSE_MS,FRAME_MS} from "../globe-model.mjs";
import {normalizeProjection,OFFLINE,ProjectionSessionFence} from "../model.mjs";
import {projection,id,stoppedProjection} from "./fixtures.mjs";

const currentModel=raw=>globePresentation(normalizeProjection(raw));
test("all 1986 signed hundredths exactly match the canonical Android generated atlas",()=>{
 const kotlin=readFileSync(new URL("../../../design/src/main/java/com/github/kr328/clash/design/model/HomeGlobeAtlas.kt",import.meta.url),"utf8");
 const values=name=>kotlin.match(new RegExp(name+"\\s*=\\s*shortArrayOf\\(([^)]*)\\)"))[1]
   .split(",").filter(s=>s.trim()).map(Number);
 const all=[...values("regionLatLon"),...values("landLatLon")];
 const bytes=Buffer.from(PACKED_LE_I16,"base64");
 assert.equal(bytes.length,all.length*2);
 assert.equal(all.length,1986);
 assert.deepEqual(all.map((_,i)=>bytes.readInt16LE(i*2)),all);
 assert.equal(kotlin.match(/REGION_CODES\s*=\s*"([A-Z]+)"/)[1],REGION_CODES);
 assert.equal(REGION_PAIR_COUNT,249);assert.equal(LAND_PAIR_COUNT,744);
 assert.equal(atlasCodes().length,249);assert.equal(new Set(atlasCodes()).size,249);
 for(const [i,code] of atlasCodes().entries())
   assert.deepEqual(atlasCoordinate(code),[all[i*2]/100,all[i*2+1]/100]);
 assert.equal(atlasCoordinate("ZZ"),null);assert.equal(atlasCoordinate("US-HI"),null);
});
function validateScene(scene,expected){
 assert(scene.markers.length<=MAX_MARKERS);
 assert(scene.arcCount<=MAX_ARCS);assert(scene.particleCount<=MAX_PARTICLES);
 assert.equal(scene.arcSegments.length,scene.arcCount*12*4);
 assert.equal(scene.arcPoints.length,scene.arcCount*13*2);
 assert.deepEqual(scene.markers.flatMap(m=>m.regionIds).sort(),[...expected].sort());
 assert(scene.markers.every(m=>Math.hypot(m.x,m.y)<=1+1e-6));
 assert(scene.markers.every(m=>m.isRear?Math.abs(Math.hypot(m.x,m.y)-.93)<1e-6:true));
 for(let i=0;i<scene.markers.length;i++)for(let j=i+1;j<scene.markers.length;j++){
   const a=scene.markers[i],b=scene.markers[j];
   assert(Math.hypot(a.x-b.x,a.y-b.y)>=MIN_SEPARATION-1e-5);
 }
 for(const a of [scene.landPoints,scene.gridSegments,scene.arcSegments]){
   assert(a.every(Number.isFinite));
   for(let i=0;i<a.length;i+=2)assert(Math.hypot(a[i],a[i+1])<=1+1e-6);
 }
}
test("exhaustive 249 centers with all 249 known regions preserve markers, bounds, separation",()=>{
 const all=atlasCodes();
 for(const center of all){
  const scene=buildGlobeScene(center,all);
  validateScene(scene,all);
  assert.equal(scene.centerRegion,center);assert.deepEqual(scene.center,atlasCoordinate(center));
  const current=scene.markers.filter(m=>m.isCurrent);
  assert.equal(current.length,1);assert.equal(current[0].x,0);assert.equal(current[0].y,0);
  assert.equal(current[0].isRear,false);assert.equal(current[0].regionIds[0],center);
 }
});
test("neutral empty/unknown, close HK/MO/TW and rear hemisphere styles are deterministic",()=>{
 const neutral=buildGlobeScene("US",[]);validateScene(neutral,[]);
 assert.equal(neutral.centerRegion,null);assert.equal(neutral.arcCount,0);
 assert.deepEqual(neutral.center,[20,0]);assert(neutral.landPoints.length>0);
 const ids=["HK","MO","TW","JP","US","GB"];
 const a=buildGlobeScene("HK",[...ids,"HK","ZZ","unknown"]);
 const b=buildGlobeScene("HK",[...ids].reverse());
 validateScene(a,ids);assert.deepEqual(a,b);
 assert(a.markers.some(m=>m.isRear));
 const front=buildGlobeScene("HK",ids,false);
 assert(front.markers.every(m=>!m.isRear));
 assert(front.markers.length<a.markers.length);
 const unselected=buildGlobeScene("ZZ",ids);validateScene(unselected,ids);
 assert.equal(unselected.arcCount,0);assert(!unselected.markers.some(m=>m.isCurrent));
 const one=buildGlobeScene("HK",["HK"]);assert.equal(one.arcCount,0);
});
test("particle writes stay bounded and leave cached scene arrays unchanged over 10k phases",()=>{
 const scene=buildGlobeScene("JP",atlasCodes()),original=scene.arcPoints.slice();
 const b=new Float32Array(MAX_PARTICLES*2);
 for(let i=0;i<10_000;i++){
   assert.equal(writeParticlePositions(scene,i/123,b),scene.particleCount);
   for(let j=0;j<scene.particleCount*2;j+=2)assert(Math.hypot(b[j],b[j+1])<=1);
 }
 assert.deepEqual(scene.arcPoints,original);
 assert.equal(writeParticlePositions(scene,NaN,b),scene.particleCount);
 assert.throws(()=>writeParticlePositions(scene,0,new Float32Array(0)),RangeError);
 assert.equal(writeParticlePositions(buildGlobeScene(null,[]),0,new Float32Array(0)),0);
});
test("only actual normalized visible-leaf regions and selected ID become highlights",()=>{
 const p=projection(),m=currentModel(p);
 assert.equal(m.current,"US");assert.deepEqual(m.regionIds,["HK","JP","TW","US"]);
 assert.deepEqual(m.counters,[0n,123456789n]);assert.equal(m.stateVersion,5n);
 // Country labels and node names never infer a marker.
 p.proxies.regions.push({id:"CA",label:"Canada"});
 assert(!currentModel(p).regionIds.includes("CA"));
 p.proxies.rows[2].name="Japan node despite real US region";
 assert.equal(currentModel(p).current,"US");
 // No synthetic fallback if current known label isn't in the authoritative set.
 p.proxies.regions.push({id:"ZZ",label:"美国"});
 p.proxies.rows[2].region_ids=["ZZ"];
 assert.equal(currentModel(p).current,null);assert(!currentModel(p).regionIds.includes("ZZ"));
});
test("ambiguous, groups, pending, unknown access/mode or OFFLINE never highlight",()=>{
 for(const mutate of [
   p=>p.proxies.rows[2].region_ids=["US","HK"],
   p=>{p.proxies.rows[2].kind="group";p.proxies.rows[2].latency=null;p.proxies.rows[2].protocol=null;p.proxies.rows[2].region_ids=[]},
   p=>p.status.write_pending=true,
   p=>p.access="unknown",
   p=>{p.status.mode=null;p.status.capabilities=[];delete p.routes},
   p=>p.proxies.selected_id=null,
   p=>{p.proxies.selected_id=id(9999)},
 ]){
   const p=projection();mutate(p);const m=currentModel(p);
   assert.equal(m.current,null);assert.equal(m.scope,null);assert.equal(m.counters,null);
 }
 assert.deepEqual(globePresentation(OFFLINE).regionIds,[]);
 assert.deepEqual(globePresentation(normalizeProjection(stoppedProjection())).regionIds,[]);
});
test("strict ambiguity does not count any of that leaf's possible regions",()=>{
 const p=projection({count:3});
 p.proxies.rows[0].region_ids=["HK","JP"];
 const state=currentModel(p);
 assert.deepEqual(state.regionIds,["JP","US"]);assert.equal(state.current,"US");
 // A named group has no geographic region; even an unverified pseudo-model
 // cannot promote a group into a leaf.
 p.proxies.rows[2].kind="group";p.proxies.rows[2].protocol=null;
 p.proxies.rows[2].latency=null;p.proxies.rows[2].region_ids=[];
 assert.equal(currentModel(p).current,null);
});
test("positive adjacent real aggregate deltas only from admitted same-scope snapshots",()=>{
 const p=projection();
 const fence=new ProjectionSessionFence(p.status.token.owner,p.host);
 const gate=new AggregateTrafficPulse();
 const next=(version,up,down,time)=>{
   p.status.token.state_version=String(version);p.traffic={upload:String(up),download:String(down)};
   const m=fence.project(p);assert(m?.connected);
   return gate.observe(globePresentation(m),time);
 };
 assert.equal(next(5,0,0,0),false);
 assert.equal(next(6,0,0,100),false);
 assert.equal(next(7,1,0,150),true);
 assert.equal(next(8,1,2,200),true);
 assert.equal(next(9,0,3,250),false);
 assert.equal(next(10,1,3,300),true);
 assert.equal(next(11,2,3,300+MAX_SAMPLE_GAP_MS+1),false);
 assert.equal(next(12,2,4,300+MAX_SAMPLE_GAP_MS+2),true);
 gate.clear();assert.equal(next(13,3,4,300+MAX_SAMPLE_GAP_MS+3),false);
});
test("scope identity includes owner/profile/revision/generation, mode, selected leaf and catalog",()=>{
 const original=projection();
 const base=currentModel(original);
 for(const mutate of [
   p=>p.status.token.owner=id(97),
   p=>{p.status.token.profile={profile:id(3),revision:"10"};p.profiles[0].id=id(3);p.profiles[1].id=id(4)},
   p=>p.status.token.profile.revision="10",
   p=>p.status.token.generation="4",
   p=>{p.status.mode="global";delete p.routes},
   p=>p.proxies.selected_id=p.proxies.rows[6].id, // same US region but different real leaf
   p=>{p.proxies.rows=p.proxies.rows.filter(r=>!r.region_ids.includes("HK"))},
 ]){
   const raw=projection();mutate(raw);raw.traffic.upload="1";raw.status.token.state_version="6";
   const next=currentModel(raw);
   assert(next.scope);assert.notEqual(base.scope,next.scope);
   const gate=new AggregateTrafficPulse();assert(!gate.observe(base,10));assert(!gate.observe(next,20));
 }
});
test("stale version/time and missing samples break adjacency without resurrecting old baseline",()=>{
 const state=(n,up,down)=>({scope:"same",stateVersion:BigInt(n),counters:[BigInt(up),BigInt(down)]});
 const g=new AggregateTrafficPulse();
 assert(!g.observe(state(5,0,0),100));
 assert(g.observe(state(6,1,0),110));
 assert(!g.observe(state(5,0,0),120));
 assert(!g.observe(state(6,1,0),130));
 assert(!g.observe(state(7,2,0),140));
 assert(g.observe(state(8,3,0),150));
 assert(!g.observe(state(9,4,0),140)); // clock regression: no new baseline
 assert(!g.observe(state(10,5,0),149));
 assert(!g.observe(state(11,6,0),160));
 assert(g.observe(state(12,7,0),170));
 assert(!g.observe({scope:"same",stateVersion:13n,counters:null},180));
 assert(!g.observe(state(14,8,0),190));
 assert(g.observe(state(15,9,0),200));
 assert(!g.observe(state(16,18446744073709551616n,0),210));
 assert(!g.observe(state(17,18446744073709551614n,0),220));
 assert(g.observe(state(18,18446744073709551615n,0),230));
 assert(PULSE_MS<=1000);assert(FRAME_MS>=40);
});
