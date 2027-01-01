const test = require("node:test");
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const src = fs.readFileSync(path.join(__dirname,"desktop.js"),"utf8");
// Execute the actual history controller block with a minimal fake DOM and transport.
// No browser, network, process or real profile data.
const block = src.slice(src.indexOf("  // Explicit local native history snapshots"),src.indexOf("  function switchTab(tab)"));
function setup() {
  return new Function(`
let historySerial=0,historyBusy=false,historyReceipt=null,activeTab="history",telemetryMutations=0,currentState={os:"linux",core:{phase:"control-verified",running:true,pid:1,controller_port:2},active_profile:{id:"a",traffic_history_requested:true}};
const calls=[],responses=[],elements=new Map();
let confirmed=true;
function $(id){
  if(!elements.has(id)){
    const el={hidden:true,children:[],value:id==="history-period"?"today":"website",append(...c){this.children.push(...c)}};
    Object.defineProperty(el,"textContent",{get(){return this.text||""},set(v){this.text=v;this.children=[];}});
    elements.set(id,el);
  }return elements.get(id);
}
const document={createElement(){return {textContent:"",children:[],append(...c){this.children.push(...c)}}}};
const window={confirm:()=>confirmed};
function connectionScope(st){return st?.core?.phase==="control-verified"?JSON.stringify([st.core.pid,st.core.controller_port,st.active_profile.id]):""}
function api(path,opts){calls.push([path,JSON.parse(opts.body)]);return Promise.resolve(responses.shift())}
async function refreshState(){}
`+block+`
return {readHistory,clearHistory,retireHistory,syncHistoryControls,validCounter,validHistory,historyBytes,scope:()=>historyReceipt,ele:$,calls,responses,setState:v=>{currentState=v;retireHistory()},changeTab:v=>{activeTab=v;retireHistory()},confirm:v=>{confirmed=v}};
`)();
}
const scope="a".repeat(64);
const receipt=(rows,total={upload:"0",download:"0",requests:"0"})=>({status:"available",id:"a",scope,period:"today",dimension:"website",calendar:"utc",from:"2027-01-01",to:"2027-01-01",rows,more_rows:0,total});
test("no spontaneous read; disabled and true empty never render a ranking or fake total",async()=>{
  const m=setup();assert.equal(m.calls.length,0);
  m.responses.push({status:"disabled",id:"a",scope});await m.readHistory();
  assert.equal(m.ele("history-total").textContent,"");assert.equal(m.ele("history-table-wrap").hidden,true);assert.equal(m.scope().id,"a");
  m.responses.push(receipt([]));await m.readHistory();
  assert.equal(m.ele("history-total").textContent,"");assert.equal(m.ele("history-table-wrap").hidden,true);
});
test("real u64 values remain decimal, row name uses textContent, and application selector is absent",async()=>{
  const m=setup();let counts={upload:"18446744073709551615",download:"0",requests:"1"};
  m.responses.push(receipt([{kind:"named",name:"<script>",...counts}],counts));await m.readHistory();
  assert.equal(m.ele("history-table-wrap").hidden,false);
  assert.equal(m.ele("history-tbody").children[0].children[0].textContent,"<script>");
  assert(m.validCounter("18446744073709551615"));assert(!m.validCounter("18446744073709551616"));
  const html=fs.readFileSync(path.join(__dirname,"desktop.html"),"utf8");
  const menu=html.match(/<select id="history-dimension">.*?<\/select>/s)[0];
  assert(!menu.includes("application"));assert(menu.includes("website"));assert(menu.includes("leaf_outbound"));
});
test("clear needs confirmation and exact scope; retired response cannot restore rows",async()=>{
  const m=setup();m.responses.push({status:"disabled",id:"a",scope});await m.readHistory();
  m.confirm(false);await m.clearHistory();assert.equal(m.calls.length,1);
  m.confirm(true);m.responses.push({status:"cleared",id:"a",scope});await m.clearHistory();
  assert.deepEqual(m.calls[1],["/api/traffic/history/clear",{id:"a",scope,confirmed:true}]);assert.equal(m.scope(),null);
  let complete;m.responses.push(new Promise(resolve=>{complete=resolve}));
  const pending=m.readHistory();m.changeTab("overview");
  complete(receipt([]));await pending;assert.equal(m.scope(),null);assert(m.ele("history-table-wrap").hidden);
});
test("profile switch during an in-flight request clears old receipt; Windows unavailable",async()=>{
  const m=setup();let complete;m.responses.push(new Promise(resolve=>{complete=resolve}));
  const pending=m.readHistory();
  m.setState({os:"linux",core:{phase:"control-verified",running:true,pid:2,controller_port:3},active_profile:{id:"b",traffic_history_requested:false}});
  complete(receipt([]));await pending;assert.equal(m.scope(),null);
  m.setState({os:"windows",core:{phase:"control-verified",running:true,pid:2,controller_port:3},active_profile:{id:"b",traffic_history_requested:false}});
  await m.readHistory();assert.equal(m.calls.length,1);assert(m.ele("btn-read-history").disabled);
});
