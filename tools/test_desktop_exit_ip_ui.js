// Run the actual desktop IIFE against a minimal DOM and in-memory local API.
// No browser, external network, proxy process, or user data.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const vm = require("node:vm");
const path = require("node:path");
const elements = new Map();
function element() {
  return {
    textContent: "", disabled: false, hidden: false, value: "", innerHTML: "",
    classList: { toggle() {}, add() {}, remove() {} },
    addEventListener() {}, setAttribute() {}, removeAttribute() {}, append() {},
    appendChild() {}, dataset: {},
  };
}
function get(id) {
  if (!elements.has(id)) elements.set(id, element());
  return elements.get(id);
}
const document = {
  getElementById: get, querySelectorAll: () => [], createElement: element,
  documentElement: element(),
};
function state(running, mode = "rule", pid = 1) {
  return {
    core: { running, pid, controller_port: 19090, core_version: "fixture",
      active_profile_name: "fixture", core_path: "/fixture", logs: [] },
    active_profile: { id: "synthetic", name: "fixture" }, settings: { mode },
    traffic: {}, sysproxy: {}, autostart: {},
  };
}
let current = state(false), pending, interval, calls = 0;
let stopPending;
function response(value, ok = true) { return { ok, status: ok ? 200 : 409, json: async () => value }; }
function fetch(request, opts) {
  if (request === "/api/state") return Promise.resolve(response(structuredClone(current)));
  if (request === "/api/profiles") return Promise.resolve(response({ profiles: [] }));
  if (request === "/api/exit-ip" && opts.method === "POST") {
    calls++;
    return new Promise(resolve => { pending = resolve; });
  }
  if (request === "/api/core/stop" && opts.method === "POST") {
    return new Promise(resolve => { stopPending = resolve; });
  }
  throw new Error("unexpected synthetic local API " + request);
}
const sandbox = {
  document, window: {}, fetch, console,
  setInterval(fn) { interval = fn; return 1; },
  setTimeout() { return 1; }, clearTimeout() {},
};
const source = fs.readFileSync(path.join(__dirname, "../platform/rust-desktop-app/ui/desktop.js"), "utf8");
vm.runInNewContext(source, sandbox);
const flush = () => new Promise(resolve => setImmediate(resolve));

(async () => {
  const button = get("btn-check-exit-ip"), result = get("exit-ip-result");
  await flush();
  assert.equal(button.disabled, true);
  await button.onclick(); assert.equal(calls, 0);
  current = state(true);
  interval(); await flush();
  assert.equal(button.disabled, false);
  assert.equal(calls, 0);
  const first = button.onclick(); await flush();
  await button.onclick(); assert.equal(calls, 1); assert.equal(button.disabled, true);
  current = state(true, "global", 2);
  interval(); await flush();
  pending(response({ ip: "8.8.8.8", via_proxy: true }));
  await first;
  assert.equal(result.textContent.includes("8.8.8.8"), false);
  assert.equal(button.disabled, false);
  const second = button.onclick(); await flush();
  pending(response({ ip: "8.8.4.4", via_proxy: true }));
  await second;
  assert.match(result.textContent, /8\.8\.4\.4/);
  assert.match(result.textContent, /经本地代理/);
  const stopping = get("btn-core-toggle").onclick(); await flush();
  assert.equal(button.disabled, true);
  assert.equal(result.textContent.includes("8.8.4.4"), false);
  current = state(false);
  stopPending(response(current)); await stopping;
  assert.equal(button.disabled, true);
  current = state(true); interval(); await flush();
  const failed = button.onclick(); await flush();
  pending(response({ error: "fixture-private-secret" }, false));
  await failed;
  assert.equal(result.textContent, "检测失败，请稍后重试");
  current = state(true, "direct"); interval(); await flush();
  assert.equal(button.disabled, true);
  await button.onclick(); assert.equal(calls, 3);
  console.log("desktop exit observation UI: synthetic state/late response tests passed");
})().catch(error => { console.error(error); process.exitCode = 1; });
