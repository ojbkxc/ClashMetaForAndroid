// Presentation of host-observed, independently approved transfer tasks only.
// No downloader, installation state, authorization or default host transport.
const PHASES = ['queued','downloading','paused','verifying','verified','failed','cancelled'];
const ERRORS = ['network','storage','signature','digest','unsupported','unknown'];
const ACTIONS = {queued:['cancel'],downloading:['pause','cancel'],paused:['resume','cancel'],verifying:[],verified:[],failed:[],cancelled:[]};
const NEXT = {queued:['queued','downloading','paused','verifying','failed','cancelled'],downloading:['downloading','paused','verifying','failed','cancelled'],paused:['paused','queued','downloading','failed','cancelled'],verifying:['verifying','verified','failed'],verified:['verified'],failed:['failed'],cancelled:['cancelled']};
const TERMINAL = ['verified','failed','cancelled'];
const MAX_PACK = 16n*1024n*1024n + 64n*1024n + 80n;
function ok(v){if(!v)throw new TypeError('invalid transfer projection');}
function exact(v,keys){ok(v!==null&&typeof v==='object'&&Object.getPrototypeOf(v)===Object.prototype&&Object.keys(v).length===keys.length&&keys.every(k=>Object.hasOwn(v,k)));}
function decimal(v){ok(typeof v==='string'&&/^(0|[1-9][0-9]{0,18})$/.test(v)&&BigInt(v)<=9223372036854775807n);return BigInt(v);}
function token(v){ok(typeof v==='string'&&/^[A-Za-z0-9_-]{1,128}$/.test(v));return v;}
function digest(v){ok(typeof v==='string'&&/^[0-9a-f]{64}$/.test(v));return v;}
export function projectPluginTransfers(raw,inventory){try{
 ok(inventory?.visible);exact(raw,['schema','owner','session','revision','inventory_revision','inventory_digest','rows']);
 ok(raw.schema===1&&raw.owner===inventory.owner&&raw.session===inventory.session&&raw.inventory_revision===inventory.inventory.revision&&raw.inventory_digest===inventory.inventory.digest);
 decimal(raw.revision);ok(Array.isArray(raw.rows)&&raw.rows.length<=128);
 const ids=new Set(),operations=new Set();const rows=raw.rows.map(r=>{
  exact(r,['id','operation_id','pack_sha','phase','received_bytes','total_bytes','error','actions']);
  const p=inventory.rows.find(x=>x.id===r.id)?.catalog?.package;
  ok(p&&p.pack_sha===digest(r.pack_sha)&&p.bytes===r.total_bytes);
  token(r.operation_id);ok(!ids.has(r.id)&&!operations.has(r.operation_id));ids.add(r.id);operations.add(r.operation_id);
  const received=decimal(r.received_bytes),total=decimal(r.total_bytes);ok(total>0n&&total<=MAX_PACK&&received<=total);
  ok(PHASES.includes(r.phase)&&(!['verifying','verified'].includes(r.phase)||received===total));
  ok(r.phase==='cancelled'?received===0n:true);
  ok(r.phase==='failed'?ERRORS.includes(r.error):r.error===null);
  ok(Array.isArray(r.actions)&&new Set(r.actions).size===r.actions.length&&r.actions.every(a=>ACTIONS[r.phase].includes(a))&&(inventory.manageable||r.actions.length===0));
  return Object.freeze({id:r.id,operation_id:r.operation_id,pack_sha:r.pack_sha,phase:r.phase,received_bytes:r.received_bytes,total_bytes:r.total_bytes,error:r.error,actions:Object.freeze([...r.actions].sort()),percent:Number(received*100n/total)});
 });return Object.freeze({schema:1,owner:raw.owner,session:raw.session,revision:raw.revision,inventory_revision:raw.inventory_revision,inventory_digest:raw.inventory_digest,rows:Object.freeze(rows)});
}catch{return null;}}
export const TRANSFER_TEXT=Object.freeze({queued:'等待下载',downloading:'下载中',paused:'下载已暂停',verifying:'验证签名和摘要',verified:'下载并验证完成 · 未安装',failed:'下载失败',cancelled:'下载已取消'});
export class PluginTransferSession {
 #snapshot=null;#closed=false;#owner;#session;#retired=new Set();
 constructor(owner,session){this.#owner=token(owner);this.#session=token(session);}
 get snapshot(){return this.#snapshot;}
 close(){this.#closed=true;this.#snapshot=null;this.#retired.clear();}
 observe(raw,inventory){
  if(this.#closed)return false;
  const next=projectPluginTransfers(raw,inventory),prior=this.#snapshot;
  if(!next||next.owner!==this.#owner||next.session!==this.#session){this.close();return false;}
  if(prior){
   if(BigInt(next.revision)<BigInt(prior.revision))return false;
   if(next.revision===prior.revision){if(JSON.stringify(next)!==JSON.stringify(prior)){this.close();return false;}return true;}
   for(const r of next.rows){
    const old=prior.rows.find(x=>x.operation_id===r.operation_id);
    const invalid=old&&(old.id!==r.id||old.pack_sha!==r.pack_sha||old.total_bytes!==r.total_bytes||
      (r.phase!=='cancelled'&&BigInt(r.received_bytes)<BigInt(old.received_bytes))||!NEXT[old.phase].includes(r.phase)||
      (TERMINAL.includes(old.phase)&&(old.received_bytes!==r.received_bytes||old.error!==r.error)));
    if(this.#retired.has(r.operation_id)||invalid){this.close();return false;}
   }
   for(const old of prior.rows){if(!next.rows.some(x=>x.operation_id===old.operation_id))this.#retired.add(old.operation_id);}
   if(this.#retired.size>256){this.close();return false;}
  }
  this.#snapshot=next;return true;
 }
 current(inventory){const s=this.#snapshot;return !this.#closed&&s&&inventory?.visible&&s.inventory_revision===inventory.inventory.revision&&s.inventory_digest===inventory.inventory.digest&&s.owner===inventory.owner&&s.session===inventory.session?s:null;}
 proposal(id,action,inventory){
  const s=this.current(inventory);if(!s||!inventory.manageable)return null;
  const r=s.rows.find(x=>x.id===id);if(!r?.actions.includes(action))return null;
  return Object.freeze({owner:s.owner,session:s.session,revision:s.revision,inventory_revision:s.inventory_revision,inventory_digest:s.inventory_digest,id,operation_id:r.operation_id,pack_sha:r.pack_sha,phase:r.phase,action});
 }
}
