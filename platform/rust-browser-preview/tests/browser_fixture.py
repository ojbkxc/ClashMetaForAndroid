"""Optional actual Chromium validation on disposable synthetic setup.

No real browser profiles, public HTTP, credentials or proxy management API.
This validates the bundled document/CSP, not native Wry isolation.
"""
from pathlib import Path
import os
from playwright.sync_api import sync_playwright

ROOT = Path(__file__).resolve().parents[1]
HTML = (ROOT / "fixtures/local-preview.html").read_text(encoding="utf-8")

def main():
    with sync_playwright() as p:
        browser = p.chromium.launch(
            executable_path=os.environ.get("CHROMIUM_BINARY"),
            headless=True,
            args=["--disable-background-networking", "--disable-component-update",
                  "--disable-sync", "--no-first-run", "--no-proxy-server"],
            chromium_sandbox=True,
        )
        context = browser.new_context(service_workers="block")
        page = context.new_page()
        attempted = []
        def block(route):
            attempted.append(route.request.method)
            route.abort()
        page.route("**/*", block)
        page.set_content(HTML, wait_until="domcontentloaded")
        assert page.title() == "BluePlanet · Local preview"
        assert page.get_by_text("Optional browser logic: unavailable", exact=False).is_visible()
        assert page.locator("a,input,form,iframe,script").count() == 0
        assert page.url == "about:blank"
        rejected = page.evaluate("""async () => {
            try { await fetch('https://fixture.invalid/no-network'); return false; }
            catch { return true; }
        }""")
        assert rejected and attempted == [], "CSP should reject before route interception"
        blocked = page.evaluate("""() => {
            const s = document.createElement('script');
            s.textContent = 'window.syntheticRan = true';
            document.head.appendChild(s);
            return window.syntheticRan === undefined;
        }""")
        assert blocked
        context.close()
        browser.close()
    print("Bundled inert document, actual Chromium CSP script/connect rejection PASS")

if __name__ == "__main__":
    main()
