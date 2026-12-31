"""Explicit synthetic native fixture for local-web-status. No production browser auth.

Launches headless Chromium FIRST and emits BROWSER_READY so browser startup
never eats the Rust broker's MAX_SESSION_MS deadline. Then reads the one-shot
native handoff from stdin, hits the real Rust loopback HTTP listener with GET /
and authenticated POST /v1/status (headers injected only in Playwright route
continuation for that exact request), proves replay is rejected, and verifies
the response through the real Node StatusLocalHostPort + model.mjs.
"""
import json
import os
from pathlib import Path
import subprocess
import sys
from playwright.sync_api import sync_playwright


def main():
    port_module = Path(sys.argv[1]).resolve().as_uri()
    model_module = Path(sys.argv[2]).resolve().as_uri()
    with sync_playwright() as pw:
        browser = pw.chromium.launch(
            executable_path=os.environ.get("CHROMIUM_BINARY"),
            headless=True,
            args=[
                "--no-sandbox",
                "--disable-background-networking",
                "--disable-component-update",
                "--disable-sync",
                "--no-first-run",
                "--no-proxy-server",
            ],
        )
        context = browser.new_context(service_workers="block")
        page = context.new_page()
        sys.stdout.write("BROWSER_READY\n")
        sys.stdout.flush()

        handoff = json.load(sys.stdin)
        origin = handoff["origin"]
        assert origin.startswith("http://127.0.0.1:") and origin[len("http://127.0.0.1:"):].isdigit()
        auth = dict(handoff["headers"])
        seen = []

        def route(r):
            if r.request.url == origin + "/" and r.request.method == "GET":
                seen.append("boot")
                r.continue_()
            elif r.request.url == origin + "/v1/status" and r.request.method == "POST":
                seen.append("status")
                r.continue_(headers={**r.request.headers, **auth})
            else:
                r.abort()

        page.route("**/*", route)
        page.goto(origin + "/", wait_until="domcontentloaded", timeout=5000)
        assert page.title() == "Local read-only status session"
        assert "Local read-only status session" in page.locator("body").inner_text()
        secrets = (
            auth["authorization"],
            auth["authorization"].split(" ", 1)[1],
            auth["x-lxseek-csrf"],
            auth["x-lxseek-epoch"],
        )
        assert all(secret not in page.content() and secret not in page.url for secret in secrets)
        reply = page.evaluate(
            """async () => {
              const r = await fetch('/v1/status', { method: 'POST', credentials: 'omit', cache: 'no-store' });
              return {
                status: r.status,
                type: r.headers.get('content-type'),
                cache: r.headers.get('cache-control'),
                cors: r.headers.get('access-control-allow-origin'),
                body: await r.text(),
              };
            }"""
        )
        assert reply["status"] == 200 and reply["type"] == "application/json"
        assert "no-store" in reply["cache"] and reply["cors"] is None
        projection = json.loads(reply["body"])
        assert projection["host"] == handoff["host"]
        assert projection["status"]["token"]["owner"] == handoff["owner"]
        assert projection["status"]["token"]["state_version"] == handoff["stateVersion"]
        assert seen == ["boot", "status"]
        assert page.evaluate("() => localStorage.length === 0 && sessionStorage.length === 0")
        assert all(v not in page.content() for v in (auth["authorization"], auth["x-lxseek-csrf"]))

        # Verify one-shot replay fails after the single authenticated read.
        page.unroute("**/*")
        page.route(
            "**/*",
            lambda r: r.continue_() if r.request.url == origin + "/v1/status" else r.abort(),
        )
        rejected = page.evaluate(
            """async () => {
              try {
                await fetch('/v1/status', { method: 'POST', credentials: 'omit' });
                return false;
              } catch {
                return true;
              }
            }"""
        )
        assert rejected
        context.close()
        browser.close()

    js = r"""
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
const [portUrl, modelUrl] = process.argv.slice(1);
const { StatusLocalHostPort } = await import(portUrl);
const { OFFLINE, statusText } = await import(modelUrl);
const { owner, host, body } = JSON.parse(readFileSync(0, "utf8"));
let retired = 0;
const port = new StatusLocalHostPort(
  {
    read: async () => body,
    retire: () => { retired++; },
  },
  owner,
  host,
);
assert.equal(port.model, OFFLINE);
assert.equal(await port.read(), true);
assert.equal(port.model.connected, true);
assert.equal(port.model.status.state, "stopped");
assert.equal(port.model.stoppedClean, true);
assert.equal(statusText(port.model).label, "已停止");
// Replayed identical state_version must fail closed to OFFLINE and retire once.
assert.equal(await port.read(), false);
assert.equal(port.closed, true);
assert.equal(port.model, OFFLINE);
assert.equal(retired, 1);
port.close();
assert.equal(retired, 1);
"""
    subprocess.run(
        ["node", "--input-type=module", "-e", js, port_module, model_module],
        input=json.dumps({"owner": handoff["owner"], "host": handoff["host"], "body": projection}),
        text=True,
        check=True,
        capture_output=True,
        timeout=5,
    )
    print("real localhost Chromium web-status + StatusLocalHostPort PASS")


if __name__ == "__main__":
    main()
