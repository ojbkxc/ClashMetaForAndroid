// Host-only contract fixture. Receives a verified synthetic IPC projection
// on stdin, NOT a browser transport and NOT imported by production main.mjs.
import assert from "node:assert/strict";
import {
  OFFLINE, ProjectionSessionFence, availablePages, canReadRoutes
} from "../model.mjs";

const [owner, version, expectedState, pending, clean] = process.argv.slice(2);
assert.ok(/^[0-9a-f]{32}$/.test(owner));
assert.ok(/^[1-9][0-9]*$/.test(version));
let body = Buffer.alloc(0);
for await (const chunk of process.stdin) {
  assert.ok(body.length + chunk.length <= 16384);
  body = Buffer.concat([body, chunk]);
}
const raw = JSON.parse(body.toString("utf8"));
const fence = new ProjectionSessionFence(owner, "linux_headless");
const foreign = structuredClone(raw);
foreign.status.token.owner = owner === "f".repeat(32) ? "e".repeat(32) : "f".repeat(32);
// A valid-looking other owner can't establish this session.
assert.equal(fence.project(foreign), null);
const model = fence.project(raw);
assert.ok(model?.connected);
assert.equal(model.host, "linux_headless");
assert.equal(model.status.token.owner, owner);
assert.equal(model.status.token.state_version, version);
assert.equal(model.status.token.generation, "0");
assert.equal(model.status.token.profile, null);
assert.equal(model.status.state, expectedState);
assert.equal(model.status.mode, null);
assert.equal(model.status.writePending, pending === "true");
assert.equal(model.stoppedClean, clean === "true");
assert.deepEqual(raw.status.capabilities, []);
assert.deepEqual(model.capabilities, []);
assert.deepEqual(availablePages(model), ["home"]);
assert.equal(canReadRoutes(model), false);
assert.equal(model.access, "unknown");
assert.equal(model.traffic, null);
assert.equal(model.ranking, null);
// Neither a duplicate publication nor an old callback on a retired host
// instance may reopen the presentation.
assert.equal(fence.project(raw), null);
assert.equal(fence.close(), OFFLINE);
assert.equal(fence.project(raw), null);
