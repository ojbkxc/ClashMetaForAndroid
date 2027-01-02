import test from "node:test";
import assert from "node:assert/strict";
import {projectInventory,pluginStatus,PluginPageSession,PERMISSION_TEXT} from "../plugin-model.mjs";
const id="blueplanet.ranking", owner="owner_1",session="session_1";
const p1={kind:"core_wasm",abi:"core1_v1",version:"1.0.0",pack_sha:"a".repeat(64),manifest_sha:"b".repeat(64),
 signer_id:"reviewed_test_key",capabilities:["rank_hint"],required_capabilities:["rank_hint"],optional_capabilities:[],bytes:"512"};
const p2={...p1,version:"1.1.0",pack_sha:"c".repeat(64),manifest_sha:"d".repeat(64),
 capabilities:["rank_hint","read_reviewed_status"],required_capabilities:["rank_hint","read_reviewed_status"]};
const off={schema:1,owner,session,revision:"0",inventory:{revision:"0",digest:"0".repeat(64)},capability:"hidden",rows:[]};
function data(rows,revision="1",capability="manage"){
 return {schema:1,owner,session,revision,inventory:{revision,digest:typeof revision==="string" ? revision.padStart(64,"0") : "0".repeat(64)},capability,rows};
}
function available(packageRef=p1){return {id,kind:"core_wasm",catalog:{offer:"install",package:packageRef},
 installed:null,activation:null,management_only:false,actions:["install"]};}
function installed(packageRef=p1,state="installed",activation="inactive",actions=["enable","remove"],catalog=null){
 return {id,kind:"core_wasm",catalog,installed:{state,package:packageRef},
 activation:{state:activation,pack_sha:packageRef.pack_sha,manifest_sha:packageRef.manifest_sha},management_only:false,actions};
}
function ready(raw=data([available()])){
 const s=new PluginPageSession(owner,session);assert.equal(s.observe(raw),true);return s;
}
function receipt(request,outcome="applied"){return {owner,session,requestId:request.requestId,outcome};}
test("default hidden/unknown and unsupported cannot create actions or fake install",()=>{
 assert.equal(projectInventory(null).visible,false);
 assert.equal(projectInventory(off).visible,false);
 const p=new PluginPageSession(owner,session);
 assert.equal(p.snapshot.visible,false);assert.equal(p.review(id,"install"),null);
 assert.equal(p.observe(off),false);assert.equal(p.observe(data([available()])),false);
});
test("verified empty, read-only inventory differs from unknown",()=>{
 const empty=projectInventory(data([],"1","read_only"));assert.equal(empty.visible,true);assert.equal(empty.manageable,false);
 assert.deepEqual(empty.rows,[]);
 const a=available();a.actions=[];
 const s=ready(data([a],"1","read_only"));assert.equal(pluginStatus(s.snapshot.rows[0]),"available");assert.equal(s.review(id,"install"),null);
 assert.equal(projectInventory(data([available()],"1","read_only")).visible,false);
});
test("strict useful bounds, unique plugin ids and finite capabilities",()=>{
 for(const mutate of [
  r=>r.id="../escape",r=>r.id="a".repeat(65),
  r=>r.catalog.package.capabilities=["shell"], r=>r.catalog.package.capabilities=["rank_hint","rank_hint"],
  r=>r.catalog.package.pack_sha="x".repeat(64),r=>r.catalog.package.bytes="134217729",
  r=>r.catalog.package.bytes="01",r=>r.catalog.package.version="1.0.0-beta",
  r=>r.catalog.package.signer_id="https://host",r=>r.html="<img>",
  r=>r.actions=["enable"],r=>r.actions=["install","install"],
 ]){
  const r=structuredClone(available());mutate(r);assert.equal(projectInventory(data([r])).visible,false);
 }
 assert.equal(projectInventory(data([available(),available()])).visible,false);
 assert.equal(projectInventory(data(Array.from({length:129},(_,i)=>({...available(),id:"x-"+i})))).visible,false);
 for(const revision of ["01","-1","9223372036854775808",0])assert.equal(projectInventory(data([],revision)).visible,false);
 assert.ok(PERMISSION_TEXT.propose_set_mode.includes("不会直接执行"));
});
test("installed descriptor never implies active, missing receipt is unverified",()=>{
 for(const [row,expected] of [
  [installed(),"installed_inactive"],[installed(p1,"disabled","inactive",["enable","remove"]),"disabled"],
  [installed(p1,"installed","starting",["disable"]),"starting"],
  [installed(p1,"installed","active",["disable"]),"active"],
  [installed(p1,"installed","failed",["disable"]),"failed"],
  [{...installed(),activation:null,actions:[]},"unverified"],
  [installed(p1,"installed","unknown",[]),"unverified"],
  [{...installed(),installed:{state:"needs_recovery",package:null},activation:null,actions:[]},"needs_recovery"],
 ]){
  const projected=projectInventory(data([row]));assert.equal(projected.visible,true);assert.equal(pluginStatus(projected.rows[0]),expected);
 }
 const bad=installed(p1,"installed","active",["remove"]);
 assert.equal(projectInventory(data([bad])).visible,false);
 const stale=installed(p1,"installed","active",["disable"]);
 stale.activation.pack_sha=p2.pack_sha;
 assert.equal(projectInventory(data([stale])).visible,false);
 const disabled=installed(p1,"disabled","active",[]);
 assert.equal(projectInventory(data([disabled])).visible,false);
});
test("static data cannot acquire executable capabilities",()=>{
 const a=available({...p1,kind:"data_pack",abi:"data_v1",capabilities:[],required_capabilities:[],optional_capabilities:[]});a.kind="data_pack";
 assert.equal(projectInventory(data([a])).visible,true);
 assert.equal(projectInventory(data([{...available(),kind:"data_pack"}])).visible,false);
});
test("review is immutable, exposes exact new package and explicit capabilities",()=>{
 const s=ready();const plan=s.review(id,"install");
 assert.equal(plan.action,"install");assert.equal(plan.previous,null);assert.equal(plan.next.pack_sha,p1.pack_sha);
 assert.deepEqual(plan.permissions.added,["rank_hint"]);
 assert.throws(()=>{plan.next.pack_sha="tampered";});
 assert.equal(s.confirm({...plan},"req1"),null);
 const request=s.confirm(plan,"req1");assert.equal(request.requestId,"req1");assert.equal(s.pending,true);
 assert.equal(s.review(id,"install"),null);
 assert.equal(pluginStatus(s.snapshot.rows[0]),"available");
 assert.equal(s.settle(request,receipt(request),data([installed()],"2")),"confirmed");
 assert.equal(s.pending,false);assert.equal(pluginStatus(s.snapshot.rows[0]),"installed_inactive");
});
test("update consent is based on actual permission diff and returns inactive",()=>{
 const old=installed(p1,"installed","inactive",["update","enable","remove"],{offer:"update",package:p2});
 const s=ready(data([old]));const plan=s.review(id,"update");
 assert.deepEqual(plan.permissions,{added:["read_reviewed_status"],retained:["rank_hint"],removed:[],newlyRequired:["read_reviewed_status"],noLongerRequired:[]});
 assert.equal(plan.previous.manifest_sha,p1.manifest_sha);assert.equal(plan.next.manifest_sha,p2.manifest_sha);
 const request=s.confirm(plan,"u1");
 assert.equal(s.settle(request,receipt(request),data([installed(p2)],"2")),"confirmed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"installed_inactive");
});
test("active old package cannot be updated or uninstalled before confirmed stop",()=>{
 for(const action of ["update","remove","enable"]){
  const r=installed(p1,"installed","active",[action],{offer:"update",package:p2});
  assert.equal(projectInventory(data([r])).visible,false);
 }
});
test("enable/disable/remove require independent exact resulting readback",()=>{
 const s=ready(data([installed()]));
 let q=s.confirm(s.review(id,"enable"),"e1");
 assert.equal(s.settle(q,receipt(q),data([installed(p1,"installed","active",["disable"])],"2")),"confirmed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"active");
 q=s.confirm(s.review(id,"disable"),"d1");
 assert.equal(s.settle(q,receipt(q),data([installed(p1,"disabled","inactive",["enable","remove"])],"3")),"confirmed");
 q=s.confirm(s.review(id,"remove"),"r1");
 assert.equal(s.settle(q,receipt(q),data([available()],"4")),"confirmed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"available");
});
test("installer response without correct durable state does not show success",()=>{
 for(const state of [
  data([installed(p2)],"2"),data([installed()],"1"),
  data([installed(p1,"installed","active",["disable"])],"2"),
  data([],"2"),{...data([installed()],"2"),owner:"foreign"},
 ]){
  const s=ready();const q=s.confirm(s.review(id,"install"),"req");
  assert.equal(s.settle(q,receipt(q),state),"unknown");assert.equal(s.snapshot.visible,false);
 }
});
test("stale reviewed candidate invalidates consent; old callback does not replace new state",()=>{
 const s=ready();const p=s.review(id,"install");
 assert.equal(s.observe(data([available(p2)],"2")),true);
 assert.equal(s.confirm(p,"req"),null);
 assert.equal(s.observe(data([available()],"1")),false);
 const q=s.confirm(s.review(id,"install"),"new");
 assert.equal(s.settle({...q},receipt(q),data([installed(p2)],"3")),"ignored");
 assert.equal(s.pending,true);
 assert.equal(s.settle(q,receipt(q),data([installed(p2)],"3")),"confirmed");
});
test("same revision conflicting evidence, foreign session and unknown outcome close authority",()=>{
 for(const bad of [data([available(p2)],"1"),{...data([available()]),session:"other"},off]){
  const s=ready();assert.equal(s.observe(bad),false);assert.equal(s.observe(data([available()],"2")),false);
 }
 const s=ready();const q=s.confirm(s.review(id,"install"),"req");
 assert.equal(s.settle(q,receipt(q,"unknown"),null),"unknown");
 assert.equal(s.pending,false);
});
test("explicit failure does not present optimistic success or retry",()=>{
 const s=ready();const q=s.confirm(s.review(id,"install"),"req");
 assert.equal(s.settle(q,receipt(q,"failed"),data([available()],"1")),"failed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"available");assert.equal(s.pending,false);
});


test("request IDs are single-use per session and retained without unsafe eviction",()=>{
 const s=ready();
 for(let i=0;i<256;i++){
  const q=s.confirm(s.review(id,"install"),"request_"+i);
  assert.ok(q);
  assert.equal(s.settle(q,receipt(q,"failed"),data([available()],"1")),"failed");
 }
 const plan=s.review(id,"install");
 assert.equal(s.confirm(plan,"request_0"),null);
 assert.equal(s.confirm(plan,"request_new"),null);
 assert.equal(s.snapshot.visible,false);
});

test("updated disabled package remains disabled; other state is not confirmation",()=>{
 const old=installed(p1,"disabled","inactive",["update","enable","remove"],{offer:"update",package:p2});
 for(const result of ["disabled","installed"]){
  const s=ready(data([old]));const plan=s.review(id,"update");
  assert.equal(plan.previousState,"disabled");
  const q=s.confirm(plan,"update-disabled");
  assert.equal(s.settle(q,receipt(q),data([installed(p2,result)],"2")),result==="disabled"?"confirmed":"unknown");
 }
});

test("view generation and actual durable inventory stamp are separate",()=>{
 const s=ready(data([installed()]));const q=s.confirm(s.review(id,"enable"),"enable-local");
 const runtimeOnly=data([installed(p1,"installed","active",["disable"])],"2");
 runtimeOnly.inventory=q.inventory;
 assert.equal(s.settle(q,receipt(q),runtimeOnly),"confirmed");
 const stop=s.confirm(s.review(id,"disable"),"disable-stale");
 const noDurableStamp=data([installed(p1,"disabled","inactive",["enable"])],"3");
 noDurableStamp.inventory=stop.inventory;
 assert.equal(s.settle(stop,receipt(stop),noDurableStamp),"unknown");
 const u=ready();const q2=u.confirm(u.review(id,"install"),"install-stale");
 const missing=data([installed()],"2");missing.inventory=q2.inventory;
 assert.equal(u.settle(q2,receipt(q2),missing),"unknown");
});
test("inventory stamp equivocation or regression cannot become authority",()=>{
 const s=ready(data([available()],"3"));
 const stale=data([available()],"4");stale.inventory={revision:"2",digest:"2".padStart(64,"0")};
 assert.equal(s.observe(stale),false);assert.equal(s.snapshot.revision,"3");
 const wrong=data([available()],"4");wrong.inventory={revision:"3",digest:"a".repeat(64)};
 assert.equal(s.observe(wrong),false);assert.equal(s.snapshot.visible,false);
});

test("manifest identity grammar exactly follows the v1 signed manifest",()=>{
 for(const id of ["a","a--b","a.b-1","a".repeat(64)]){
  assert.equal(projectInventory(data([{...available(),id}])).visible,true);
 }
 for(const id of ["1abc","a.1abc","a-","A","a_b","a..b","a".repeat(65)]){
  assert.equal(projectInventory(data([{...available(),id}])).visible,false);
 }
 for(const value of ["0.0.0","4294967295.4294967295.4294967295"])
  assert.equal(projectInventory(data([available({...p1,version:value})])).visible,true);
 for(const value of ["4294967296.0.0","01.0.0","1.0.0+build","10000000000.0.0"])
  assert.equal(projectInventory(data([available({...p1,version:value})])).visible,false);
 assert.equal(projectInventory(data([available({...p1,signer_id:"_a-9_"})])).visible,true);
 for(const signer_id of ["Upper","a.b","a".repeat(65)])
  assert.equal(projectInventory(data([available({...p1,signer_id})])).visible,false);
});
test("each installed/catalog manifest carries its own verified kind; mismatches cannot be relabeled",()=>{
 const dataPack={...p2,kind:"data_pack",abi:"data_v1",capabilities:[],required_capabilities:[],optional_capabilities:[]};
 const old=installed(p1,"installed","inactive",["update"],{offer:"update",package:dataPack});
 assert.equal(projectInventory(data([old])).visible,false);
 assert.equal(projectInventory(data([{...available(dataPack),kind:"core_wasm"}])).visible,false);
 assert.equal(projectInventory(data([{...available(dataPack),kind:"data_pack"}])).visible,true);
 assert.equal(projectInventory(data([{...available({...dataPack,abi:"core1_v1"}),kind:"data_pack"}])).visible,false);
 assert.equal(projectInventory(data([{...available({...dataPack,capabilities:["rank_hint"]}),kind:"data_pack"}])).visible,false);
});
test("exact dispatch state requires authenticated request and matching settlement",()=>{
 const s=ready(),p=s.review(id,"install");
 assert.equal(s.dispatchState(p),"unconfirmed");
 const q=s.confirm(p,"authorized");
 assert.equal(s.dispatchState(p),"pending");assert.equal(s.dispatchState({...p}),"unconfirmed");
 assert.equal(s.settle(q,receipt(q),data([installed()],"2")),"confirmed");
 assert.equal(s.dispatchState(p),"confirmed");
});
test("failed receipt contradicting the newer applied state requires reconciliation",()=>{
 const s=ready(),p=s.review(id,"install"),q=s.confirm(p,"authorized");
 assert.equal(s.settle(q,receipt(q,"failed"),data([installed()],"2")),"unknown");
 assert.equal(s.snapshot.visible,false);assert.equal(s.dispatchState(p),"unconfirmed");
 const f=ready(),pp=f.review(id,"install"),qq=f.confirm(pp,"failure");
 assert.equal(f.settle(qq,receipt(qq,"failed"),data([available()],"1")),"failed");
 assert.equal(f.dispatchState(pp),"failed");
});

test("actual management-only host never fakes runtime inactive/active",()=>{
 const offered={...available(),management_only:true};
 const meta={...installed(),management_only:true,activation:null,actions:["disable","remove"]};
 const s=ready(data([offered]));const q=s.confirm(s.review(id,"install"),"install-meta");
 assert.equal(q.managementOnly,true);
 assert.equal(s.settle(q,receipt(q),data([meta],"2")),"confirmed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"installed_metadata_only");
 assert.equal(s.review(id,"enable"),null);
 const stop=s.confirm(s.review(id,"disable"),"disable-meta");
 const disabled={...meta,installed:{state:"disabled",package:p1},actions:["remove"]};
 assert.equal(s.settle(stop,receipt(stop),data([disabled],"3")),"confirmed");
 assert.equal(pluginStatus(s.snapshot.rows[0]),"disabled");
 const remove=s.confirm(s.review(id,"remove"),"remove-meta");
 assert.equal(s.settle(remove,receipt(remove),data([],"4")),"confirmed");
 assert.equal(projectInventory(data([{...meta,actions:["enable"]}])).visible,false);
 assert.equal(projectInventory(data([{...installed(),management_only:true}])).visible,false);
 const noProof=ready(data([offered]));const req=noProof.confirm(noProof.review(id,"install"),"install-meta2");
 assert.equal(noProof.settle(req,receipt(req),data([installed()],"2")),"unknown");
});

test("optional capability becoming required is visible in exact review even without union change",()=>{
 const previous={...p1,capabilities:["rank_hint","read_reviewed_status"],optional_capabilities:["read_reviewed_status"]};
 const target={...p2};
 const s=ready(data([installed(previous,"installed","inactive",["update"],{offer:"update",package:target})]));
 const plan=s.review(id,"update");
 assert.deepEqual(plan.permissions.added,[]);
 assert.deepEqual(plan.permissions.newlyRequired,["read_reviewed_status"]);
 assert.equal(projectInventory(data([available({...target,required_capabilities:["rank_hint"],optional_capabilities:[]})])).visible,false);
});

test("smart-route metadata is exclusive and cannot assert activation before dedicated worker",()=>{
 const route={...p1,capabilities:["smart_route_advice"],required_capabilities:["smart_route_advice"]};
 const r=available(route);r.management_only=true;r.actions=[];
 assert.equal(projectInventory(data([r],"1","read_only")).visible,true);
 assert.equal(projectInventory(data([available(route)])).visible,false);
 assert.equal(projectInventory(data([installed(route)])).visible,false);
 r.catalog.package={...route,capabilities:["rank_hint","smart_route_advice"],required_capabilities:["rank_hint","smart_route_advice"]};
 assert.equal(projectInventory(data([r],"1","read_only")).visible,false);
});
