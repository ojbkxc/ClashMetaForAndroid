import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { OFFLINE } from "../model.mjs";
import { StatusLocalHostPort } from "../status-local-port.mjs";

const OWNER = "11".repeat(16);
const OTHER_OWNER = "22".repeat(16);
const HOST = "linux_headless";

function statusFrame({
  owner = OWNER,
  host = HOST,
  stateVersion = "1",
  state = "stopped",
  stoppedClean = state === "stopped",
  writePending = false,
} = {}) {
  return {
    version: 1,
    host,
    status: {
      version: 1,
      token: {
        owner,
        profile: null,
        generation: "0",
        state_version: stateVersion,
      },
      state,
      mode: null,
      capabilities: [],
      write_pending: writePending,
    },
    access: "unknown",
    stopped_clean: stoppedClean,
    read_capabilities: [],
  };
}

test("status port starts OFFLINE and admits strictly monotonic host frames", async () => {
  const frames = [
    statusFrame({ stateVersion: "3", state: "starting", stoppedClean: false }),
    statusFrame({ stateVersion: "4", state: "stopping", stoppedClean: false }),
    statusFrame({ stateVersion: "5", state: "stopped", stoppedClean: true }),
  ];
  const calls = [];
  const seen = [];
  const port = new StatusLocalHostPort(
    {
      read: async (scope) => {
        calls.push(["read", scope]);
        return frames.shift();
      },
      retire: (scope) => {
        calls.push(["retire", scope]);
      },
    },
    OWNER,
    HOST,
    (m) => seen.push(m),
  );

  assert.equal(port.model, OFFLINE);
  assert.equal(port.closed, false);

  assert.equal(await port.read(), true);
  assert.equal(port.model.connected, true);
  assert.equal(port.model.status.state, "starting");
  assert.equal(port.model.stoppedClean, false);

  assert.equal(await port.read(), true);
  assert.equal(port.model.status.state, "stopping");

  assert.equal(await port.read(), true);
  assert.equal(port.model.status.state, "stopped");
  assert.equal(port.model.stoppedClean, true);

  assert.equal(seen.length, 3);
  port.close();
  port.close();
  assert.equal(port.closed, true);
  assert.equal(port.model, OFFLINE);
  assert.equal(seen.at(-1), OFFLINE);
  assert.equal(calls.filter((c) => c[0] === "retire").length, 1);
  assert.deepEqual(calls.find((c) => c[0] === "retire")[1], { owner: OWNER, host: HOST });
  assert.equal(await port.read(), false);
});

test("foreign owner, wrong host, stale replay, malformed frame, or bridge error closes port", async () => {
  const badSecondFrames = [
    () => statusFrame({ owner: OTHER_OWNER, stateVersion: "6" }),
    () => statusFrame({ host: "linux_desktop", stateVersion: "6" }),
    () => statusFrame({ stateVersion: "5" }),
    () => statusFrame({ stateVersion: "4" }),
    () => ({ version: 1, host: HOST, status: { bad: true } }),
    () => {
      throw new Error("local transport disconnected");
    },
  ];

  for (const produceBad of badSecondFrames) {
    let step = 0;
    let retired = 0;
    const port = new StatusLocalHostPort(
      {
        read: async () => (step++ === 0 ? statusFrame({ stateVersion: "5" }) : produceBad()),
        retire: () => {
          retired++;
        },
      },
      OWNER,
      HOST,
    );

    assert.equal(await port.read(), true);
    assert.equal(port.model.connected, true);
    assert.equal(await port.read(), false);
    assert.equal(port.closed, true);
    assert.equal(port.model, OFFLINE);
    assert.equal(retired, 1);
    assert.equal(await port.read(), false);
  }
});

test("in-flight read ignores overlapping reads and never revives after close", async () => {
  let release;
  let retired = 0;
  const port = new StatusLocalHostPort(
    {
      read: () =>
        new Promise((resolve) => {
          release = () => resolve(statusFrame({ stateVersion: "2" }));
        }),
      retire: () => {
        retired++;
      },
    },
    OWNER,
    HOST,
  );

  const pending = port.read();
  assert.equal(await port.read(), false);
  port.close();
  release();
  assert.equal(await pending, false);
  assert.equal(port.closed, true);
  assert.equal(port.model, OFFLINE);
  assert.equal(retired, 1);
});

test("constructor rejects invalid bridge or scope and source has zero transport/storage APIs", () => {
  assert.throws(() => new StatusLocalHostPort(null, OWNER, HOST), TypeError);
  assert.throws(() => new StatusLocalHostPort({ read: async () => ({}) }, OWNER, HOST), TypeError);
  assert.throws(
    () => new StatusLocalHostPort({ read: async () => ({}), retire: () => {} }, "bad", HOST),
    TypeError,
  );
  assert.throws(
    () => new StatusLocalHostPort({ read: async () => ({}), retire: () => {} }, OWNER, "invalid_host"),
    TypeError,
  );

  const code = readFileSync(new URL("../status-local-port.mjs", import.meta.url), "utf8");
  assert(!/\b(?:fetch|WebSocket|XMLHttpRequest|EventSource|sendBeacon|postMessage|eval|Function|setInterval)\s*\(/.test(code));
  assert(!/\b(?:localStorage|sessionStorage|navigator\.serviceWorker|document\.cookie)\b/.test(code));
  assert(!/\.innerHTML\s*=|\.outerHTML\s*=|insertAdjacentHTML\(/.test(code));
});
