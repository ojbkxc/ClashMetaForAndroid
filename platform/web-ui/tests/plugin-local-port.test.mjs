import test from "node:test";
import assert from "node:assert/strict";
import {PluginLocalHostPort} from "../plugin-local-port.mjs";
import {pluginStatus} from "../plugin-model.mjs";
const owner="owner_1",session="session_1",id="blueplanet.rank";
const p={kind:"core_wasm",abi:"core1_v1",version:"1.0.0",pack_sha:"a".repeat(64),
 manifest_sha:"b".repeat(64),signer_id:"fixture",capabilities:["rank_hint"],required_capabilities:["rank_hint"],optional_capabilities:[],bytes:"512"};
const offered={id,kind:p.kind,catalog:{offer:"install",package:p},installed:null,
 activation:null,management_only:true,actions:["install"]};
const installed={...offered,catalog:null,installed:{state:"installed",package:p},actions:["disable","remove"]};
const snapshot=(rows,revision="1",stamp=revision)=>({schema:1,owner,session,revision,
 inventory:{revision:stamp,digest:stamp.padStart(64,"0")},capability:"manage",rows});
function fixture(overrides={}){
 const calls=[],bridge={
  read:async scope=>{calls.push(["read",scope]);return snapshot([offered]);},
  review:async(scope,plan)=>{calls.push(["review",scope]);return {owner,session,decision:"approved",requestId:"req",reviewed:structuredClone(plan)};},
  commit:async(scope,rid)=>{calls.push(["commit",scope,rid]);return {receipt:{owner,session,requestId:rid,outcome:"applied"},projection:snapshot([installed],"2")};},
  retire:scope=>{calls.push(["retire",scope]);},
  ...overrides
 };
 return {bridge,calls,port:new PluginLocalHostPort(bridge,owner,session)};
}
test("actual typed local port commits only after trusted matching native review and readback",async()=>{
 const {port,calls}=fixture();
 assert.equal(port.presentation.snapshot.visible,false);
 assert.equal(await port.read(),true);
 const plan=port.presentation.review(id,"install");
 assert.equal(await port.review(plan),"confirmed");
 assert.equal(pluginStatus(port.presentation.snapshot.rows[0]),"installed_metadata_only");
 assert.deepEqual(calls.map(x=>x[0]),["read","review","commit"]);
 assert.deepEqual(calls[2],[ "commit",{owner,session},"req" ]);
 assert.equal(await port.review(plan),"ignored");
 port.close();port.close();
 assert.equal(calls.filter(x=>x[0]==="retire").length,1);
});
test("declined, unknown, wrong scope or mismatched proposal can never reach commit",async()=>{
 for(const mutation of [
  r=>({...r,decision:"declined",requestId:null}),
  r=>({...r,decision:"unknown",requestId:null}),
  r=>({...r,owner:"other"}),
  r=>({...r,reviewed:{...r.reviewed,revision:"999"}}),
  r=>({...r,requestId:""}),
  r=>({...r,approved:true}),
 ]){
  const calls=[];
  const {port}=fixture({
   review:async(scope,plan)=>mutation({owner,session,decision:"approved",requestId:"req",reviewed:plan}),
   commit:async()=>{calls.push("commit");throw new Error("must not run");}
  });
  assert.equal(await port.read(),true);
  const result=await port.review(port.presentation.review(id,"install"));
  assert.ok(["declined","unknown"].includes(result));assert.deepEqual(calls,[]);
  assert.equal(port.presentation.snapshot.visible,false);
 }
});
test("stale review detected before commit; pending local callback cannot revive closed owner",async()=>{
 let release;
 const {port,calls}=fixture({
  review:async(scope,plan)=>await new Promise(resolve=>{release=()=>resolve({owner,session,decision:"approved",requestId:"req",reviewed:plan});}),
 });
 await port.read();const plan=port.presentation.review(id,"install");
 const first=port.review(plan);
 assert.equal(await port.read(),false);assert.equal(await port.review(plan),"ignored");
 // A separately delivered, verified native revision invalidates this review.
 port.presentation.observe(snapshot([offered],"2"));
 release();assert.equal(await first,"unknown");assert.ok(!calls.some(c=>c[0]==="commit"));
 let release2;
 const {port:other,calls:otherCalls}=fixture({
  review:async(scope,plan)=>await new Promise(resolve=>{release2=()=>resolve({owner,session,decision:"approved",requestId:"req",reviewed:plan});}),
 });
 await other.read();const pending=other.review(other.presentation.review(id,"install"));
 other.close();release2();assert.equal(await pending,"unknown");
 assert.ok(!otherCalls.some(c=>c[0]==="commit"));
});
test("lost, contradictory or foreign real receipt closes scope and never retries",async()=>{
 for(const response of [
  ()=>{throw new Error("native response lost");},
  ()=>({receipt:{owner,session,requestId:"other",outcome:"applied"},projection:snapshot([installed],"2")}),
  ()=>({receipt:{owner,session,requestId:"req",outcome:"failed"},projection:snapshot([installed],"2")}),
  ()=>({receipt:{owner,session,requestId:"req",outcome:"applied"},projection:snapshot([installed],"2","1")}),
 ]){
  let n=0;const {port}=fixture({commit:async()=>{n++;return response();}});
  await port.read();const plan=port.presentation.review(id,"install");
  assert.equal(await port.review(plan),"unknown");
  assert.equal(await port.review(plan),"ignored");assert.equal(n,1);
  assert.equal(port.presentation.snapshot.visible,false);
 }
});
test("transport rejects a forged UI plan before asking native consent",async()=>{
 const {port,calls}=fixture();await port.read();
 const plan=port.presentation.review(id,"install");
 assert.equal(await port.review({...plan}),"ignored");
 assert.deepEqual(calls.map(x=>x[0]),["read"]);
});
test("failed receipt with exact unchanged readback is honest and no auto retry",async()=>{
 const {port}=fixture({commit:async()=>({receipt:{owner,session,requestId:"req",outcome:"failed"},projection:snapshot([offered])})});
 await port.read();const plan=port.presentation.review(id,"install");
 assert.equal(await port.review(plan),"failed");
 assert.equal(port.presentation.dispatchState(plan),"failed");
 assert.equal(pluginStatus(port.presentation.snapshot.rows[0]),"available");
});
