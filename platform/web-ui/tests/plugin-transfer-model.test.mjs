import test from 'node:test';
import assert from 'node:assert/strict';
import {projectInventory} from '../plugin-model.mjs';
import {PluginTransferSession,projectPluginTransfers,TRANSFER_TEXT} from '../plugin-transfer-model.mjs';
const owner='owner',session='session',id='blueplanet.rank',sha='a'.repeat(64),stamp={revision:'1',digest:'b'.repeat(64)};
const pack={kind:'core_wasm',abi:'core1_v1',version:'1.0.0',pack_sha:sha,manifest_sha:'c'.repeat(64),signer_id:'fixture',capabilities:['rank_hint'],required_capabilities:['rank_hint'],optional_capabilities:[],bytes:'512'};
function inventory(capability='manage',inventory=stamp){return projectInventory({schema:1,owner,session,revision:inventory.revision,inventory,capability,rows:[{id,kind:'core_wasm',catalog:{offer:'install',package:pack},installed:null,activation:null,management_only:true,actions:capability==='manage'?['install']:[]}]});}
function raw(phase='downloading',bytes='256',revision='1',actions=['pause','cancel'],extra={}){return {schema:1,owner,session,revision,inventory_revision:stamp.revision,inventory_digest:stamp.digest,rows:[{id,operation_id:'operation',pack_sha:sha,phase,received_bytes:bytes,total_bytes:'512',error:null,actions,...extra}]};}
function fresh(){return new PluginTransferSession(owner,session);}
test('actual bounded progress and exact pause resume proposal',()=>{
 const inv=inventory(),s=fresh();assert.equal(s.observe(raw(),inv),true);assert.equal(s.snapshot.rows[0].percent,50);
 const pause=s.proposal(id,'pause',inv);assert.equal(pause.pack_sha,sha);assert.equal(pause.phase,'downloading');assert.equal(s.proposal(id,'resume',inv),null);
 assert.equal(s.observe(raw('paused','256','2',['resume','cancel']),inv),true);assert.equal(s.proposal(id,'resume',inv).operation_id,'operation');
 assert.equal(s.observe(raw('downloading','384','3'),inv),true);assert.equal(s.snapshot.rows[0].percent,75);
 assert.equal(s.observe(raw('verifying','512','4',[]),inv),true);assert.equal(s.snapshot.rows[0].percent,100);assert.equal(s.proposal(id,'cancel',inv),null);
 assert.equal(s.observe(raw('verified','512','5',[]),inv),true);assert.match(TRANSFER_TEXT.verified,/未安装/);assert.equal(s.proposal(id,'install',inv),null);
});
test('cancel clears retained bytes; terminal cannot resume',()=>{
 const inv=inventory(),s=fresh();assert.ok(s.observe(raw(),inv));assert.ok(s.observe(raw('cancelled','0','2',[]),inv));assert.equal(s.snapshot.rows[0].received_bytes,'0');
 assert.equal(s.observe(raw('downloading','256','3'),inv),false);assert.equal(s.snapshot,null);
});
test('reject malformed scope, digest, counters, progress and unsupported actions',()=>{
 const inv=inventory();for(const modify of [r=>r.owner='foreign',r=>r.inventory_digest='0'.repeat(64),r=>r.rows[0].pack_sha='c'.repeat(64),r=>r.rows[0].received_bytes='01',r=>r.rows[0].received_bytes='513',r=>r.rows[0].total_bytes='513',r=>r.rows[0].phase='verified',r=>r.rows[0].actions=['resume'],r=>r.rows.push({...r.rows[0]})]){const r=raw();modify(r);assert.equal(projectPluginTransfers(r,inv),null);}
 assert.equal(projectPluginTransfers(null,inv),null);assert.equal(projectPluginTransfers(raw(),inventory('read_only')),null);assert.ok(projectPluginTransfers(raw('downloading','256','1',[]),inventory('read_only')));
});
test('unknown or replaced inventory hides operations and stale state never becomes current',()=>{
 const inv=inventory(),s=fresh();assert.ok(s.observe(raw(),inv));assert.equal(s.current(inventory('manage',{revision:'2',digest:'e'.repeat(64)})),null);assert.equal(s.proposal(id,'pause',null),null);
 assert.equal(s.observe(raw('downloading','256','0'),inv),false);assert.ok(s.snapshot);
 assert.equal(s.observe(raw('downloading','255','2'),inv),false);assert.equal(s.snapshot,null);
});
test('same-revision mutation and retired operation reuse close session',()=>{
 const inv=inventory(),s=fresh();assert.ok(s.observe(raw(),inv));assert.ok(s.observe(raw(),inv));assert.equal(s.observe(raw('downloading','300'),inv),false);
 const t=fresh();assert.ok(t.observe(raw(),inv));const empty=raw('downloading','256','2');empty.rows=[];assert.ok(t.observe(empty,inv));assert.equal(t.observe(raw('downloading','256','3'),inv),false);assert.equal(t.observe(raw('downloading','256','4'),inv),false);
});
