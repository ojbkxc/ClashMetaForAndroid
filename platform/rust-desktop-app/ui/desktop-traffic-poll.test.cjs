const test=require("node:test");
const assert=require("node:assert/strict");
const fs=require("node:fs");
const path=require("node:path");
const src=fs.readFileSync(path.join(__dirname,"desktop.js"),"utf8");
const block=src.slice(src.indexOf("  let telemetryPollPending = false;"),src.indexOf("  pollTelemetry();\n  refreshProfiles();"));
function setup() {
  return new Function(`
let telemetryMutations=0,activeTab="connections",currentState={ready:true},calls=[],deferred=[],document={visibilityState:"visible"};
function connectionScope(st){return st.ready?"scope":""}
function request(name){calls.push(name);return new Promise((resolve,reject)=>deferred.push({resolve,reject}))}
function refreshState(){return request("state")}
function refreshConnections(){return request("connections")}
`+block+`
return {pollTelemetry,calls,deferred,hide:()=>document.visibilityState="hidden",show:()=>document.visibilityState="visible",
setTab:v=>activeTab=v,setMut:v=>telemetryMutations=v,setReady:v=>currentState.ready=v};
`)();
}
test("slow periodic batch cannot overlap; rejected requests release the flight",async()=>{
 const m=setup();const first=m.pollTelemetry();
 assert.deepEqual(m.calls,["state","connections"]);
 for(let n=0;n<10;n++)await m.pollTelemetry();
 assert.deepEqual(m.calls,["state","connections"]);
 m.deferred.shift().reject(Error("synthetic timeout"));await m.pollTelemetry();
 assert.equal(m.calls.length,2);
 m.deferred.shift().resolve();await first;
 const next=m.pollTelemetry();assert.equal(m.calls.length,4);
 m.deferred.splice(0).forEach(x=>x.resolve());await next;
});
test("hidden pages and mutations skip polling; history receives only existing state poll",async()=>{
 const m=setup();m.hide();await m.pollTelemetry();assert.equal(m.calls.length,0);
 m.show();m.setMut(1);await m.pollTelemetry();assert.equal(m.calls.length,0);
 m.setMut(0);m.setTab("history");let poll=m.pollTelemetry();assert.deepEqual(m.calls,["state"]);
 m.deferred.shift().resolve();await poll;
 m.setTab("connections");m.setReady(false);poll=m.pollTelemetry();assert.deepEqual(m.calls,["state","state"]);
 m.deferred.shift().resolve();await poll;
 m.setReady(true);poll=m.pollTelemetry();assert.deepEqual(m.calls,["state","state","state","connections"]);
 m.deferred.splice(0).forEach(x=>x.resolve());await poll;
});
