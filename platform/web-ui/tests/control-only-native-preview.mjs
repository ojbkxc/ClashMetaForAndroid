// Test-only trusted native renderer harness. Not imported by main.mjs,
// not a browser IPC client, URL option, status server or approval path.
import { OFFLINE, ProjectionSessionFence } from "../model.mjs";
import { mountWorkspace } from "../ui.mjs";

export function createNativeControlStatusFixture(root) {
  let dispose = mountWorkspace(root, OFFLINE);
  let fence = null, version = null, used = false, closed = false;
  let watchdog = null;
  function paint(model) {
    dispose();
    dispose = mountWorkspace(root, model);
    if (model.connected) {
      const note = document.createElement("p");
      note.className = "fixture native-control-snapshot";
      note.setAttribute("role", "status");
      note.textContent = "单次授权状态快照 · 控制面验收 · 非实时，未验证代理或 VPN";
      root.querySelector(".toolbar").append(note);
    }
  }
  function retire() {
    if (closed) return;
    closed = true;
    if (watchdog !== null) clearTimeout(watchdog);
    fence?.close();
    paint(OFFLINE);
  }
  return Object.freeze({
    // Trusted test driver independently obtains owner/version from the actual
    // native authorization, never from the response or browser itself.
    begin(owner, expectedVersion) {
      if (closed || fence || !/^[1-9][0-9]{0,19}$/.test(expectedVersion)
          || BigInt(expectedVersion) > 18446744073709551615n) return false;
      fence = new ProjectionSessionFence(owner, "linux_headless");
      version = expectedVersion;
      return true;
    },
    publish(raw) {
      if (closed || used || !fence) return false;
      const model = fence.project(raw);
      if (!model?.connected || model.status.token.state_version !== version
          || model.status.token.generation !== "0" || model.status.token.profile !== null
          || model.status.state !== "starting" || model.status.mode !== null
          || model.status.writePending || model.stoppedClean || model.access !== "unknown"
          || model.capabilities.length || raw.status.capabilities.length) return false;
      used = true;
      paint(model);
      // Test viewport is ephemeral even if the native driver disconnects.
      // This is a historical frame, not an extension of the native lease.
      watchdog = setTimeout(retire, 2000);
      return true;
    },
    retire,
  });
}
