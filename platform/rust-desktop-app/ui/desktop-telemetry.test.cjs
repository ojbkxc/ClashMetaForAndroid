const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

// Execute the production IIFE and event handlers against synthetic DOM and
// deferred local API promises. No browser or actual network.
class El {
  constructor(){ this.children=[]; this.value=''; this.hidden=false; this.dataset={}; this.classList={toggle(){},add(){},remove(){}}; }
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
    fetch(url,opts){return new Promise((resolve,reject)=>requests.push({url,method:opts.method||'GET',body:opts.body,resolve(body){resolve({ok:true,status:200,json:async()=>body});},reject}));}});
  const src=fs.readFileSync(path.join(__dirname,'desktop.js'),'utf8');
  const marker='  pollTelemetry();\n  refreshProfiles();\n  setInterval('; const i=src.lastIndexOf(marker);assert.ok(i>0,'bootstrap marker');
  vm.runInContext(src.slice(0,i)+'  globalThis.__test={renderState,refreshState,refreshConnections,refreshProxies,api};\n})();',context);
  const take=(url,method='GET')=>{const i=requests.findIndex(x=>x.url===url&&x.method===method);assert.ok(i>=0,method+' '+url);return requests.splice(i,1)[0];};
  return {get,take,pending:()=>requests.length,...context.__test,rows:()=>get('connections-tbody').children,speed:()=>get('stat-speed').textContent,status:()=>get('hero-title').textContent};
}
const traffic=n=>({upload_total:n,download_total:n,up_bps:n,down_bps:n});
const state=(id='a',n=10,running=true)=>({app_version:'fixture',os:'linux',arch:'x86_64',core:{running,pid:running?(id==='a'?101:202):null,controller_port:running?9000:null,core_version:'fixture',active_profile_name:id,logs:[],phase:running?'control-verified':'stopped'},settings:{mode:'rule'},active_profile:{id,name:id},connections_count:running?1:0,traffic:traffic(n)});
const conn=(host,n)=>({ok:true,total:1,connections:[{id:host,metadata:{host},upload:n,download:n,chains:['fixture']}],traffic:traffic(n)});
const host=h=>h.rows()[0]?.children[0].textContent;
test('old state and connection GET cannot resurrect stop',async()=>{
  const h=harness();h.renderState(state());
  const oldState=h.refreshState(),s=h.take('/api/state'); const oldConn=h.refreshConnections(),c=h.take('/api/connections');
  const stopping=h.get('btn-core-toggle').onclick(),post=h.take('/api/core/stop','POST');
  assert.equal(h.rows().length,0);assert.equal(h.speed(),'—');
  post.resolve(state('a',0,false));await stopping; const stoppedSpeed=h.speed();
  s.resolve(state('a',999));c.resolve(conn('old.invalid',999));await Promise.all([oldState,oldConn]);
  assert.equal(h.status(),'代理已停止');assert.equal(h.rows().length,0);assert.equal(h.speed(),stoppedSpeed);assert.ok(!h.speed().includes('999'));
});
test('same-scope reverse state and connection responses retain newest DOM',async()=>{
  const h=harness();h.renderState(state());
  const a=h.refreshState(),ra=h.take('/api/state');const b=h.refreshState(),rb=h.take('/api/state');
  rb.resolve(state('a',22));await b;const fast=h.speed();ra.resolve(state('a',11));await a;assert.equal(h.speed(),fast);assert.ok(fast.includes('22 B/s'));
  const c=h.refreshConnections(),rc=h.take('/api/connections');const d=h.refreshConnections(),rd=h.take('/api/connections');
  rd.resolve(conn('new.invalid',44));await d;const speed=h.speed();rc.resolve(conn('old.invalid',33));await c;
  assert.equal(host(h),'new.invalid');assert.equal(h.speed(),speed);assert.ok(speed.includes('44 B/s'));
});
test('switch A to B discards old success and stale error',async()=>{
  const h=harness();h.renderState(state('a'));
  const old1=h.refreshConnections(),a1=h.take('/api/connections');const old2=h.refreshConnections(),a2=h.take('/api/connections');
  const oldState=h.refreshState(),aState=h.take('/api/state');const selecting=h.api('/api/profiles/select',{method:'POST',body:'{}'}),post=h.take('/api/profiles/select','POST');
  post.resolve(state('b',7));h.renderState(await selecting);
  const b=h.refreshConnections(),rb=h.take('/api/connections');rb.resolve(conn('b.invalid',77));await b;const speed=h.speed();
  a1.resolve(conn('a.invalid',99));a2.reject(new Error('synthetic old failure'));aState.reject(new Error('synthetic stale status'));await Promise.all([old1,old2,oldState]);
  assert.equal(host(h),'b.invalid');assert.equal(h.speed(),speed);assert.ok(speed.includes('77 B/s'));assert.ok(!h.get('toast').textContent.includes('synthetic stale status'));
});
test('shared traffic does not regress across different GET endpoints',async()=>{
  const h=harness();h.renderState(state());
  const old=h.refreshConnections(),c=h.take('/api/connections');
  const latest=h.refreshState(),s=h.take('/api/state');
  s.resolve(state('a',66));await latest;const speed=h.speed();
  c.resolve(conn('same-scope.invalid',21));await old;
  assert.equal(host(h),'same-scope.invalid');
  assert.equal(h.speed(),speed);
  assert.ok(speed.includes('66 B/s'));
});

test('unknown state or missing metrics are not fabricated as zero',async()=>{
  const h=harness();
  const unknown=state('a',99);unknown.core.phase='uncertain';h.renderState(unknown);
  assert.equal(h.speed(),'—');
  assert.equal(h.get('stat-total-traffic').textContent,'—');
  assert.equal(h.get('stat-connections').textContent,'—');
  assert.equal(h.get('connections-summary').textContent,'连接状态暂不可用');
  const missing=state('a',0);missing.traffic=null;delete missing.connections_count;
  h.renderState(missing);
  assert.equal(h.speed(),'—');
  assert.equal(h.get('stat-connections').textContent,'—');
  const bad=h.refreshConnections(),rb=h.take('/api/connections');rb.resolve({ok:true,connections:[],traffic:null});await bad;
  assert.equal(h.get('connections-summary').textContent,'连接数据暂不可用');
  const zero=state('a',0);zero.connections_count=0;h.renderState(zero);
  assert.ok(h.speed().includes('0 B/s'));assert.equal(h.get('stat-connections').textContent,'0');
  const z=h.refreshConnections(),rz=h.take('/api/connections');rz.resolve({ok:true,total:0,connections:[],traffic:traffic(0)});await z;
  assert.equal(h.get('connections-summary').textContent,'当前共 0 条活跃连接');
  assert.equal(h.get('connections-empty-title').textContent,'暂无活跃连接');
});

test('unknown core state cannot reverse a stop action into a start',async()=>{
  const h=harness();await h.get('btn-core-toggle').onclick();assert.equal(h.pending(),0);
  h.renderState(state());assert.equal(h.get('btn-core-toggle').disabled,false);
  const lost=h.refreshState(),r=h.take('/api/state');r.reject(new Error('synthetic service failure'));await lost;
  assert.equal(h.status(),'连接状态暂不可用');assert.equal(h.get('btn-core-toggle').disabled,true);
  await h.get('btn-core-toggle').onclick();assert.equal(h.pending(),0);
  const recovered=h.refreshState(),rr=h.take('/api/state');rr.resolve(state());await recovered;
  assert.equal(h.status(),'代理运行中');assert.equal(h.get('btn-core-toggle').disabled,false);
  const stopped=h.get('btn-core-toggle').onclick(),stop=h.take('/api/core/stop','POST');
  stop.resolve(state('a',0,false));await stopped;assert.equal(h.status(),'代理已停止');
});

test('owned uncertainty can only retry stop; transitional/closing states cannot start',async()=>{
  const h=harness();
  const uncertain=state('a',0,false);
  uncertain.core.phase='uncertain'; uncertain.core.pid=101;
  h.renderState(uncertain);
  assert.equal(h.get('btn-core-toggle').disabled,false);
  assert.equal(h.get('btn-core-toggle').textContent,'重试停止');
  assert.equal(h.get('btn-check-exit-ip').disabled,true);
  const stopping=h.get('btn-core-toggle').onclick(),stop=h.take('/api/core/stop','POST');
  stop.resolve(state('a',0,false));await stopping;
  for (const phase of ['starting','stopping','uncertain']) {
    const pending=state('a',0,false);pending.core.phase=phase;
    h.renderState(pending);assert.equal(h.get('btn-core-toggle').disabled,true);
    await h.get('btn-core-toggle').onclick(); assert.equal(h.pending(),0);
  }
  const closing=state('a',0,false); closing.core.closing=true;
  h.renderState(closing);assert.equal(h.get('btn-core-toggle').disabled,true);
  await h.get('btn-core-toggle').onclick();assert.equal(h.pending(),0);
  const closingLive=state();closingLive.core.closing=true;
  h.renderState(closingLive);assert.equal(h.get('btn-check-exit-ip').disabled,true);
  assert.equal(h.speed(),'—');
});

test('headless user service registration unknown is visible, disabled and never issues a mutation',async()=>{
  const h=harness();
  const st=state('a',0,false);
  st.service_mode=true;
  st.autostart={supported:false,enabled:null,detail:'未验证服务注册'};
  h.renderState(st);
  assert.equal(h.get('row-autostart').hidden,true);
  assert.equal(h.get('row-user-service').hidden,false);
  assert.equal(h.get('btn-toggle-user-service').disabled,true);
  assert.match(h.get('user-service-detail').textContent,/尚未读取状态/);
  await h.get('btn-toggle-user-service').onclick();assert.equal(h.pending(),0);
  const refresh=h.get('btn-refresh-user-service').onclick(),read=h.take('/api/user-service');
  assert.equal(h.get('btn-toggle-user-service').disabled,true);
  read.resolve({registration:'unknown',enabled:null,active:null,linger:null,valid_profile:true,desktop_login_conflict:false});await refresh;
  assert.equal(h.get('btn-toggle-user-service').disabled,true);
  assert.match(h.get('user-service-detail').textContent,/状态未知.*运行状态未知/);
  await h.get('btn-toggle-user-service').onclick();assert.equal(h.pending(),0);
  const lost=h.get('btn-refresh-user-service').onclick(),failed=h.take('/api/user-service');
  failed.reject(Error('synthetic user manager failure'));await lost;
  assert.equal(h.get('btn-toggle-user-service').disabled,true);
  await h.get('btn-toggle-user-service').onclick();assert.equal(h.pending(),0);
  assert.equal(h.get('set-autostart').disabled,true);
  assert.equal(h.get('set-autostart').indeterminate,true);
  assert.equal(h.get('autostart-title').textContent,'登录启动（桌面专用）');
  const target=h.get('set-autostart');
  target.checked=true;
  await target.onchange({target});
  assert.equal(h.pending(),0);
  assert.equal(target.indeterminate,true);
  // Even an erroneously positive headless login status cannot issue a POST.
  st.autostart={supported:true,enabled:false};h.renderState(st);
  assert.equal(h.get('row-autostart').hidden,true);
  target.checked=true;await target.onchange({target});assert.equal(h.pending(),0);
  assert.equal(target.disabled,true);
});
test('desktop login startup remains a distinct explicit action with actual readback',async()=>{
  const h=harness();
  const st=state('a',0,false);
  st.service_mode=false;
  st.autostart={supported:true,enabled:false};
  h.renderState(st);
  const target=h.get('set-autostart');
  assert.equal(target.disabled,false);
  assert.equal(target.indeterminate,false);
  assert.equal(h.get('autostart-title').textContent,'桌面登录后启动');
  assert.equal(h.get('row-autostart').hidden,false);
  assert.equal(h.get('row-user-service').hidden,false);
  target.checked=true;
  const pending=target.onchange({target});
  h.take('/api/autostart','POST').resolve(st);
  await pending;
  assert.equal(target.checked,false);
  assert.equal(h.get('toast').textContent,'登录自启状态未确认');
  // Windows/macOS login startup keeps its existing readback, without Linux registration UI.
  for (const os of ['windows','macos']) {
    h.renderState({...st,os});assert.equal(h.get('row-autostart').hidden,false);
    assert.equal(h.get('row-user-service').hidden,true);
    await h.get('btn-refresh-user-service').onclick();await h.get('btn-toggle-user-service').onclick();
    assert.equal(h.pending(),0);
  }
});

const catalogue=(members,now=members[0],delay=0)=>({proxies:{
  Group:{name:'Group',type:'Selector',all:[...members],now},
  ...Object.fromEntries(members.map(name=>[name,{name,type:'Vless',history:delay?[{delay}]:[]}]))
}});
const cards=h=>h.get('proxies-grid').children;
const cardName=card=>card.children[0].children[0].textContent;
const cardBadge=card=>card.children[0].children[1];
const names=h=>cards(h).map(cardName);
const selected=h=>cards(h).filter(x=>x.className.includes(' selected')).map(cardName);
const loadCatalogue=async(h,data)=>{const p=h.refreshProxies();h.take('/api/proxies').resolve(data);await p;};
const nextRequest=async(h,url,method='GET')=>{
  // The prior async POST may need a few promise turns before readback.
  for(let i=0;i<10&&!h.pending();i++) await Promise.resolve();
  return h.take(url,method);
};

test('stale proxy GET cannot restore old profile, and newest same-scope GET wins',async()=>{
  const h=harness();h.renderState(state('a'));
  const a=h.refreshProxies(),ra=h.take('/api/proxies');
  h.renderState(state('b'));
  const b=h.refreshProxies(),rb=h.take('/api/proxies');
  rb.resolve(catalogue(['b-only','same']));await b;
  ra.resolve(catalogue(['a-only','same']));await a;
  assert.deepEqual(names(h),['b-only','same']);
  const old=h.refreshProxies(),ro=h.take('/api/proxies');const latest=h.refreshProxies(),rl=h.take('/api/proxies');
  rl.resolve(catalogue(['fresh']));await latest;
  ro.reject(Error('stale'));await old;
  assert.deepEqual(names(h),['fresh']);
});

test('proxy cards retire during stop and stale click cannot select or test',async()=>{
  const h=harness();h.renderState(state());await loadCatalogue(h,catalogue(['one','two']));
  const old=cards(h)[1],badge=cardBadge(old);
  const stopping=h.get('btn-core-toggle').onclick(),post=h.take('/api/core/stop','POST');
  assert.deepEqual(names(h),[]);assert.equal(h.get('btn-test-all-proxies').disabled,true);
  await old.onclick();await badge.onclick({stopPropagation(){}});assert.equal(h.pending(),0);
  post.resolve(state('a',0,false));await stopping;
  assert.deepEqual(names(h),[]);assert.equal(h.get('proxies-empty').hidden,false);
  await h.refreshProxies();assert.equal(h.pending(),0);
});

test('manual selection reports success only after exact live selected-member readback',async()=>{
  const h=harness();h.renderState(state());await loadCatalogue(h,catalogue(['one','two'],'one'));
  const click=cards(h)[1].onclick(),post=h.take('/api/proxies/select','POST');
  assert.deepEqual(names(h),[]);
  post.resolve({ok:true});const read=await nextRequest(h,'/api/proxies');read.resolve(catalogue(['one','two'],'one'));await click;
  assert.deepEqual(selected(h),['one']);assert.ok(!h.get('toast').textContent.startsWith('已切换'));
  const again=cards(h)[1].onclick(),post2=h.take('/api/proxies/select','POST');
  post2.resolve({ok:true});const read2=await nextRequest(h,'/api/proxies');read2.resolve(catalogue(['one','two'],'two'));await again;
  assert.deepEqual(selected(h),['two']);assert.ok(h.get('toast').textContent.startsWith('已切换'));
});

test('selection response superseded by profile change cannot update or congratulate new profile',async()=>{
  const h=harness();h.renderState(state('a'));await loadCatalogue(h,catalogue(['one','two']));
  const selecting=cards(h)[1].onclick(),oldPost=h.take('/api/proxies/select','POST');
  const switchProfile=h.api('/api/profiles/select',{method:'POST',body:'{}'}),newPost=h.take('/api/profiles/select','POST');
  newPost.resolve(state('b'));h.renderState(await switchProfile);
  // Do not issue a fresh read while either route write is in flight.
  await h.refreshProxies();assert.equal(h.pending(),0);
  oldPost.resolve({ok:true});await selecting;
  assert.equal(h.pending(),0);assert.deepEqual(names(h),[]);
  await loadCatalogue(h,catalogue(['same','b-only']));
  assert.deepEqual(names(h),['same','b-only']);assert.equal(h.pending(),0);
  assert.ok(!h.get('toast').textContent.startsWith('已切换'));
});

test('old single and batch delay cannot color same-name nodes after core switch',async()=>{
  const h=harness();h.renderState(state('a'));await loadCatalogue(h,catalogue(['same','a-only']));
  const single=cardBadge(cards(h)[0]).onclick({stopPropagation(){}}),singlePost=h.take('/api/proxies/delay','POST');
  const batch=h.get('btn-test-all-proxies').onclick(),batchPost=h.take('/api/proxies/delay-group','POST');
  h.renderState(state('b'));await loadCatalogue(h,catalogue(['same','b-only']));
  const freshBatch=h.get('btn-test-all-proxies').onclick(),freshPost=h.take('/api/proxies/delay-group','POST');
  singlePost.resolve({delay:77});batchPost.resolve({results:{same:88}});await Promise.all([single,batch]);
  assert.equal(h.get('btn-test-all-proxies').disabled,true); // stale finally cannot unlock new batch
  assert.equal(cardBadge(cards(h)[0]).textContent,'测速');
  freshPost.resolve({results:{same:33,unexpected:444}});await freshBatch;
  assert.equal(cardBadge(cards(h)[0]).textContent,'33 ms');assert.equal(h.get('btn-test-all-proxies').disabled,false);
  assert.ok(!h.get('toast').textContent.includes('2 个'));
});

test('same-node delay responses use latest request instead of late older result',async()=>{
  const h=harness();h.renderState(state());await loadCatalogue(h,catalogue(['same']));
  const badge=cardBadge(cards(h)[0]);
  const old=badge.onclick({stopPropagation(){}}),first=h.take('/api/proxies/delay','POST');
  const latest=badge.onclick({stopPropagation(){}}),second=h.take('/api/proxies/delay','POST');
  second.resolve({delay:25});await latest;first.resolve({delay:999});await old;
  assert.equal(cardBadge(cards(h)[0]).textContent,'25 ms');
});

test('mode change on same process retires old node read and delay receipt',async()=>{
  const h=harness();h.renderState(state());await loadCatalogue(h,catalogue(['same']));
  const pending=h.refreshProxies(),oldRead=h.take('/api/proxies');
  const old=cardBadge(cards(h)[0]).onclick({stopPropagation(){}}),oldDelay=h.take('/api/proxies/delay','POST');
  const global=state();global.settings.mode='global';h.renderState(global);
  assert.deepEqual(names(h),[]);
  await loadCatalogue(h,catalogue(['same','new-mode']));
  oldRead.resolve(catalogue(['old-mode']));oldDelay.resolve({delay:777});await Promise.all([pending,old]);
  assert.deepEqual(names(h),['same','new-mode']);
  assert.equal(cardBadge(cards(h)[0]).textContent,'测速');
});

test('portable region filter combines search and preserves selected route without writes',async()=>{
  const h=harness();h.renderState(state());
  const data=catalogue(['日本1','美国1','US 日本混合','unknown'],'美国1');
  data.regionModel={version:1,order:['JP','US'],nodes:{
    '日本1':{broad:['JP'],automatic:'JP'},
    '美国1':{broad:['US'],automatic:'US'},
    'US 日本混合':{broad:['JP','US'],automatic:null}
  }};
  await loadCatalogue(h,data);
  assert.equal(h.get('proxy-region').disabled,false);
  assert.deepEqual(h.get('proxy-region').children.map(x=>x.value),['','JP','US']);
  h.get('proxy-region').onchange({target:{value:'JP'}});
  assert.deepEqual(names(h),['日本1','US 日本混合']);
  assert.deepEqual(selected(h),[]);
  assert.equal(h.pending(),0);
  h.get('proxy-search').value='混合';h.get('proxy-search').oninput();
  assert.deepEqual(names(h),['US 日本混合']);
  h.get('proxy-search').value='does-not-exist';h.get('proxy-search').oninput();
  assert.deepEqual(names(h),[]);
  assert.equal(h.get('proxies-empty-title').textContent,'暂无匹配节点');
  h.get('proxy-search').value='';h.get('proxy-search').oninput();
  h.get('proxy-region').onchange({target:{value:''}});
  assert.deepEqual(selected(h),['美国1']);
  assert.equal(h.pending(),0);
});
test('missing or retired region receipt never hides ordinary new catalogue',async()=>{
  const h=harness();h.renderState(state());
  const old=catalogue(['日本1']);old.regionModel={version:1,order:['JP'],nodes:{'日本1':{broad:['JP'],automatic:'JP'}}};
  await loadCatalogue(h,old);h.get('proxy-region').onchange({target:{value:'JP'}});
  const late=h.refreshProxies(),r=h.take('/api/proxies');
  h.renderState(state('b'));
  await loadCatalogue(h,catalogue(['new1','new2']));
  r.resolve(old);await late;
  assert.deepEqual(names(h),['new1','new2']);
  assert.equal(h.get('proxy-region').disabled,true);
  assert.equal(h.get('proxy-region').value,'');
});

const previewState=(running=false)=>({...state('a',0,running),website_preview_available:true});
const probeUrl='https://www.gstatic.com/generate_204';
const countryDraft=(revision='rev1',rows=[{host:'country.example.com',region:'JP',members:['日本2','日本1']}])=>({
  ok:true,draftOnly:true,profileId:'a',revision,status:revision?'current_draft':'none',
  rows,targets:['美国1'],countries:[{id:'JP',members:['日本2','日本1'],authoredProbes:[probeUrl]}],
  healthOptions:[probeUrl],canEdit:true,canPrepare:!!revision&&rows.length===1,editNonce:'edit-'+revision
});
test('preview hidden without feature; country draft and health selection require explicit confirmation',async()=>{
  const h=harness();
  h.renderState(state('a',0,false));
  assert.equal(h.get('website-preview-panel').hidden,true);
  h.renderState(previewState());
  assert.equal(h.get('website-preview-panel').hidden,false);
  assert.equal(h.pending(),0);
  const read=h.get('btn-preview-inspect').onclick();
  h.take('/api/website-preview/inspect','POST').resolve(countryDraft());await read;
  assert.equal(h.get('btn-preview-prepare').disabled,true);
  await h.get('btn-preview-prepare').onclick();
  assert.equal(h.pending(),0);
  h.get('preview-health').value=probeUrl;h.get('preview-health').onchange();
  assert.equal(h.get('btn-preview-prepare').disabled,false);
  const preparing=h.get('btn-preview-prepare').onclick(),request=h.take('/api/website-preview/prepare','POST');
  assert.equal(JSON.parse(request.body).healthUrl,probeUrl);
  request.resolve({ok:true,confirmationRequired:true,applyNonce:'apply-1',profileId:'a',revision:'rev1',
    route:{host:'country.example.com',region:'JP',members:['日本2','日本1']},healthUrl:probeUrl,
    healthIntervalSeconds:300,scope:'current_session_only'});
  await preparing;
  assert.equal(h.pending(),0);assert.equal(h.get('preview-confirmation').hidden,false);
  assert.match(h.get('preview-confirm-text').textContent,/日本2、日本1/);
  const applying=h.get('btn-preview-apply').onclick(),r=h.take('/api/website-preview/apply','POST');
  assert.deepEqual(JSON.parse(r.body),{nonce:'apply-1',confirm:true});
  r.resolve({ok:true,nativeReadback:true,scope:'current_session_only',profileId:'a',revision:'rev1'});
  const status=await nextRequest(h,'/api/website-preview/status','POST');
  status.resolve({ok:true,session:'verified',profileId:'a',revision:'rev1'});
  const refresh=await nextRequest(h,'/api/state');
  refresh.resolve(previewState(true));await applying;
  assert.match(h.get('toast').textContent,/本次会话已验证/);
});
test('country draft saves exact typed target, rejects mismatched confirmation, no auto request',async()=>{
  const h=harness();h.renderState(previewState());
  const read=h.get('btn-preview-inspect').onclick();h.take('/api/website-preview/inspect','POST').resolve(countryDraft(null,[]));await read;
  h.get('preview-host').value='country.example.com';h.get('preview-kind').value='country';h.get('preview-kind').onchange();
  h.get('preview-target').value='JP';h.get('btn-preview-add').onclick();
  assert.equal(h.get('btn-preview-inspect').disabled,true);
  const saving=h.get('btn-preview-save').onclick(),save=h.take('/api/website-preview/save','POST');
  assert.deepEqual(JSON.parse(save.body).rows,[{host:'country.example.com',region:'JP'}]);
  save.resolve({ok:true,draftOnly:true,revision:'rev1'});
  const readback=await nextRequest(h,'/api/website-preview/inspect','POST');
  readback.resolve(countryDraft());await saving;
  assert.match(h.get('preview-status').textContent,/尚未应用/);
  h.get('preview-health').value=probeUrl;h.get('preview-health').onchange();
  const preparing=h.get('btn-preview-prepare').onclick(),req=h.take('/api/website-preview/prepare','POST');
  req.resolve({ok:true,confirmationRequired:true,applyNonce:'bad',profileId:'a',revision:'rev1',
    route:{host:'country.example.com',region:'JP',members:['日本2','美国1']},healthUrl:probeUrl,scope:'current_session_only'});
  await preparing;
  assert.equal(h.get('preview-confirmation').hidden,true);
  await h.get('btn-preview-apply').onclick();
  assert.equal(h.pending(),0);
});

test('only current verified preview country group is hidden; ordinary and stale-prefix groups remain',async()=>{
  const h=harness();h.renderState(state());
  const data=catalogue(['日本1']);
  data.proxies['LXSEEK-COUNTRY-JP-verified']={name:'LXSEEK-COUNTRY-JP-verified',type:'Fallback',all:['日本1'],now:'日本1'};
  data.proxies['LXSEEK-COUNTRY-JP-authored']={name:'LXSEEK-COUNTRY-JP-authored',type:'Fallback',all:['日本1'],now:'日本1'};
  data.previewProtectedGroup='LXSEEK-COUNTRY-JP-verified';
  await loadCatalogue(h,data);
  assert.deepEqual(h.get('group-select').children.map(x=>x.value),['Group','LXSEEK-COUNTRY-JP-authored']);
  const late=h.refreshProxies(),r=h.take('/api/proxies');h.renderState(state('b'));
  const fresh=catalogue(['日本1']);
  fresh.proxies['LXSEEK-COUNTRY-JP-verified']={name:'LXSEEK-COUNTRY-JP-verified',type:'Fallback',all:['日本1'],now:'日本1'};
  await loadCatalogue(h,fresh);r.resolve(data);await late;
  assert.deepEqual(h.get('group-select').children.map(x=>x.value),['Group','LXSEEK-COUNTRY-JP-verified']);
});

test('stale draft cannot silently rebind retained route; explicit reselection required',async()=>{
  const h=harness();h.renderState(previewState());
  const read=h.get('btn-preview-inspect').onclick();
  h.take('/api/website-preview/inspect','POST').resolve({...countryDraft(),status:'source_changed',canPrepare:false});
  await read;
  h.get('preview-host').value='new.example.com';h.get('preview-kind').value='node';h.get('preview-kind').onchange();
  h.get('preview-target').value='美国1';h.get('btn-preview-add').onclick();
  await h.get('btn-preview-save').onclick();
  assert.equal(h.pending(),0);assert.match(h.get('preview-status').textContent,/重新选择/);
  h.get('preview-host').value='country.example.com';h.get('preview-kind').value='country';h.get('preview-kind').onchange();
  h.get('preview-target').value='JP';h.get('btn-preview-add').onclick();
  const saving=h.get('btn-preview-save').onclick(),req=h.take('/api/website-preview/save','POST');
  assert.ok(JSON.parse(req.body).reselectedHosts.includes('country.example.com'));
  req.resolve({ok:true,draftOnly:true,revision:'rev2'});
  const readback=await nextRequest(h,'/api/website-preview/inspect','POST');
  readback.resolve(countryDraft('rev2',[{host:'country.example.com',region:'JP',members:['日本2','日本1']},{host:'new.example.com',target:'美国1'}]));
  await saving;
  assert.match(h.get('preview-status').textContent,/尚未应用/);
});

test('global mode displays GLOBAL first and rule mode hides it',async()=>{
  const h=harness();
  const data={proxies:{
    Group:{name:'Group',type:'Selector',all:['one'],now:'one'},
    GLOBAL:{name:'GLOBAL',type:'Selector',all:['one','DIRECT'],now:'one'},
    one:{name:'one',type:'Vless',history:[]},
    DIRECT:{name:'DIRECT',type:'Direct',history:[]},
  }};
  h.renderState(state('a',0,true));
  await loadCatalogue(h,data);
  assert.deepEqual(h.get('group-select').children.map(x=>x.value),['Group']);
  const global=state('a',0,true);global.settings.mode='global';
  h.renderState(global);
  await loadCatalogue(h,data);
  assert.deepEqual(h.get('group-select').children.map(x=>x.value),['GLOBAL','Group']);
});

test('automatic group cards are read-only and never POST /api/proxies/select',async()=>{
  const h=harness();h.renderState(state('a',0,true));
  const data={proxies:{
    Auto:{name:'Auto',type:'URLTest',all:['n1','n2'],now:'n1'},
    n1:{name:'n1',type:'Vless',history:[]},
    n2:{name:'n2',type:'Vless',history:[]},
  }};
  await loadCatalogue(h,data);
  assert.match(h.get('group-type-badge').textContent,/只读/);
  assert.ok(cards(h)[1].className.includes('readonly'));
  await cards(h)[1].onclick();
  assert.equal(h.pending(),0);
  assert.match(h.get('toast').textContent,/自动选择/);
});

test('same-scope select preserves measured nodeDelays while mode/profile switch clears them',async()=>{
  const h=harness();h.renderState(state('a',0,true));
  await loadCatalogue(h,catalogue(['one','two'],'one'));
  const delayReq=cardBadge(cards(h)[0]).onclick({stopPropagation(){}});
  h.take('/api/proxies/delay','POST').resolve({delay:42});
  await delayReq;
  assert.equal(cardBadge(cards(h)[0]).textContent,'42 ms');

  const sel=cards(h)[1].onclick(),post=h.take('/api/proxies/select','POST');
  assert.deepEqual(names(h),[]);
  post.resolve({ok:true});
  const read=await nextRequest(h,'/api/proxies');
  read.resolve(catalogue(['one','two'],'two'));
  await sel;
  assert.equal(cardBadge(cards(h)[0]).textContent,'42 ms');

  h.renderState(state('b',0,true));
  await loadCatalogue(h,catalogue(['one','two'],'one'));
  assert.equal(cardBadge(cards(h)[0]).textContent,'测速');
});

test('rules capability note stays truthful when website preview is disabled',()=>{
  const h=harness();
  h.renderState(state('a',0,false));
  const note=h.get('rules-capability-note').textContent;
  assert.match(note,/PROCESS-NAME/);
  assert.match(note,/本地分流规则/);
});

test('active node card renders active_route from state and clears when stopped or direct',()=>{
  const h=harness();
  const running=state('a',0,true);
  running.active_route={
    group:'节点选择',
    node:'自动选择',
    leaf_node:'日本节点1',
    node_type:'Vless',
    delay:55,
    region:'JP',
    regions:['JP','US'],
    nodes_count:12,
  };
  h.renderState(running);
  assert.equal(h.get('home-active-group').textContent,'节点选择');
  assert.equal(h.get('home-active-node').textContent,'日本节点1');
  assert.match(h.get('home-active-meta').textContent,/经 自动选择/);
  assert.match(h.get('home-active-meta').textContent,/Vless/);
  assert.match(h.get('home-active-meta').textContent,/12 个节点/);
  assert.equal(h.get('home-active-region').hidden,false);
  assert.equal(h.get('home-active-delay').textContent,'55 ms');
  assert.equal(h.get('home-active-delay').hidden,false);

  const direct=state('a',0,true);
  direct.settings.mode='direct';
  h.renderState(direct);
  assert.match(h.get('home-active-node').textContent,/直连模式/);
  assert.equal(h.get('home-active-region').hidden,true);
  assert.equal(h.get('home-active-delay').hidden,true);

  h.renderState(state('a',0,false));
  assert.equal(h.get('home-active-node').textContent,'未连接');
  assert.equal(h.get('home-active-region').hidden,true);
  assert.equal(h.get('home-active-delay').hidden,true);
});

test('traffic sparkline updates polyline points and clears on stop',()=>{
  const h=harness();
  const attrs=new Map();
  const track=id=>{
    const el=h.get(id);
    el.setAttribute=(k,v)=>attrs.set(id+':'+k,v);
  };
  track('spark-down');track('spark-up');
  h.renderState(state('a',100,true));
  h.renderState(state('a',250,true));
  assert.match(attrs.get('spark-down:points')||'',/^0\.0,\d+\.\d+ 120\.0,\d+\.\d+$/);
  assert.match(attrs.get('spark-up:points')||'',/^0\.0,\d+\.\d+ 120\.0,\d+\.\d+$/);
  h.renderState(state('a',0,false));
  assert.equal(attrs.get('spark-down:points'),'');
  assert.equal(attrs.get('spark-up:points'),'');
});

test('core log keyword filter narrows displayed lines without hiding raw state',()=>{
  const h=harness();
  const st=state('a',0,false);
  st.core.logs=['[INFO] started','[WARN] timeout connecting','[ERROR] tun permission denied'];
  h.renderState(st);
  assert.equal(h.get('core-logs').textContent.split('\n').length,3);
  h.get('log-search').value='TUN';
  h.get('log-search').oninput();
  assert.equal(h.get('core-logs').textContent,'[ERROR] tun permission denied');
  h.get('log-search').value='nomatch-xyz';
  h.get('log-search').oninput();
  assert.equal(h.get('core-logs').textContent,'无匹配日志');
});

test('globe model populates from state.active_route without extra /api/proxies fetch',()=>{
  const elements=new Map(); const requests=[];
  const get=id=>{if(!elements.has(id))elements.set(id,new El());return elements.get(id);};
  const context=vm.createContext({
    window:{__LXSEEK_TOKEN__:'fixture-only'},
    document:{getElementById:get,createElement:()=>new El(),querySelectorAll:()=>[],documentElement:new El()},
    console, setTimeout:()=>0, clearTimeout(){}, setInterval(){throw Error('unexpected timer');},
    fetch(url,opts){return new Promise((resolve,reject)=>requests.push({url,method:opts.method||'GET',resolve,reject}));},
  });
  const src=fs.readFileSync(path.join(__dirname,'desktop.js'),'utf8');
  const marker='  pollTelemetry();\n  refreshProfiles();\n  setInterval(';
  const i=src.lastIndexOf(marker);
  vm.runInContext(src.slice(0,i)+'  globalThis.__test={renderState};\n})();',context);
  let captured=null;
  context.window.__LXSEEK_ATTACH_GLOBE__(model=>({
    element:{dataset:{texture:'ready'}},
    update(m){captured=m;},
  }));
  const st=state('a',10,true);
  st.active_route={group:'Proxy',node:'JP-1',leaf_node:'JP-1',node_type:'Vless',delay:30,region:'JP',regions:['JP','SG','US'],nodes_count:3};
  context.__test.renderState(st);
  assert.equal(requests.length,0);
  assert.equal(captured.connected,true);
  assert.deepEqual(Array.from(captured.proxies.regions.map(r=>r.id)),['JP','SG','US']);
  assert.equal(captured.proxies.selected,'JP-1');
  assert.equal(captured.proxies.rows.length,3);
});

test('subscription import sends explicit transport instead of saved default',async()=>{
  const h=harness();
  const st=state('a');st.settings.use_proxy_for_sub=false;h.renderState(st);
  const choice=h.get('import-url-use-proxy');
  assert.equal(choice.checked,false);
  h.get('import-url-input').value='https://fixture.invalid/subscription';
  choice.checked=true;
  const pending=h.get('btn-import-url').onclick(),request=h.take('/api/profiles/import','POST');
  assert.deepEqual(JSON.parse(request.body),{name:'',url:'https://fixture.invalid/subscription',use_proxy:true});
  request.reject(Error('fixture local proxy unavailable'));await pending;
});
test('state refresh cannot overwrite a deliberately selected direct import path',async()=>{
  const h=harness();const st=state('a');st.settings.use_proxy_for_sub=true;h.renderState(st);
  const choice=h.get('import-url-use-proxy');assert.equal(choice.checked,true);
  choice.checked=false;choice.onchange();
  h.renderState(st);assert.equal(choice.checked,false);
  h.get('import-url-input').value='https://fixture.invalid/subscription';
  const pending=h.get('btn-import-url').onclick(),request=h.take('/api/profiles/import','POST');
  assert.deepEqual(JSON.parse(request.body),{name:'',url:'https://fixture.invalid/subscription',use_proxy:false});
  assert.equal(h.get('btn-import-url').disabled,true);
  await h.get('btn-import-url').onclick();assert.equal(h.pending(),0);
  request.reject(Error('fixture direct import failed'));await pending;
  assert.equal(choice.checked,false);assert.equal(h.get('btn-import-url').disabled,false);
});
test('successful subscription import resets new form to saved direct default',async()=>{
  const h=harness(), st=state('a');st.settings.use_proxy_for_sub=false;h.renderState(st);
  const choice=h.get('import-url-use-proxy');choice.checked=true;choice.onchange();
  h.get('import-url-input').value='https://fixture.invalid/subscription';
  const pending=h.get('btn-import-url').onclick(),request=h.take('/api/profiles/import','POST');
  assert.equal(JSON.parse(request.body).use_proxy,true);
  request.resolve({});
  await new Promise(setImmediate);
  h.take('/api/state').resolve(st);
  await new Promise(setImmediate);
  h.take('/api/profiles').resolve({profiles:[],active_profile_id:null});
  await pending;
  assert.equal(h.get('import-url-input').value,'');
  assert.equal(choice.checked,false);
  assert.equal(h.get('btn-import-url').disabled,false);
  h.get('import-url-input').value='https://fixture.invalid/next';
  const next=h.get('btn-import-url').onclick(),nextRequest=h.take('/api/profiles/import','POST');
  assert.equal(JSON.parse(nextRequest.body).use_proxy,false);
  nextRequest.reject(Error('fixture failure'));await next;
});
