// Presentation-only candidate. This is NOT a signed catalog, installer, wire
// protocol, permission authority, runtime or production entry point.
const MAX_ROWS = 128;
const CAPS = Object.freeze([
  "rank_hint", "read_reviewed_status", "propose_set_mode",
  "propose_select_target", "request_configured_aigx", "smart_route_advice",
]);
export const PERMISSION_TEXT = Object.freeze({
  rank_hint: "根据脱敏数据提供排行建议",
  smart_route_advice: "根据已审核的探测摘要提供线路建议（不会直接执行）",
  read_reviewed_status: "读取宿主审核后的状态摘要",
  propose_set_mode: "提出模式调整草案（不会直接执行）",
  propose_select_target: "提出已有选择组的节点调整草案（不会直接执行）",
  request_configured_aigx: "向宿主请求已批准的 AIGX 服务（不读取密钥）",
});
const ACTIONS = ["install", "update", "enable", "disable", "remove"];
const ACTIVATION = ["inactive", "starting", "active", "failed", "unknown"];
const STATES = ["installed", "disabled", "needs_recovery"];
const OFFER = ["install", "update", "current", "unavailable"];
const KINDS = ["core_wasm", "data_pack"];
const HIDDEN = Object.freeze({ visible: false, manageable: false, rows: Object.freeze([]) });
function require(ok) { if (!ok) throw new TypeError("invalid plugin presentation"); }
function exact(o, keys) {
  require(o !== null && typeof o === "object" && !Array.isArray(o) &&
    Object.getPrototypeOf(o) === Object.prototype &&
    Object.keys(o).length === keys.length && keys.every(k => Object.hasOwn(o,k)));
}
function literal(v, allowed) { require(allowed.includes(v)); return v; }
function token(v) { require(typeof v === "string" && /^[A-Za-z0-9_-]{1,128}$/.test(v)); return v; }
function id(v) { require(typeof v === "string" && v.length <= 64 && /^[a-z](?:[a-z0-9-]*[a-z0-9])?(?:\.[a-z](?:[a-z0-9-]*[a-z0-9])?)*$/.test(v)); return v; }
function signer(v) { require(typeof v === "string" && /^[a-z0-9_-]{1,64}$/.test(v)); return v; }
function hash(v) { require(typeof v === "string" && /^[0-9a-f]{64}$/.test(v)); return v; }
function decimal(v) {
  require(typeof v === "string" && /^(0|[1-9][0-9]{0,18})$/.test(v) && BigInt(v) <= 9223372036854775807n);
  return v;
}
function version(v) {
  require(typeof v === "string" && v.length <= 32 && /^(0|[1-9][0-9]{0,9})\.(0|[1-9][0-9]{0,9})\.(0|[1-9][0-9]{0,9})$/.test(v) &&
    v.split(".").every(part=>Number(part)<=4294967295));
  return v;
}
function choices(v, allowed) {
  require(Array.isArray(v) && v.length <= allowed.length && new Set(v).size === v.length);
  return Object.freeze(v.map(x=>literal(x,allowed)).sort());
}
function pack(v) {
  exact(v,["kind","abi","version","pack_sha","manifest_sha","signer_id","capabilities","required_capabilities","optional_capabilities","bytes"]);
  require(decimal(v.bytes) !== "0" && BigInt(v.bytes) <= 134217728n);
  const kind=literal(v.kind,KINDS),capabilities=choices(v.capabilities,CAPS);
  const required=choices(v.required_capabilities,CAPS),optional=choices(v.optional_capabilities,CAPS);
  require(required.every(c=>!optional.includes(c)) &&
    JSON.stringify([...required,...optional].sort())===JSON.stringify(capabilities));
  require(kind!=="data_pack" || !capabilities.length);
  if(capabilities.includes("smart_route_advice"))
    require(capabilities.length===1 && required.length===1 && required[0]==="smart_route_advice" && !optional.length);
  const abi=literal(v.abi,[kind==="data_pack"?"data_v1":"core1_v1"]);
  return Object.freeze({kind,abi,version:version(v.version), pack_sha:hash(v.pack_sha),
    manifest_sha:hash(v.manifest_sha), signer_id:signer(v.signer_id),
    capabilities,required_capabilities:required,optional_capabilities:optional,bytes:v.bytes});
}
function samePack(a,b) {
  return a!==null && b!==null && JSON.stringify(a)===JSON.stringify(b);
}
function row(raw, capability) {
  exact(raw,["id","kind","catalog","installed","activation","management_only","actions"]);
  require(typeof raw.management_only==="boolean");
  const managementOnly=raw.management_only;
  const kind=literal(raw.kind,KINDS), actions=choices(raw.actions,ACTIONS);
  let catalog=null, installed=null, activation=null;
  if(raw.catalog!==null){
    exact(raw.catalog,["offer","package"]);
    catalog=Object.freeze({offer:literal(raw.catalog.offer,OFFER),package:pack(raw.catalog.package)});
  }
  if(raw.installed!==null){
    exact(raw.installed,["state","package"]);
    const state=literal(raw.installed.state,STATES);
    require(raw.installed.package!==null || state==="needs_recovery");
    installed=Object.freeze({state,package:raw.installed.package===null?null:pack(raw.installed.package)});
  }
  if(raw.activation!==null){
    exact(raw.activation,["state","pack_sha","manifest_sha"]);
    const state=literal(raw.activation.state,ACTIVATION);
    require(installed?.package && raw.activation.pack_sha===installed.package.pack_sha &&
      raw.activation.manifest_sha===installed.package.manifest_sha);
    require(installed.state==="installed" || state==="inactive" || state==="unknown");
    activation=Object.freeze({state,pack_sha:hash(raw.activation.pack_sha),manifest_sha:hash(raw.activation.manifest_sha)});
  }
  require(catalog!==null || installed!==null);
  require(!managementOnly || (activation===null && !actions.includes("enable")));
  require([catalog?.package,installed?.package].every(p=>!p || p.kind===kind));
  if([catalog?.package,installed?.package].some(p=>p?.capabilities.includes("smart_route_advice")))
    require(managementOnly && activation===null && !actions.includes("enable"));
  require(capability==="manage" || !actions.length);
  require(installed?.state!=="needs_recovery" || !actions.length);
  if(actions.includes("install"))
    require(installed===null && catalog?.offer==="install");
  if(actions.includes("update"))
    require(installed?.package && catalog?.offer==="update" && !samePack(installed.package,catalog.package) &&
      installed.package.version!==catalog.package.version && (managementOnly || activation?.state==="inactive"));
  if(actions.includes("enable"))
    require(installed?.state==="installed" || installed?.state==="disabled");
  if(actions.includes("enable")) require(activation?.state==="inactive");
  if(actions.includes("disable"))
    require(installed?.state==="installed" && (managementOnly || ["active","starting","failed"].includes(activation?.state)));
  if(actions.includes("remove"))
    require(installed?.package && (managementOnly || activation?.state==="inactive"));
  return Object.freeze({id:id(raw.id),kind,catalog,installed,activation,management_only:managementOnly,actions});
}
// Input is a private presentation DTO from an authenticated host adapter;
// it is never parsed directly from a catalog/plugin, and is not the wire schema.
export function projectInventory(raw) {
  try {
    exact(raw,["schema","owner","session","revision","inventory","capability","rows"]);
    require(raw.schema===1);
    const capability=literal(raw.capability,["hidden","read_only","manage"]);
    if(capability==="hidden") {
      require(Array.isArray(raw.rows) && raw.rows.length===0);
      return HIDDEN;
    }
    exact(raw.inventory,["revision","digest"]);
    const inventory=Object.freeze({revision:decimal(raw.inventory.revision),digest:hash(raw.inventory.digest)});
    require(Array.isArray(raw.rows) && raw.rows.length<=MAX_ROWS);
    const rows=raw.rows.map(x=>row(x,capability));
    require(new Set(rows.map(x=>x.id)).size===rows.length);
    return Object.freeze({visible:true,manageable:capability==="manage",owner:token(raw.owner),
      session:token(raw.session),revision:decimal(raw.revision),inventory,
      rows:Object.freeze(rows)});
  } catch { return HIDDEN; }
}
export function pluginStatus(row) {
  if(row.installed?.state==="needs_recovery") return "needs_recovery";
  if(!row.installed) return row.catalog?.offer==="install"?"available":"unavailable";
  if(row.installed.state==="disabled") return "disabled";
  if(row.management_only)return "installed_metadata_only";
  if(!row.activation || row.activation.state==="unknown") return "unverified";
  if(row.activation.state==="active") return "active";
  if(row.activation.state==="failed") return "failed";
  if(row.activation.state==="starting") return "starting";
  return "installed_inactive";
}
export function permissionDiff(previous,next) {
  const before=previous?.capabilities??[], after=next?.capabilities??[];
  const br=previous?.required_capabilities??[], ar=next?.required_capabilities??[];
  return Object.freeze({added:Object.freeze(after.filter(x=>!before.includes(x))),
    retained:Object.freeze(after.filter(x=>before.includes(x))),
    removed:Object.freeze(before.filter(x=>!after.includes(x))),
    newlyRequired:Object.freeze(ar.filter(x=>!br.includes(x))),
    noLongerRequired:Object.freeze(br.filter(x=>!ar.includes(x)))});
}
function effectMatches(plan,target) {
  if(plan.action==="remove") return (!target || (target.installed===null && target.activation===null));
  if(!target?.installed?.package || target.kind!==plan.kind || target.management_only!==plan.managementOnly) return false;
  const expected=plan.action==="install"||plan.action==="update"?plan.next:plan.previous;
  if(!samePack(expected,target.installed.package)) return false;
  if(plan.action==="install"||plan.action==="update")
    return target.installed.state===(plan.action==="update"&&plan.previousState==="disabled"?"disabled":"installed") && (plan.managementOnly?target.activation===null:target.activation?.state==="inactive");
  if(plan.action==="enable")
    return target.installed.state==="installed" && target.activation?.state==="active";
  return plan.action==="disable" && target.installed.state==="disabled" && (plan.managementOnly?target.activation===null:target.activation?.state==="inactive");
}
// No storage, polling, download, IPC, credential or host action. A UI controller
// may call these pure methods around a separately authorized native proposal.
// A confirmation here only constructs a scope-bound request description; the
// real host must authenticate and enforce permissions, CAS and confirmation.
export class PluginPageSession {
  #owner; #session; #snapshot=HIDDEN; #closed=false; #review=null; #pending=null; #usedRequests=new Set(); #dispatch=null;
  constructor(owner,session){this.#owner=token(owner);this.#session=token(session);}
  get snapshot(){return this.#snapshot;}
  get pending(){return this.#pending!==null;}
  // Only the exact plan that the authenticated adapter confirmed can move
  // from review to pending, then to a matching explicit settlement.
  dispatchState(plan){return this.#dispatch?.plan===plan?this.#dispatch.state:"unconfirmed";}
  close(){this.#closed=true;this.#snapshot=HIDDEN;this.#review=null;this.#pending=null;this.#usedRequests.clear();this.#dispatch=null;}
  observe(raw){
    if(this.#closed)return false;
    const next=projectInventory(raw);
    if(!next.visible || next.owner!==this.#owner || next.session!==this.#session){
      this.close();return false;
    }
    if(this.#snapshot.visible && BigInt(next.revision)<BigInt(this.#snapshot.revision))return false;
    if(this.#snapshot.visible && BigInt(next.inventory.revision)<BigInt(this.#snapshot.inventory.revision))return false;
    if(this.#snapshot.visible && next.inventory.revision===this.#snapshot.inventory.revision &&
      next.inventory.digest!==this.#snapshot.inventory.digest){this.close();return false;}
    if(this.#snapshot.visible && next.revision===this.#snapshot.revision){
      if(JSON.stringify(next)!==JSON.stringify(this.#snapshot)){this.close();return false;}
      return true;
    }
    this.#review=null;this.#snapshot=next;return true;
  }
  review(pluginId,action){
    if(this.#closed || this.#pending || !this.#snapshot.manageable)return null;
    const row=this.#snapshot.rows.find(r=>r.id===pluginId);
    if(!row?.actions.includes(action))return null;
    const previous=row.installed?.package??null;
    const next=action==="install"||action==="update"?row.catalog.package:
      action==="remove"?null:previous;
    const p=Object.freeze({owner:this.#owner,session:this.#session,revision:this.#snapshot.revision,inventory:this.#snapshot.inventory,
      id:row.id,kind:row.kind,action,managementOnly:row.management_only,previousState:row.installed?.state??null,previous,next,permissions:permissionDiff(previous,next)});
    this.#review=p;return p;
  }
  isCurrentReview(plan){return !this.#closed&&!this.#pending&&plan!==null&&plan===this.#review&&
    this.#snapshot.manageable&&plan.revision===this.#snapshot.revision;}
  dismiss(plan){if(plan===this.#review)this.#review=null;}
  confirm(plan,requestId){
    if(this.#closed || this.#pending || this.#review===null || plan!==this.#review ||
      plan.revision!==this.#snapshot.revision)return null;
    try{token(requestId);}catch{return null;}
    if(this.#usedRequests.has(requestId))return null;
    if(this.#usedRequests.size>=256){this.close();return null;}
    this.#usedRequests.add(requestId);
    const request=Object.freeze({...plan,requestId});
    this.#review=null;this.#pending=request;this.#dispatch={plan,state:"pending"};return request;
  }
  // Outcome from a separately authenticated native manager, never the plugin.
  // Unknown/transport loss closes the session; no retry/replay or fake success.
  settle(request,receipt,rawReadback){
    if(this.#closed || !this.#pending || request!==this.#pending)return "ignored";
    try{
      exact(receipt,["owner","session","requestId","outcome"]);
      require(receipt.owner===this.#owner && receipt.session===this.#session &&
        receipt.requestId===request.requestId);
      const outcome=literal(receipt.outcome,["applied","failed","unknown"]);
      if(outcome==="unknown"){this.close();return "unknown";}
      if(!this.observe(rawReadback)){this.close();return "unknown";}
      if(outcome==="failed"){
        // A receipt that says failure while the new readback actually matches
        // the requested state is contradictory; require reconciliation.
        require(!effectMatches(request,this.#snapshot.rows.find(x=>x.id===request.id)));
        this.#pending=null;this.#dispatch.state="failed";return "failed";
      }
      require(BigInt(this.#snapshot.revision)>BigInt(request.revision));
      const changesInventory=request.action!=="enable"||request.previousState==="disabled";
      if(changesInventory)require(BigInt(this.#snapshot.inventory.revision)>BigInt(request.inventory.revision) &&
        this.#snapshot.inventory.digest!==request.inventory.digest);
      require(effectMatches(request,this.#snapshot.rows.find(x=>x.id===request.id)));
      this.#pending=null;this.#dispatch.state="confirmed";return "confirmed";
    }catch{this.close();return "unknown";}
  }
}
