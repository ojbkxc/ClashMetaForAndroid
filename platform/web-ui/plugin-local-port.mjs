// Native-adapter composition candidate. Import only from an independently
// authenticated local host, never from URL parameters, messages or web content.
// No socket, HTTP, WebSocket, fetch, guest calls, permission issuer or polling.
import {PluginPageSession} from "./plugin-model.mjs";
const token=/^[A-Za-z0-9_-]{1,128}$/;
function require(ok){if(!ok)throw new TypeError("unverified local plugin response");}
function exact(o,keys){
 require(o&&typeof o==="object"&&!Array.isArray(o)&&Object.getPrototypeOf(o)===Object.prototype&&
   Object.keys(o).length===keys.length&&keys.every(k=>Object.hasOwn(o,k)));
}
function sameValue(a,b,depth=0){
 if(a===b)return true;
 if(depth>12||a===null||b===null||typeof a!=="object"||typeof b!=="object")return false;
 if(Array.isArray(a)||Array.isArray(b))return Array.isArray(a)&&Array.isArray(b)&&
    a.length===b.length&&a.every((x,i)=>sameValue(x,b[i],depth+1));
 if(Object.getPrototypeOf(a)!==Object.prototype||Object.getPrototypeOf(b)!==Object.prototype)return false;
 const keys=Object.keys(a),other=Object.keys(b);
 return keys.length===other.length&&keys.every(k=>Object.hasOwn(b,k)&&sameValue(a[k],b[k],depth+1));
}
/**
 * bridge is a private, typed closure provided by a trusted local native
 * adapter after it verifies the OS peer/operator/grant and binds owner/session.
 * The JS model checks presentation and race invariants, not authentication.
 *
 * read(scope) -> host-reviewed projection
 * review(scope, exactProposal) -> native review receipt. The native host
 *   validates exact candidate and permissions, presents its own authorization,
 *   and returns one approved request ID only after actual operator consent.
 *   Browser actions never supply approved=true or grant credentials.
 * commit(scope, requestId) -> { receipt, projection }, independently
 *   verifying the exact native grant, one-shot request, CAS and readback.
 * retire(scope) -> revoke the authenticated local session and outstanding IDs.
 *
 * No implementation/default bridge exists in production. All host calls must
 * themselves be authenticated with bounded local request/response deadlines.
 */
export class PluginLocalHostPort {
 #bridge;#scope;#session;#closed=false;#busy=false;#epoch=0;
 constructor(bridge,owner,session){
  require(bridge&&["read","review","commit","retire"].every(k=>typeof bridge[k]==="function")&&
    typeof owner==="string"&&token.test(owner)&&typeof session==="string"&&token.test(session));
  this.#bridge=bridge;this.#scope=Object.freeze({owner,session});this.#session=new PluginPageSession(owner,session);
 }
 get presentation(){return this.#session;}
 #current(epoch){return !this.#closed&&this.#epoch===epoch;}
 close(){
  if(this.#closed)return;
  this.#closed=true;this.#epoch++;this.#busy=false;this.#session.close();
  // Best-effort revocation is not a commit retry. Native session expiry and
  // exact authorization fences remain responsible if the local transport died.
  try{Promise.resolve(this.#bridge.retire(this.#scope)).catch(()=>{});}catch{}
 }
 async read(){
  if(this.#closed||this.#busy||this.#session.pending)return false;
  const epoch=this.#epoch;this.#busy=true;
  try{
   const raw=await this.#bridge.read(this.#scope);
   if(!this.#current(epoch))return false;
   if(!this.#session.observe(raw)){this.close();return false;}
   return true;
  }catch{this.close();return false;}
  finally{if(this.#current(epoch))this.#busy=false;}
 }
 async review(plan){
  if(this.#closed||this.#busy||!this.#session.isCurrentReview(plan))return "ignored";
  const epoch=this.#epoch;this.#busy=true;
  try{
   const accepted=await this.#bridge.review(this.#scope,plan);
   if(!this.#current(epoch))return "unknown";
   exact(accepted,["owner","session","decision","requestId","reviewed"]);
   require(accepted.owner===this.#scope.owner&&accepted.session===this.#scope.session&&
    sameValue(accepted.reviewed,plan));
   require(["approved","declined","unknown"].includes(accepted.decision));
   if(accepted.decision!=="approved"){
    require(accepted.requestId===null);this.close();return accepted.decision;
   }
   require(typeof accepted.requestId==="string"&&token.test(accepted.requestId));
   // Native approval and a request ID are insufficient if the UI revision
   // changed during review. Never invoke commit for a retired proposal.
   const request=this.#session.confirm(plan,accepted.requestId);
   if(!request){this.close();return "unknown";}
   const result=await this.#bridge.commit(this.#scope,request.requestId);
   if(!this.#current(epoch))return "unknown";
   exact(result,["receipt","projection"]);
   const state=this.#session.settle(request,result.receipt,result.projection);
   if(state==="unknown"||state==="ignored") {this.close();return "unknown";}
   return state;
  }catch{this.close();return "unknown";}
  finally{if(this.#current(epoch))this.#busy=false;}
 }
}
