// Optional Web presentation. Do not import from the production entry until an
// authenticated host exposes the verified capability. No transport or writes.
import {pluginStatus,PERMISSION_TEXT,PluginPageSession} from "./plugin-model.mjs";
import {PluginTransferSession,TRANSFER_TEXT} from "./plugin-transfer-model.mjs";
const STATUS=Object.freeze({
 available:"可安装",unavailable:"当前不可用",installed_inactive:"已安装 · 未启用",
 disabled:"已停用",installed_metadata_only:"已安装 · 尚无使用宿主",starting:"等待启用确认",active:"已启用",
 failed:"启用异常",unverified:"状态未验证",needs_recovery:"需要恢复检查",
});
const KIND=Object.freeze({data_pack:"数据扩展",core_wasm:"执行扩展"});
const ACTION=Object.freeze({install:"安装",update:"更新",enable:"启用",disable:"停用",remove:"移除扩展"});
function el(tag,cls,text){
 const n=document.createElement(tag);
 if(cls)n.className=cls;
 if(text!==undefined)n.textContent=text;
 return n;
}
function btn(text,cls,callback){
 const n=el("button",cls,text);n.type="button";n.addEventListener("click",callback);return n;
}
function line(label,value){
 const row=el("div","plugin-detail-row");row.append(el("span","small",label),el("span","plugin-value",value));return row;
}
function humanSize(bytes){
 const b=Number(bytes);return b>=1048576?(b/1048576).toFixed(2)+" MiB":b>=1024?(b/1024).toFixed(1)+" KiB":b+" B";
}
function packageBlock(pkg,title){
 const node=el("section","plugin-package");
 node.append(el("h3",null,title),line("类型",KIND[pkg.kind]),line("接口版本",pkg.abi),line("版本",pkg.version),line("签名者",pkg.signer_id),
  line("包大小",humanSize(pkg.bytes)));
 const digests=el("details","plugin-digests");digests.append(el("summary",null,"验证摘要（SHA-256）"),line("包 SHA-256",pkg.pack_sha),line("清单 SHA-256",pkg.manifest_sha));
 const list=el("ul","plugin-permissions");
 if(!pkg.capabilities.length)list.append(el("li",null,pkg.kind==="data_pack"?"静态数据，不授予执行权限":"未声明额外能力"));
 else for(const c of pkg.capabilities)list.append(el("li",null,(pkg.required_capabilities.includes(c)?"必需 · ":"可选 · ")+PERMISSION_TEXT[c]));
 node.append(el("h3",null,"声明的能力"),list,digests);return node;
}
function message(text){const p=el("p","notice",text);p.setAttribute("role","status");return p;}
export function createPluginCenter({session,onReview=null,preview=false,transferSession=null,onTransferReview=null}={}){
 if(!(session instanceof PluginPageSession) || (onReview!==null && typeof onReview!=="function") ||
    (preview && onReview!==null) || (transferSession!==null && !(transferSession instanceof PluginTransferSession)) ||
    (onTransferReview!==null && (typeof onTransferReview!=="function" || !transferSession || preview)))throw new TypeError("invalid optional extension presentation");
 const root=el("section","plugin-center");
 root.setAttribute("aria-label","可选扩展");
 let tab="installed", query="", selected=null, currentPlan=null, reviewRevision=null,
     retired=false, submitting=false, focusSource=null, hostMessage="", wasVisible=false, submittedPlan=null, submittedTransfer=null;
 const title=el("header","plugin-heading"),tabs=el("div","plugin-tabs"),
       search=el("input","plugin-search"), list=el("div","plugin-list"), detail=el("aside","plugin-detail"),
       stack=el("div","plugin-panel"), status=el("div","plugin-status"), review=el("dialog","plugin-review");
 title.append(el("h1",null,"可选扩展"),el("p","small","按需使用；不影响基础网络连接。"));
 tabs.setAttribute("role","group");tabs.setAttribute("aria-label","扩展筛选");
 search.type="search";search.maxLength=64;search.autocomplete="off";search.spellcheck=false;
 search.placeholder="搜索扩展 ID";search.setAttribute("aria-label","搜索扩展 ID");
 search.addEventListener("input",()=>{query=search.value.toLowerCase().trim();selected=null;renderLists();});
 const listPane=el("div","plugin-list-pane");listPane.append(tabs,search,list);
 stack.append(listPane,detail);root.append(title,status,stack,review);
 review.setAttribute("aria-label","扩展权限确认");
 function closeReview(){
  if(currentPlan)session.dismiss(currentPlan);
  currentPlan=null;reviewRevision=null;
  if(review.open)review.close();
  review.replaceChildren();
  if(focusSource?.isConnected)focusSource.focus();
  focusSource=null;
 }
 review.addEventListener("cancel",e=>{e.preventDefault();closeReview();});
 function showReview(row,action,source){
  if(retired || submitting || (!preview && !onReview))return;
  const plan=session.review(row.id,action);if(!plan)return;
  currentPlan=plan;reviewRevision=session.snapshot.revision;focusSource=source;
  const header=el("h2",null,(preview?"预览":"确认前检查")+ACTION[action]);
  const body=el("div","plugin-review-body");body.append(el("p","small",row.id));
  if(plan.previous&&plan.next&&plan.previous.signer_id!==plan.next.signer_id)
    body.append(message("签名者发生变化，必须由可信宿主重新验证授权。"));
  const changes=el("section","plugin-package");changes.append(el("h3",null,"权限变化"));
  for(const [key,label] of [["added","新增"],["retained","保留"],["removed","取消"],["newlyRequired","新增必需"],["noLongerRequired","不再必需"]]){
    const values=plan.permissions[key],group=el("div","plugin-permission-group");
    group.append(el("span","small",label+" "+values.length));
    for(const item of values)group.append(el("p",null,PERMISSION_TEXT[item]));
    changes.append(group);
  }
  body.append(changes);
  if(plan.previous)body.append(packageBlock(plan.previous,"当前版本"));
  if(plan.next && (action==="install"||action==="update"))body.append(packageBlock(plan.next,"目标版本"));
  if(action==="install"||action==="update")
    body.append(message("安装或更新后不会自动启用；原先停用的扩展继续保持停用。"));
  if(action==="disable"&&plan.managementOnly)body.append(message("停用安装授权，不代表停止正在运行的任务；此宿主没有执行能力。"));
  if(action==="remove")
    body.append(message("只撤销该扩展的安装授权；订阅、已保存分流和基础软件不受影响。文件清理由宿主另行确认。"));
  if(preview)body.append(message("离线合成预览：不会下载、安装、提交或执行任何扩展。"));
  const controls=el("footer","plugin-review-controls");
  const cancel=btn(preview?"关闭":"取消","btn",closeReview);controls.append(cancel);
  if(!preview && onReview){
    controls.append(btn("交由宿主确认","btn strong",()=>{
      if(retired||submitting||currentPlan!==plan||session.snapshot.revision!==reviewRevision)return closeReview();
      // This sends a proposal to the authenticated platform review adapter,
      // not an approval, a native request ID or a direct operation.
      submitting=true;submittedPlan=plan;currentPlan=null;reviewRevision=null;
      if(review.open)review.close();review.replaceChildren();
      if(focusSource?.isConnected)focusSource.focus();focusSource=null;
      hostMessage="等待宿主确认或返回实际结果。";renderStatus();
      try{
        Promise.resolve(onReview(plan)).then(()=>{
          if(retired)return;
          const state=session.dispatchState(plan);
          // A resolved Promise is not native confirmation: unless the exact
          // plan obtained a trusted request ID and is pending or settled by
          // matching authority, close rather than re-enable another click.
          if(!["pending","confirmed","failed"].includes(state))return unknown();
          submitting=false;
          render();
        },()=>unknown());
      }catch{unknown();}
    }));
  }
  review.replaceChildren(header,body,controls);review.showModal();cancel.focus();
 }
 function unknown(){
  if(retired)return;
  submitting=false;submittedPlan=null;hostMessage="操作结果未确认。请重新通过可信宿主打开扩展列表。";
  session.close();render();
 }
 function renderTabs(){
  tabs.replaceChildren();
  for(const [value,label] of [["installed","已安装"],["discover","可发现"]]){
    const n=btn(label,"plugin-tab",()=>{tab=value;selected=null;renderLists();
      tabs.querySelector("[aria-pressed=true]")?.focus();
    });
    n.setAttribute("aria-pressed",String(tab===value));tabs.append(n);
  }
 }
 function renderStatus(){
  status.replaceChildren();
  if(preview)status.append(message("离线合成界面预览 · 所有状态仅为测试样例"));
  else if(!session.snapshot.manageable)status.append(message("当前宿主仅提供已验证的只读信息。"));
  if(hostMessage)status.append(message(hostMessage));
  if(session.pending||submittedTransfer)status.append(message("操作等待实际回执，请勿重复提交。"));
 }
 function renderDetail(row){
  detail.replaceChildren();detail.hidden=!row;
  if(!row)return;
  detail.append(el("h2",null,row.id),el("p","small",KIND[row.kind]+" · "+STATUS[pluginStatus(row)]));
  if(row.installed?.package)detail.append(packageBlock(row.installed.package,"已安装"));
  if(row.catalog?.package && (!row.installed?.package ||
     row.catalog.package.pack_sha!==row.installed.package.pack_sha))
    detail.append(packageBlock(row.catalog.package,"目录候选"));
  if(row.installed?.state==="needs_recovery")detail.append(message("实际安装状态需要恢复检查。在可信宿主完成恢复前不提供操作。"));
  if(row.management_only)detail.append(message("当前宿主仅管理签名扩展与安装授权，未提供使用或执行能力。"));
  if(pluginStatus(row)==="unverified")detail.append(message("已安装不等于已启用。当前没有匹配的实际运行回执。"));
  if(pluginStatus(row)==="failed")detail.append(message("扩展运行异常，不影响基础软件。"));
  const transfers=transferSession?.current(session.snapshot);
  const task=transfers?.rows.find(item=>item.id===row.id);
  if(task){
    const transfer=el("section","plugin-package");
    transfer.append(el("h3",null,TRANSFER_TEXT[task.phase]));
    if(task.phase!=="cancelled"){
      const progress=el("progress","plugin-transfer-progress");progress.max=100;progress.value=task.percent;
      progress.setAttribute("aria-label","下载进度");
      transfer.append(progress,el("p","small",humanSize(task.received_bytes)+" / "+humanSize(task.total_bytes)+" · "+task.percent+"%"));
    }
    const controls=el("div","plugin-actions");
    if(onTransferReview&&!preview&&!submittedTransfer&&!session.pending&&!submitting&&!currentPlan){
      for(const action of task.actions){
        controls.append(btn({pause:"暂停下载",resume:"继续下载",cancel:"取消下载"}[action],"btn",async()=>{
          if(retired||submittedTransfer||session.pending||submitting||currentPlan)return;
          const proposal=transferSession.proposal(row.id,action,session.snapshot);if(!proposal)return;
          submittedTransfer=proposal;render();
          try { await onTransferReview(proposal); }
          catch { transferSession.close();submittedTransfer=null;hostMessage="下载操作结果未确认，请通过可信宿主重新打开。"; }
          if(!retired)render();
        }));
      }
    }
    if(controls.children.length)transfer.append(controls);
    detail.append(transfer);
  }
  const actions=el("div","plugin-actions");
  if((preview||onReview)&&!submitting&&!session.pending&&!submittedTransfer&&(!task||["verified","failed","cancelled"].includes(task.phase)))
    for(const a of row.actions) {
      const b=btn((preview?"预览":"")+(row.management_only&&a==="disable"?"停用授权":ACTION[a]),"btn"+(a==="install"||a==="enable"?" strong":""),()=>showReview(row,a,b));
      actions.append(b);
    }
  if(actions.children.length)detail.append(actions);
 }
 function renderLists(){
  if(!session.snapshot.visible){list.replaceChildren();detail.replaceChildren();detail.hidden=true;return;}
  renderTabs();list.replaceChildren();
  const visible=session.snapshot.rows.filter(r=>(tab==="installed"?r.installed!==null:r.catalog!==null)
     && (!query||r.id.includes(query)));
  if(!visible.length){
    list.append(el("div","plugin-empty",query?"没有匹配的扩展":tab==="installed"?"尚未安装扩展":"暂无可验证目录"));
    selected=null;renderDetail(null);return;
  }
  if(!visible.some(r=>r.id===selected))selected=visible[0].id;
  for(const r of visible){
    const b=btn("","plugin-row",()=>{selected=r.id;renderLists();
      list.querySelector("[aria-pressed=true]")?.focus();
    });
    b.setAttribute("aria-pressed",String(r.id===selected));
    const name=el("span","plugin-row-name",r.id),meta=el("span","small",
      KIND[r.kind]+" · "+(r.installed?.package?.version??r.catalog?.package?.version??"版本未知"));
    const state=el("span","plugin-row-status small",STATUS[pluginStatus(r)]);
    b.append(name,meta,state);list.append(b);
  }
  renderDetail(visible.find(r=>r.id===selected));
 }
 function render(){
  if(retired)return;
  if(currentPlan && (!session.snapshot.visible||reviewRevision!==session.snapshot.revision))closeReview();
  if(!session.snapshot.visible){
    root.hidden=!wasVisible;stack.hidden=true;list.replaceChildren();detail.replaceChildren();
    status.replaceChildren(message("当前扩展状态未确认，请通过可信宿主重新打开。"));
    return;
  }
  wasVisible=true;root.hidden=false;stack.hidden=false;
  if(submittedTransfer){
    const observed=transferSession?.current(session.snapshot);
    // A resolved transport promise is not success; await a newer observed revision.
    const task=observed?.rows.find(r=>r.id===submittedTransfer.id&&r.operation_id===submittedTransfer.operation_id&&r.pack_sha===submittedTransfer.pack_sha);
    if(!task){submittedTransfer=null;hostMessage="下载操作结果未确认，请通过可信宿主重新打开。";transferSession?.close();}
    else if(BigInt(observed.revision)>BigInt(submittedTransfer.revision)){
      const expected={pause:["paused"],resume:["queued","downloading","verifying","verified"],cancel:["cancelled"]};
      if(expected[submittedTransfer.action].includes(task.phase))submittedTransfer=null;
      else if(["verified","failed","cancelled"].includes(task.phase)){
        submittedTransfer=null;hostMessage="宿主返回终止状态，请核对真实下载结果。";
      }
    }
  }
  if(submittedPlan&&!submitting){
    const dispatch=session.dispatchState(submittedPlan);
    if(dispatch==="pending")hostMessage="等待实际回执，请勿重复提交。";
    else if(dispatch==="confirmed"||dispatch==="failed"){
      hostMessage=dispatch==="failed"?"宿主报告操作失败，下面是实际读回状态。":"";
      submittedPlan=null;
    }else return unknown();
  }
  renderStatus();renderLists();
 }
 render();
 return Object.freeze({element:root,refresh:render,dispose(){
   if(retired)return;closeReview();retired=true;session.close();transferSession?.close();root.replaceChildren();root.hidden=true;
 }});
}
