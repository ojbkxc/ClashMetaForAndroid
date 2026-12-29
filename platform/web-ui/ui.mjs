import { availablePages, canReadRoutes, filterProxies, formatBytes, PAGE_SIZE,
         statusText, usagePercent, rankingProgress } from "./model.mjs";
import {createHomeGlobe} from "./globe-view.mjs";

const TEXT={home:"概览",proxies:"代理",profiles:"订阅",tools:"工具",routes:"分流管理",settings:"界面设置"};
const HOST={linux_headless:"Linux 本机服务",linux_desktop:"Linux 桌面宿主",windows_desktop:"Windows 桌面宿主",macos_desktop:"macOS 桌面宿主",android_module:"Android 模块宿主"};
const DIAG={engine:"核心",configuration:"配置",permission:"权限",cleanup:"资源清理",system_proxy:"系统代理",module:"模块状态"};
const DIAG_STATE={verified:"已验证",pending:"待确认",failed:"异常",unknown:"未知",unavailable:"当前不可用"};
const ROUTE_STATE={configured:"已设置",pending:"待载入",applied:"已载入",reselect:"需重新选择",unknown:"未验证"};
const PROFILE_STATE={valid:"已校验",pending:"待校验",failed:"校验失败",unknown:"未验证"};
const ICON={
 home:["M3 10 12 3l9 7v10a1 1 0 0 1-1 1h-5v-7H9v7H4a1 1 0 0 1-1-1Z"],
 proxies:["M4 5h16M4 12h16M4 19h16","M8 3v4M16 10v4M8 17v4"],
 profiles:["M6 3h9l4 4v14H6z","M14 3v5h5M9 12h7M9 16h7"],
 tools:["M4 6h16M6 12h12M4 18h16","M8 4v4M16 10v4M10 16v4"],
 settings:["M12 8a4 4 0 1 0 0 8 4 4 0 0 0 0-8Z","M12 2v3m0 14v3M2 12h3m14 0h3M5 5l2 2m10 10 2 2M19 5l-2 2M7 17l-2 2"],
 routes:["M4 12h5c4 0 2-6 6-6h5m-3-3 3 3-3 3M9 12c4 0 2 6 6 6h5m-3-3 3 3-3 3"],
 search:["M15 15l5 5","M4 10a6 6 0 1 0 12 0 6 6 0 0 0-12 0Z"],
 back:["M15 4l-8 8 8 8"],
 check:["m4 12 5 5 11-11"],
 info:["M12 11v5m0-8v.1","M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Z"],
 power:["M12 3v9","M7 5.5a8.5 8.5 0 1 0 10 0"],
 arrow:["M9 5l7 7-7 7"],
};
function node(tag,classes,text) {
 const el=document.createElement(tag);
 if(classes)el.className=classes;
 if(text!==undefined)el.textContent=text;
 return el;
}
function icon(name) {
 const svg=document.createElementNS("http://www.w3.org/2000/svg","svg");
 svg.setAttribute("viewBox","0 0 24 24"); svg.setAttribute("class","icon");svg.setAttribute("aria-hidden","true");
 for(const d of ICON[name]??ICON.info) {
  const p=document.createElementNS(svg.namespaceURI,"path"); p.setAttribute("d",d); svg.append(p);
 }
 return svg;
}
function button(text,classes,fn,glyph) {
 const b=node("button",classes); b.type="button";
 if(glyph)b.append(icon(glyph));
 if(text)b.append(node("span",null,text));
 b.addEventListener("click",fn); return b;
}
function empty(title,body){
 const el=node("section","empty");el.append(node("h2",null,title),node("p","small",body));return el;
}
function section(title,child) {
 const el=node("section","surface");el.append(node("h2",null,title),child);return el;
}
function row(name,value,detail) {
 const el=node("div","row"), main=node("div","row-main");
 main.append(node("h3",null,name));
 if(detail)main.append(node("p","small",detail));
 el.append(main);if(value)el.append(node("span","small row-tail",value));return el;
}
function chip(text,selected,fn) {
 const b=button(null,"chip-hit",fn); b.setAttribute("aria-pressed",String(selected)); b.append(node("span","chip",text));return b;
}
function createSearch(label,onInput) {
 const box=node("label","search"), input=node("input");
 input.type="search";input.maxLength=160;input.placeholder=label;input.setAttribute("aria-label",label);
 input.autocomplete="off";input.spellcheck=false;
 input.addEventListener("input",()=>onInput(input.value));box.append(icon("search"),input);
 return {box,input};
}
function home(model, navigate) {
 const out=node("div","home-grid");
 const left=node("div","surface"), right=node("div","surface");
 const status=statusText(model),card=node("section","card status-card");
 card.append(node("p","eyebrow",model.connected?HOST[model.host]:"本机管理 · 只读界面"));
 const layout=node("div","status-layout"),globe=createHomeGlobe(model),body=node("div","status-body");
 body.append(node("h2","status-head",status.label),node("p","small",status.description),
   node("p","small globe-disclaimer","地区标签示意 · 不代表实际出口"));
 layout.append(globe.element,body);card.append(layout);
 if(model.status?.writePending)card.append(node("p","notice","宿主操作尚未确认。"));
 if(!model.connected)card.append(node("p","notice","当前不能启动、停止或修改配置。接入受支持的本机管理服务后才会提供真实信息。"));
 else card.append(node("p","small","此界面仅展示宿主回执，不提供启动、停止或修改操作。"));
 left.append(card);
 if(model.connected && model.status.state==="ready"){
  const mode=node("section","card");
  mode.append(node("h2",null,"当前模式"),node("div","metric",model.status.mode?({rule:"规则",global:"全局"}[model.status.mode]):"—"));
  left.append(mode);
 }
 if(model.proxies){
  const selected=model.proxies.rows.find(x=>x.id===model.proxies.selected),route=node("section","card");
  route.append(node("h2",null,selected?.kind==="group"?"当前组选择":"当前节点"),node("div","metric",selected?.name??"—"));
  route.append(button("查看代理","btn",()=>navigate("proxies"),"arrow"));left.append(route);
 }
 if(model.traffic){
  const stats=node("div","stats");
  for(const [name,value] of [["累计上传",model.traffic.upload],["累计下载",model.traffic.download]]){
   const stat=node("div","stat");stat.append(node("span","small",name),node("span","metric",formatBytes(value)));stats.append(stat);
  }
  right.append(section("流量",stats));
 }
 if(model.profiles){
  const active=model.profiles.rows.find(r=>r.id===model.profiles.active);
  const p=node("section","card");
  p.append(node("h2",null,"订阅"),node("div","metric",active?.plan??active?.name??"—"));
  if(active?.usage)appendUsage(p,active.usage);
  p.append(button("查看订阅","btn",()=>navigate("profiles"),"arrow"));right.append(p);
 }
 if(model.ranking)right.append(trafficRanking(model.ranking));
 if(!right.children.length)right.append(empty("暂无可验证数据","没有可用的节点、订阅或流量快照。未知状态不会显示为已连接或零流量。"));
 out.append(left,right);return {element:out,dispose:globe.dispose};
}
function trafficRanking(ranking) {
 const categories=[["applications","应用"],["websites","网站"],["nodes","节点"]];
 let category=categories.find(([key])=>ranking[key].length)?.[0],expanded=false;
 const card=node("section","card traffic-rank");
 card.append(node("h2",null,"流量排行"),node("p","small","活跃连接快照 · 非累计流量"));
 if(!ranking.complete)card.append(node("p","small","仅显示部分已观测数据"));
 const tabs=node("div","rank-tabs");tabs.setAttribute("role","group");tabs.setAttribute("aria-label","排行分类");
 const list=node("div","rank-list"),more=button("查看更多","btn rank-more",()=>{
   expanded=!expanded;renderRows();
 });
 const moreCaption=more.querySelector("span");more.setAttribute("aria-expanded","false");
 function renderTabs(){
  tabs.replaceChildren();
  for(const [key,caption] of categories)tabs.append(chip(caption,category===key,()=>{
   category=key;expanded=false;renderTabs();renderRows();
   [...tabs.children].find(b=>b.getAttribute("aria-pressed")==="true")?.focus();
  }));
 }
 function renderRows(){
  list.replaceChildren();
  const rows=ranking[category];
  if(!rows.length)list.append(node("p","small","该类别暂无可验证流量"));
  for(const r of rows.slice(0,expanded?20:3)){
   const row=node("div","rank-row"),top=node("div","rank-heading");
   const heading=node("h3",null,r.name??"未知或未公开");
   // Preserve the full text for assistive technology and desktop hover
   // while visually limiting an unusually long reviewed label.
   if(r.name!==null)heading.title=r.name;
   top.append(heading);
   const bytes=node("span","small rank-bytes","↑ "+formatBytes(r.upload)+"　↓ "+formatBytes(r.download));
   bytes.setAttribute("aria-label","上传 "+formatBytes(r.upload)+"，下载 "+formatBytes(r.download));
   const bar=node("progress");bar.max=1000;bar.value=rankingProgress(r,rows[0]);
   bar.setAttribute("aria-label","相对于本类别最大记录");
   row.append(top,bytes,bar);list.append(row);
  }
  more.hidden=rows.length<=3;moreCaption.textContent=expanded?"收起":"查看更多";
  more.setAttribute("aria-expanded",String(expanded));
 }
 card.append(tabs,list,more);renderTabs();renderRows();return card;
}
function appendUsage(container,usage) {
 const {label,bar}=usagePercent(usage),line=node("div","progress-line");
 line.append(node("span","small",formatBytes(usage.used)+" / "+formatBytes(usage.total)),node("span","small",label));
 const p=node("progress");p.max=100;p.value=bar;p.setAttribute("aria-label","已使用流量 "+label);
 container.append(line,p);
}
function proxies(model,navigate){
 const out=node("div","surface");
 const sub=node("div","control-row");
 if(model.status.state==="ready"){
  sub.append(node("span","badge","当前模式："+(model.status.mode?({rule:"规则",global:"全局"}[model.status.mode]):"未知")));
 }
 if(canReadRoutes(model))sub.append(button("分流","btn strong",()=>navigate("routes"),"routes"));
 if(sub.children.length)out.append(sub);
 if(!model.proxies){out.append(empty("暂无可验证代理配置","等待宿主返回当前订阅的代理目录。"));return out;}
 let query="",region="all",page=0;
 const search=createSearch("搜索节点或协议",v=>{query=v;page=0;renderResults();});
 out.append(search.box);
 const chips=node("div","chips region-chips");chips.setAttribute("role","group");chips.setAttribute("aria-label","地区筛选");
 const count=node("p","small");count.setAttribute("aria-live","polite");
 const list=node("div","node-grid"), pager=node("div","pagination");
 const clear=button("清空筛选","btn",()=>{
  query="";region="all";page=0;search.input.value="";renderChips();renderResults();search.input.focus();
 });
 function renderChips(){
  chips.replaceChildren();
  for(const r of [{id:"all",label:"全部"},...model.proxies.regions]){
   const label=r.label+(r.count===undefined?"":" "+r.count);
   chips.append(chip(label,region===r.id,()=>{region=r.id;page=0;renderChips();renderResults();
    const active=[...chips.children].find(b=>b.getAttribute("aria-pressed")==="true");active?.focus();}));
  }
 }
 function renderResults(){
  const result=filterProxies(model,region,query), maxPage=Math.max(0,Math.ceil(result.length/PAGE_SIZE)-1);
  page=Math.min(page,maxPage);count.textContent="共 "+result.length+" 项 · 只读";
  clear.hidden=region==="all" && !query;
  list.replaceChildren();pager.replaceChildren();
  if(!result.length){list.className="surface";list.append(empty("没有匹配的节点","可清空搜索或地区筛选。"));return;}
  list.className="node-grid";
  for(const n of result.slice(page*PAGE_SIZE,(page+1)*PAGE_SIZE)){
   const selected=n.id===model.proxies.selected, card=node("article","node-card"+(selected?" selected":""));
   const title=node("div","node-name-row");title.append(node("h3",null,n.name));
   if(selected){title.append(icon("check"));card.setAttribute("aria-label",n.name+"，当前选择");}
   const detail=node("div","node-detail");
   if(n.kind==="group")detail.append(node("span","small","代理组"));
   else if(n.protocol)detail.append(node("span","small",n.protocol));
   if(n.latency){
    const latency=node("span","latency",n.latency.ms+"ms");
    latency.setAttribute("aria-label",(n.latency.kind==="entrance"?"入口延迟":"网站访问耗时")+" "+n.latency.ms+" 毫秒");
    latency.title=n.latency.kind==="entrance"?"入口延迟":"网站访问耗时";
    detail.append(latency);
   }
   card.append(title,detail);list.append(card);
  }
  if(maxPage>0){
   const previous=button("上一页","btn",()=>{page--;renderResults();pager.querySelector("button:not(:disabled)")?.focus();});
   previous.disabled=page===0;
   const next=button("下一页","btn",()=>{page++;renderResults();pager.querySelector("button:not(:disabled)")?.focus();});
   next.disabled=page===maxPage;
   pager.append(previous,node("span","small",(page+1)+" / "+(maxPage+1)),next);
  }
 }
 const control=node("div","control-row");control.append(chips,clear);
 out.append(control,count,list,pager);renderChips();renderResults();return out;
}
function profiles(model) {
 const out=node("div","surface");out.append(node("p","small","只读配置目录。修改与导入由受支持的本机宿主完成。"));
 if(!model.profiles?.rows.length){out.append(empty("暂无订阅","等待本机宿主提供已验证的配置目录。"));return out;}
 for(const r of model.profiles.rows){
  const card=node("article","card"),heading=node("div","section-title");
  heading.append(node("h3",null,r.plan??r.name),node("span","badge",r.id===model.profiles.active?"当前载入":PROFILE_STATE[r.validation]));
  card.append(heading);
  if(r.plan)card.append(node("p","small",r.name));
  if(r.usage)appendUsage(card,r.usage);
  out.append(card);
 }
 return out;
}
function routes(model) {
 const out=node("div","surface");
 out.append(node("p","small","仅规则模式。原订阅规则优先；已载入不代表实际命中。这是只读信息。"));
 if(!canReadRoutes(model)||!model.routes?.length){out.append(empty("暂无可验证的分流记录","尚无宿主可提供的本地规则快照。"));return out;}
 let kind="all",query="";
 const search=createSearch("搜索服务或已选线路",v=>{query=v;render();});
 const chips=node("div","chips"),list=node("div","card");
 chips.setAttribute("role","group");chips.setAttribute("aria-label","规则类型");
 function render(){
  list.replaceChildren();const q=query.trim().toLocaleLowerCase();
  const filtered=model.routes.filter(r=>(kind==="all"||r.kind===kind)&&(!q||(r.name+" "+(r.target??"")).toLocaleLowerCase().includes(q)));
  if(!filtered.length)list.append(node("p","small","暂无匹配的规则"));
  for(const r of filtered)list.append(row(r.name,ROUTE_STATE[r.state],(r.kind==="website"?"网站":"应用")+" · "+(r.target??"路线未确认")));
 }
 function renderChips(){
  chips.replaceChildren();
  for(const [k,label] of [["all","全部"],["website","网站"],["application","应用"]])
   chips.append(chip(label,kind===k,()=>{kind=k;renderChips();render();[...chips.children].find(b=>b.getAttribute("aria-pressed")==="true")?.focus();}));
 }
 out.append(search.box,chips,list);renderChips();render();return out;
}
function tools(model) {
 const out=node("div","surface");
 out.append(node("p","small","仅显示当前宿主的有界诊断摘要；不提供原始日志、文件或系统命令。"));
 if(!model.diagnostics?.length){out.append(empty("暂无诊断结果","没有可信诊断快照。"));return out;}
 const card=node("div","card");
 for(const r of model.diagnostics)card.append(row(DIAG[r.kind],DIAG_STATE[r.state]));
 out.append(card);return out;
}
function settings(theme,setTheme){
 const out=node("div","surface"), card=node("div","card"),choices=node("div","chips");
 card.append(node("h2",null,"外观"),node("p","small","仅影响本页，不会修改系统、网络或宿主设置。"));
 choices.setAttribute("role","group");choices.setAttribute("aria-label","选择外观");
 function render(){
  choices.replaceChildren();
  for(const [id,text] of [["system","跟随系统"],["light","浅色"],["dark","深色"]]){
   choices.append(chip(text,theme===id,()=>{theme=id;setTheme(id);render();[...choices.children].find(b=>b.getAttribute("aria-pressed")==="true")?.focus();}));
  }
 }
 card.append(choices);out.append(card);render();return out;
}
/**
 * This local renderer uses only static local artwork, no host I/O. Tests import it from a separate fixture
 * entry. Production calls it only with OFFLINE and never exposes a global
 * bridge, query switch or programmable command.
 */
export function mountWorkspace(root,model,{fixture=false}={}){
 let page="home",parent="home",theme="system",releasePage=()=>{};
 const shell=node("div","shell"),header=node("header","toolbar"),main=node("main","main");
 main.id="main-content";main.tabIndex=-1;
 const nav=node("nav","nav");nav.setAttribute("aria-label","页面导航");
 const skip=node("a","skip","跳到主要内容");skip.href="#main-content";
 const title=node("h1"),headInner=node("div","toolbar-inner"),headTitle=node("div","toolbar-title");
 const back=button(null,"icon-button",()=>navigate(parent),"back");back.setAttribute("aria-label","返回");
 const config=button(null,"icon-button",()=>{if(page!=="settings")navigate("settings");},"settings");config.setAttribute("aria-label","界面设置");
 headTitle.append(back,title);headInner.append(headTitle,config);header.append(headInner);
 if(fixture){const banner=node("div","fixture","合成设计预览 · 所有数据均为测试样本，不代表真实服务");banner.setAttribute("role","status");header.append(banner);}
 const content=node("div","content");main.append(content);
 shell.append(header,main,nav);root.replaceChildren(skip,shell);
 function allowed(next){return availablePages(model).includes(next)||next==="settings"||(next==="routes"&&canReadRoutes(model));}
 function updateNav(){
  nav.replaceChildren();const brand=node("div","sidebar-brand");
  const mark=node("img","sidebar-brand-mark");mark.src=new URL("./brand-logo.png",import.meta.url).href;mark.alt="";mark.width=36;mark.height=36;
  brand.append(mark,node("h2",null,"本机网络管理"),node("p","small","统一只读界面"));nav.append(brand);
  for(const id of availablePages(model)){
   const b=button(TEXT[id],"nav-btn",()=>navigate(id),id);
   if(page===id || (id==="proxies"&&page==="routes"))b.setAttribute("aria-current","page");
   nav.append(b);
  }
 }
 function setTheme(id){theme=id;if(id==="system")delete document.documentElement.dataset.theme;
  else document.documentElement.dataset.theme=id;}
 function paint(){
  releasePage();releasePage=()=>{};
  title.textContent=TEXT[page];back.hidden=!["settings","routes"].includes(page);config.hidden=page==="settings";
  switch(page){
   case "home":{const rendered=home(model,navigate);content.replaceChildren(rendered.element);releasePage=rendered.dispose;break;}
   case "proxies":content.replaceChildren(proxies(model,navigate));break;
   case "profiles":content.replaceChildren(profiles(model));break;
   case "routes":content.replaceChildren(routes(model));break;
   case "tools":content.replaceChildren(tools(model));break;
   case "settings":content.replaceChildren(settings(theme,setTheme));break;
  }
  updateNav();
 }
 function navigate(next){
  if(next===page||!allowed(next))return;
  if(next==="settings")parent=page==="routes"?"proxies":page;
  else if(next==="routes")parent="proxies";
  page=next;paint();main.scrollTop=0;main.focus({preventScroll:true});
 }
 paint();
 return ()=>{releasePage();releasePage=()=>{};};
}
