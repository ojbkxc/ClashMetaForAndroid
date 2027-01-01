const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

// Execute the production IIFE and event handlers against synthetic DOM and
// deferred local API promises. No browser or actual network.
class El {
  constructor(){ this.children=[]; this.value=''; this.hidden=false; this.dataset={}; this.style={}; this.classList={toggle(){},add(){},remove(){}}; }
  set innerHTML(v){ this.children=[]; this._html=v; }
  get innerHTML(){return this._html||'';}
  set textContent(v){this.children=[];this._text=String(v??'');}
  get textContent(){return this._text||'';}
  append(...xs){this.children.push(...xs);}
  setAttribute(){} removeAttribute(){} addEventListener(){} querySelector(){return null;}
}
function harness(){
  const elements=new Map(); const requests=[];
  const get=id=>{if(!elements.has(id))elements.set(id,new El());return elements.get(id);};
  const context=vm.createContext({window:{__LXSEEK_TOKEN__:'fixture-only'},document:{getElementById:get,createElement:()=>new El(),querySelectorAll:()=>[],documentElement:new El()},
    console, setTimeout:()=>0, clearTimeout(){}, setInterval(){throw Error('unexpected production timer in test');},
    fetch(url,opts){return new Promise((resolve,reject)=>requests.push({url,method:opts.method||'GET',resolve(body){resolve({ok:true,status:200,json:async()=>body});},reject}));}});
  const src=fs.readFileSync(path.join(__dirname,'desktop.js'),'utf8');
  const marker='  pollTelemetry();\n  refreshProfiles();\n  setInterval('; const i=src.lastIndexOf(marker);assert.ok(i>0,'bootstrap marker');
  vm.runInContext(src.slice(0,i)+'  globalThis.__test={renderState,refreshState,refreshRules,api};\n})();',context);
  const take=(url,method='GET')=>{const i=requests.findIndex(x=>x.url===url&&x.method===method);assert.ok(i>=0,method+' '+url);return requests.splice(i,1)[0];};
  return {get,take,pending:()=>requests.length,...context.__test,rows:()=>get('connections-tbody').children,speed:()=>get('stat-speed').textContent,status:()=>get('hero-title').textContent};
}
const state=(id='a',mode='rule',running=true)=>({app_version:'fixture',os:'linux',arch:'x86_64',core:{running,pid:running?(id==='a'?101:202):null,controller_port:running?9000:null,core_version:'fixture',active_profile_name:id,logs:[],phase:running?'control-verified':'stopped'},settings:{mode},active_profile:{id,name:id}});
const receipt=(payload,disabled=false)=>({ok:true,read_only:true,total:1,rules:[{index:0,type:'DomainSuffix',payload,proxy:'DIRECT',disabled}]});
const content=h=>h.get('rules-list').children[0]?.children[1]?.textContent;
test('rules only read current rule mode; no edit POST exists',async()=>{
  const h=harness();
  h.renderState(state('a','global'));
  await h.refreshRules();assert.equal(h.pending(),0);
  h.renderState(state());const promise=h.refreshRules(),req=h.take('/api/rules');
  req.resolve(receipt('literal <tag>',true));await promise;
  assert.equal(content(h),'literal <tag>');
  assert.match(h.get('rules-list').children[0].children[0].textContent,/已停用/);
  h.get('rule-search').value='unmatched';h.get('rule-search').oninput();
  assert.equal(h.get('rules-list').children.length,0);
  assert.match(h.get('rules-summary').textContent,/匹配 0 条/);
});
test('stale table cannot survive mode or owner change and reverse receipt',async()=>{
  const h=harness();h.renderState(state());
  const old=h.refreshRules(),ra=h.take('/api/rules');
  h.renderState(state('b','global'));
  ra.resolve(receipt('old.invalid'));await old;
  assert.equal(h.get('rules-list').children.length,0);
  h.renderState(state('b'));const a=h.refreshRules(),r1=h.take('/api/rules'),b=h.refreshRules(),r2=h.take('/api/rules');
  r2.resolve(receipt('new.invalid'));await b;r1.resolve(receipt('stale.invalid'));await a;
  assert.equal(content(h),'new.invalid');
  const stop=h.api('/api/core/stop',{method:'POST',body:'{}'}),r=h.take('/api/core/stop','POST');
  assert.equal(h.get('rules-list').children.length,0);
  r.resolve(state('b','rule',false));h.renderState(await stop);
  assert.equal(h.get('btn-refresh-rules').disabled,true);
});
test('malformed or failed responses are unavailable, not empty success',async()=>{
  const h=harness();h.renderState(state());
  let p=h.refreshRules(),r=h.take('/api/rules');r.resolve({ok:true,total:0,rules:[]});await p;
  assert.match(h.get('rules-summary').textContent,/不可用/);
  p=h.refreshRules();r=h.take('/api/rules');r.reject(new Error('fixture-private'));await p;
  assert.match(h.get('rules-summary').textContent,/不可用/);
  assert.ok(!h.get('rules-summary').textContent.includes('fixture-private'));
  p=h.refreshRules();r=h.take('/api/rules');r.resolve({ok:true,read_only:true,total:0,rules:[]});await p;
  assert.match(h.get('rules-summary').textContent,/已读取 0 条/);
});
