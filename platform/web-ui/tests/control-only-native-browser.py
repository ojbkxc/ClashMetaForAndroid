#!/usr/bin/env python3
"""Test-only static asset browser driven by actual native publication stdin.

No state HTTP route, public listener, controller credentials or production
browser bridge. Real Chromium renders the unchanged WebUI components.
"""
from __future__ import annotations

import json
import os
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path
from threading import Thread
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
PAGE = "/tests/control-only-native-preview.html"
MODULE = "/tests/control-only-native-preview.mjs"
FILES = {
    PAGE, MODULE, "/model.mjs", "/ui.mjs", "/styles.css", "/globe-model.mjs",
    "/globe-view.mjs", "/globe-atlas.mjs", "/globe-texture.mjs",
    "/globe-earth-texture.jpg", "/brand-logo.png",
}
MIME = {".html": "text/html; charset=utf-8", ".mjs": "text/javascript; charset=utf-8",
        ".css": "text/css; charset=utf-8", ".jpg": "image/jpeg", ".png": "image/png"}
MAX_INPUT = 16_384 + 256


def main():
    # Assets, never host state, are served on an ephemeral loopback origin.
    assets = {path: ((ROOT / path[1:]).read_bytes(), MIME[Path(path).suffix]) for path in FILES}

    class Handler(BaseHTTPRequestHandler):
        def do_GET(self):
            if self.headers.get_all("Host") != [authority] or self.path not in assets:
                self.send_error(404)
                return
            data, mime = assets[self.path]
            self.send_response(200)
            self.send_header("Content-Type", mime)
            self.send_header("Content-Length", str(len(data)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("X-Content-Type-Options", "nosniff")
            self.send_header("X-Frame-Options", "DENY")
            self.send_header("Referrer-Policy", "no-referrer")
            self.end_headers()
            self.wfile.write(data)

        def log_message(self, *_):
            pass

    server = ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    authority = f"127.0.0.1:{server.server_port}"
    origin = f"http://{authority}"
    service = Thread(target=server.serve_forever, daemon=True)
    service.start()
    try:
        # Exact browser is supplied by the pinned test environment. No system
        # fallback or external page, no persistent browser profile.
        executable = Path(os.environ["CHROMIUM_BINARY"]).resolve(strict=True)
        with sync_playwright() as playwright:
            browser = playwright.chromium.launch(executable_path=str(executable), headless=True)
            try:
                assert browser.version == os.environ["CONTROL_BROWSER_EXPECTED_VERSION"]
                context = browser.new_context(viewport={"width": 360, "height": 800},
                                              reduced_motion="reduce", service_workers="block")
                blocked = []
                errors = []

                def route_assets(route):
                    request = route.request
                    url = urlsplit(request.url)
                    if (request.method != "GET" or url.scheme != "http" or
                            url.netloc != authority or url.path not in FILES or url.query or url.fragment):
                        blocked.append(True)
                        route.abort()
                    else:
                        route.continue_()

                context.route("**/*", route_assets)
                page = context.new_page()
                page.set_default_timeout(1800)
                page.on("pageerror", lambda _: errors.append(True))
                page.goto(origin + PAGE, wait_until="load", timeout=8000)
                fixture = page.evaluate_handle(
                    """async () => {
                      const {createNativeControlStatusFixture} =
                        await import('./control-only-native-preview.mjs');
                      return createNativeControlStatusFixture(document.getElementById('app'));
                    }""")
                assert page.locator(".status-head").inner_text() == "无法确认状态"
                page.wait_for_selector('.home-globe[data-texture="ready"]')
                print("BROWSER_READY", flush=True)

                line = sys.stdin.buffer.readline(MAX_INPUT + 1)
                assert 0 < len(line) <= MAX_INPUT and line.endswith(b"\n")
                data = json.loads(line)
                assert set(data) == {"owner", "version", "body"}
                assert fixture.evaluate("(f, x) => f.begin(x.owner, x.version)", data)
                # Independently expected native owner is not obtained from body.
                assert not fixture.evaluate("""(f, raw) => {
                    let foreign = structuredClone(raw);
                    foreign.status.token.owner = raw.status.token.owner === 'f'.repeat(32)
                        ? 'e'.repeat(32) : 'f'.repeat(32);
                    return f.publish(foreign);
                }""", data["body"])
                assert page.locator(".status-head").inner_text() == "无法确认状态"
                assert fixture.evaluate("(f, raw) => f.publish(raw)", data["body"])

                for width, height, scheme in [(320, 720, "light"), (844, 390, "dark"), (1280, 800, "light")]:
                    page.set_viewport_size({"width": width, "height": height})
                    page.emulate_media(color_scheme=scheme, reduced_motion="reduce")
                    assert page.locator(".status-head").inner_text() == "启动中"
                    assert page.locator(".native-control-snapshot").count() == 1
                    assert page.locator(".native-control-snapshot").inner_text().startswith("单次授权状态快照")
                    assert page.locator("nav button").count() == 1
                    assert page.locator(".traffic-rank,.node-card").count() == 0
                    assert page.get_by_text("当前模式", exact=True).count() == 0
                    assert page.locator(".home-globe").get_attribute("data-regions") == "0"
                    assert page.locator(".home-globe").get_attribute("data-current") == "no"
                    assert page.locator(".home-globe").get_attribute("data-moving") == "false"
                    assert page.locator("button.home-globe").count() == 0
                    assert not page.get_by_role("button", name="分流", exact=True).count()
                    assert page.evaluate("""() => {
                        const main=document.querySelector('main.main'), nav=document.querySelector('nav.nav');
                        return document.documentElement.scrollWidth<=innerWidth+1
                        && main.scrollWidth<=main.clientWidth+1
                        && nav.getBoundingClientRect().bottom<=innerHeight+1
                        && [...document.querySelectorAll('button')].filter(b=>b.getClientRects().length)
                            .every(b=>b.getBoundingClientRect().height>=47.9)
                        && document.getAnimations().length===0;
                    }""")
                assert not fixture.evaluate("(f, raw) => f.publish(raw)", data["body"])
                assert page.locator(".status-head").inner_text() == "启动中"
                assert not blocked and not errors
                print("BROWSER_VISIBLE", flush=True)

                # Native driver explicitly retires this exact view after its
                # one-shot authorization ends, before any new host capture.
                assert sys.stdin.buffer.readline(8) == b"RETIRE\n"
                fixture.evaluate("f => f.retire()")
                assert page.locator(".status-head").inner_text() == "无法确认状态"
                assert page.locator(".native-control-snapshot").count() == 0
                assert not fixture.evaluate("(f, raw) => f.publish(raw)", data["body"])
                assert not fixture.evaluate("(f, x) => f.begin(x.owner, x.version)", data)
                assert page.locator(".status-head").inner_text() == "无法确认状态"
                assert not blocked and not errors
                fixture.dispose()
                context.close()
            finally:
                browser.close()
    finally:
        server.shutdown()
        server.server_close()
        service.join(timeout=2)
    print("BROWSER_RETIRED", flush=True)


if __name__ == "__main__":
    main()
