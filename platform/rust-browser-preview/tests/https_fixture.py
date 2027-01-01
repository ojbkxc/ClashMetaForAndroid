"""Two synthetic HTTPS loopback origins for the optional native Wry viewer.

Only fixed HTML/routes, no real credentials/addresses or proxy data. Requires
a disposable test certificate/key for localhost. Do not bypass TLS in Wry
or install the certificate into a user's actual trust store. For the
native interactive test, the test platform must trust this fixture cert
through its isolated test configuration.
"""
from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import argparse
import http.client
import ssl
import threading

@contextmanager
def fixture(cert, key):
    counts = {"primary_root": 0, "primary_next": 0, "primary_popup": 0,
              "primary_download": 0, "primary_script": 0, "other": 0}
    counter_lock = threading.Lock()
    origins = {}
    def handler(primary):
        class Handler(BaseHTTPRequestHandler):
            def log_message(self, *args):
                pass
            def do_GET(self):
                path = self.path
                if not primary and path == "/":
                    name, body = "other", b"<h1>Other origin</h1>"
                elif primary and path == "/":
                    name = "primary_root"
                    body = (f'<!doctype html><html><head><title>Loopback specimen</title>'
                            f'<meta charset="utf-8"></head><body><h1>Origin fixture</h1>'
                            f'<a href="/next">Same-origin link</a><br>'
                            f'<a href="{origins["other"]}/">Other-origin link</a><br>'
                            f'<a href="/popup" target="_blank">Popup link</a><br>'
                            f'<a href="/download" download>Download link</a><br>'
                            f'<a href="/script-test">Script-choice test</a><br>'
                            f'<a href="http://localhost:{origins["port"]}/">HTTP link</a>'
                            f'</body></html>').encode()
                elif primary and path == "/script-test":
                    name = "primary_script"
                    body = (b'<!doctype html><h1 id="state">Script disabled</h1>'
                            b'<script nonce="fixture">document.querySelector("#state").textContent = "Script enabled";</script>'
                            b'<a href="/">Home</a>')
                elif primary and path in ("/next", "/popup", "/download"):
                    name = "primary_" + path[1:]
                    body = ("<h1>" + path[1:] + "</h1><a href='/'>Home</a>").encode()
                else:
                    self.send_error(404)
                    return
                with counter_lock:
                    counts[name] += 1
                self.send_response(200)
                self.send_header("Content-Type", "text/html; charset=utf-8")
                script = "'nonce-fixture'" if name == "primary_script" else "'none'"
                self.send_header("Content-Security-Policy",
                                 f"default-src 'none'; script-src {script}; connect-src 'none'; "
                                 "base-uri 'none'; form-action 'none'")
                if name == "primary_download":
                    self.send_header("Content-Disposition", 'attachment; filename="fixture.txt"')
                self.send_header("Cache-Control", "no-store")
                self.send_header("Content-Length", str(len(body)))
                self.end_headers()
                self.wfile.write(body)
        return Handler
    tls = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    tls.minimum_version = ssl.TLSVersion.TLSv1_2
    tls.load_cert_chain(cert, key)
    servers = []
    workers = []
    try:
        for primary in (True, False):
            srv = ThreadingHTTPServer(("127.0.0.1", 0), handler(primary))
            servers.append(srv)
            srv.socket = tls.wrap_socket(srv.socket, server_side=True)
        origins["port"] = servers[0].server_port
        origins["primary"] = f"https://localhost:{servers[0].server_port}"
        origins["other"] = f"https://localhost:{servers[1].server_port}"
        for srv in servers:
            worker = threading.Thread(target=srv.serve_forever, daemon=True)
            worker.start()
            workers.append(worker)
        yield origins, counts
    finally:
        for srv, worker in zip(servers, workers):
            srv.shutdown()
            srv.server_close()
            worker.join()
        for srv in servers[len(workers):]:
            srv.server_close()

def verified_get(port, cert, path):
    client = http.client.HTTPSConnection("localhost", port,
        context=ssl.create_default_context(cafile=cert), timeout=3)
    try:
        client.request("GET", path)
        result = client.getresponse()
        assert result.status == 200
        return result.read()
    finally:
        client.close()

def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--cert", required=True)
    parser.add_argument("--key", required=True)
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args()
    with fixture(args.cert, args.key) as (origins, counts):
        if args.self_test:
            body = verified_get(origins["port"], args.cert, "/")
            assert origins["other"].encode() in body
            assert b"Same-origin link" in body
            assert b"<h1>next</h1>" in verified_get(origins["port"], args.cert, "/next")
            assert counts["primary_root"] == counts["primary_next"] == 1
            assert counts["other"] == counts["primary_popup"] == counts["primary_download"] == 0
            print("Actual synthetic localhost TLS fixture PASS")
        else:
            print("Approved test origin:", origins["primary"], flush=True)
            print("After closing the candidate viewer, press Enter to inspect hit counts.", flush=True)
            input()
            print(counts)
            # Download request may reach server before the OS download handler
            # denies saving it; do not assert no HTTP request for that case.
            if counts["primary_root"] < 1 or counts["primary_next"] < 1 or counts["other"] or counts["primary_popup"]:
                raise SystemExit("Native fixture navigation evidence incomplete or rejected")
            print("Expected local navigation counters observed; separately verify no download file and cleanup result.")

if __name__ == "__main__":
    main()
