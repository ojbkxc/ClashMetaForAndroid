#!/usr/bin/env node
// Execute only the real user-service UI functions extracted from desktop.js.
// No live browser, network requests, system service or credentials.
const fs = require("node:fs");
const path = require("node:path");
const assert = require("node:assert/strict");
const js = fs.readFileSync(path.join(__dirname, "../platform/rust-desktop-app/ui/desktop.js"), "utf8");
const start = js.indexOf("  function renderUserService()");
const stop = js.indexOf('  if ($("btn-refresh-user-service"))', start);
assert.ok(start >= 0 && stop > start, "user-service UI contract not found");
const exact = js.slice(start, stop);
const fixture = `
let currentState={os:"linux"},userService=null,userServiceBusy=false;
const els=new Map();const $=id=>{if(!els.has(id))els.set(id,{});return els.get(id)};
let accept=false,calls=[],result=null,toasts=[];
const window={confirm:()=>accept};const showToast=(v)=>toasts.push(v);
const api=async(path,opts={})=>{calls.push([path,opts]);return result;};
${exact}
return (async()=>{
  renderUserService(); assert.equal($("btn-toggle-user-service").disabled,true);
  result={registration:"not_installed",enabled:false,active:false,linger:false,valid_profile:false,desktop_login_conflict:false};
  await refreshUserService(); assert.equal($("btn-toggle-user-service").disabled,true); assert.equal(calls.length,1);
  await toggleUserService(); assert.equal(calls.length,1);
  result={...result,valid_profile:true}; await refreshUserService(); assert.equal($("btn-toggle-user-service").disabled,false);
  await toggleUserService(); assert.equal(calls.length,2,"declined confirmation must not POST");
  accept=true;result={...result,registration:"enabled",enabled:true,active:false};
  await toggleUserService(); assert.equal(calls.length,3); assert.deepEqual(JSON.parse(calls[2][1].body),{enabled:true,confirmed:true});
  assert.match($("user-service-detail").textContent,/管理进程未运行/);
  result={...result,registration:"disabled",enabled:false,active:true};
  await toggleUserService(); assert.deepEqual(JSON.parse(calls[3][1].body),{enabled:false,confirmed:true});
  assert.match($("user-service-detail").textContent,/管理进程在运行/);
  currentState={os:"windows"};renderUserService();assert.equal($("row-user-service").hidden,true);
  await refreshUserService();assert.equal(calls.length,4);
  console.log("PASS exact UI source: authorization, invalid profile, status, enable/disable, platform gating");
})();`;
new Function("assert", fixture)(assert).catch(e=>{console.error(e);process.exitCode=1;});
