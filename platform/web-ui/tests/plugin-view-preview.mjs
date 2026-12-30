// Synthetic fixture ONLY, never a production entry or deployable source.
import {PluginPageSession} from "../plugin-model.mjs";
import {createPluginCenter} from "../plugin-view.mjs";
const owner="fixture-owner",sessionId="fixture-session";
function pkg(version,hash,capabilities=[],bytes="512000",kind=capabilities.length?"core_wasm":"data_pack"){
 return {kind,abi:kind==="data_pack"?"data_v1":"core1_v1",version,pack_sha:hash.repeat(64),manifest_sha:(hash==="a"?"f":"a").repeat(64),
  signer_id:"fixture-reviewed-key",capabilities,required_capabilities:capabilities,optional_capabilities:[],bytes};
}
function available(id,kind,packageRef){
 return {id,kind,catalog:{offer:"install",package:packageRef},installed:null,activation:null,management_only:false,actions:["install"]};
}
function installed(id,kind,packageRef,activation="inactive",state="installed",actions=["enable","remove"],catalog=null){
 return {id,kind,catalog,installed:{state,package:packageRef},
  activation:{state:activation,pack_sha:packageRef.pack_sha,manifest_sha:packageRef.manifest_sha},management_only:false,actions};
}
export const rows=[
 installed("blueplanet.ranking-hint","core_wasm",pkg("1.0.0","a",["rank_hint"]),
  "inactive","installed",["update","enable","remove"],{offer:"update",package:pkg("1.1.0","b",["rank_hint","read_reviewed_status"])}),
 installed("blueplanet.theme-pack","data_pack",pkg("1.0.0","c"),"active","installed",["disable"]),
 installed("blueplanet.extra-data","data_pack",pkg("1.0.1","d"),"inactive","disabled",["enable","remove"]),
 {...installed("blueplanet.fixture-recovery","core_wasm",pkg("1.0.0","e",["rank_hint"])),
   installed:{state:"needs_recovery",package:null},activation:null,actions:[]},
 available("blueplanet.offline-check","core_wasm",pkg("1.2.0","f",["rank_hint"])),
];
export function snapshot(items=rows,revision="1",capability="manage"){
 return {schema:1,owner,session:sessionId,revision,inventory:{revision,digest:revision.padStart(64,"0")},capability,rows:items};
}
export function testSession(raw=snapshot()){
 const s=new PluginPageSession(owner,sessionId);s.observe(raw);return s;
}
const s=testSession(),view=createPluginCenter({session:s,preview:true});
document.querySelector("#fixture-stage").append(view.element);
