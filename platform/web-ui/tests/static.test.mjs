import test from "node:test";
import assert from "node:assert/strict";
import {readFileSync} from "node:fs";
const root=new URL("../",import.meta.url);
const read=name=>readFileSync(new URL(name,root),"utf8");
const files=["index.html","styles.css","main.mjs","ui.mjs","model.mjs","globe-model.mjs","globe-view.mjs","globe-atlas.mjs","globe-texture.mjs"];
test("production entry statically mounts OFFLINE only, no fixture imports",()=>{
 const main=read("main.mjs").replace(/\/\/[^\n]*/g,"").split("\n").map(x=>x.trim()).filter(Boolean).join("\n");
 assert.equal(main,'import { mountWorkspace } from "./ui.mjs";\nimport { OFFLINE } from "./model.mjs";\n\nmountWorkspace(document.getElementById("app"), OFFLINE);'.replace("\n\n","\n").trim());
 for(const file of files){
  const code=read(file);
  assert(!/(?:from|src=)\s*["'].*(?:tests\/|fixtures|preview)/.test(code),file);
 }
});
test("production has no transport, external dependencies, persistence or command methods",()=>{
 for(const f of files) {
  const t=read(f);
  assert(!/\b(?:fetch|WebSocket|XMLHttpRequest|EventSource|sendBeacon|postMessage|eval|Function|setInterval)\s*\(/.test(t),f);
  assert(!/\b(?:localStorage|sessionStorage|navigator\.serviceWorker|document\.cookie)\b/.test(t),f);
  assert(!/(?:src|href)=["']https?:/i.test(t),f);
  assert(!/\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML\(/.test(t),f);
 }
});
test("restrictive CSP and no real service fallback",()=>{
 const html=read("index.html");
 assert(html.includes("connect-src 'none'"));
 assert(html.includes("form-action 'none'"));
 assert(html.includes("default-src 'none'"));
 assert(html.includes("无法确认当前运行状态"));
 assert(!/<form|<iframe|<object/i.test(html));
});
