// Run with Node.js; no browser, network or dependencies are required.
const assert = require("node:assert/strict");
const fs = require("node:fs");
const path = require("node:path");
const source = fs.readFileSync(path.join(__dirname, "desktop.js"), "utf8");
const start = source.indexOf("  function formatUpdatedAt(epochSec) {");
const end = source.indexOf("\n  function latencyValue", start);
assert(start >= 0 && end > start, "profile renderer fixture needs updating");

function element(tag) {
  return {
    tag, children: [], textContent: "", className: "",
    append(...children) { this.children.push(...children); },
    set innerHTML(value) { this.children = []; },
  };
}
const elements = {"profiles-count": element("count"), "profiles-list": element("list")};
const calls = [];
const profiles = [
  {
    id: "remote", name: "Remote", bytes: 1024, source_present: true, updated_at_epoch: 1893456000,
    source_url: "https://example.invalid/private-path?token=private-query",
  },
  {
    id: "local", name: "Local", bytes: 2048, source_present: false,
    source_url: "https://example.invalid/legacy-path",
  },
  {
    id: "old", name: "Older payload", bytes: 512,
    source_url: "https://example.invalid/legacy-secret",
  },
];
async function api(endpoint, options) {
  calls.push({endpoint, options});
  if (endpoint === "/api/profiles") return {profiles, active_profile_id: "remote"};
  if (endpoint === "/api/profiles/refresh") return {};
  throw new Error("unexpected API call");
}
// Extract only the trusted repository's renderer. API data is purely synthetic.
const refreshProfiles = new Function(
  "api", "$", "document", "formatSubscriptionSummary", "renderState", "showToast",
  source.slice(start, end) + "\nreturn refreshProfiles;"
)(
  api, id => elements[id], {createElement: element}, () => "", () => {}, () => {},
);
function collectText(node) {
  return [node.textContent, ...node.children.flatMap(collectText)];
}
function refreshButton(row) {
  return row.children[1].children.find(button => button.textContent === "更新");
}
(async () => {
  await refreshProfiles();
  const rows = elements["profiles-list"].children;
  assert.equal(rows.length, 3);
  const text = rows.flatMap(collectText).join(" ");
  for (const secret of ["private-path", "private-query", "legacy-path", "legacy-secret"]) {
    assert(!text.includes(secret), "private source reached the UI");
  }
  assert(text.includes("订阅链接") && text.includes("本地配置"));
  assert.match(rows[0].children[0].children[1].textContent, /更新于 \d{4}-\d{2}-\d{2} \d{2}:\d{2}/);
  assert(!rows[1].children[0].children[1].textContent.includes("更新于"));
  assert(!rows[2].children[0].children[1].textContent.includes("更新于"));
  const remote = refreshButton(rows[0]);
  assert(remote);
  assert(!refreshButton(rows[1]));
  assert(!refreshButton(rows[2]));
  await remote.onclick();
  const refresh = calls.find(call => call.endpoint === "/api/profiles/refresh");
  assert.deepEqual(JSON.parse(refresh.options.body), {id: "remote"});
  assert(!JSON.stringify(calls).includes("private-query"));
  console.log("synthetic profile source projection and refresh action passed");
})().catch(error => {
  console.error(error);
  process.exitCode = 1;
});
