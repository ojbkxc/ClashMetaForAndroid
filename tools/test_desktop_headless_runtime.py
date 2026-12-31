"""Synthetic Linux headless health/quit; never starts a core or touches user state."""
import json
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def require(ok):
    if not ok:
        raise RuntimeError("headless runtime acceptance failed")


def main(binary):
    with tempfile.TemporaryDirectory(prefix="lxseek-headless-fixture-") as d:
        runtime = Path(d) / "runtime.json"
        proc = subprocess.Popen([str(Path(binary).resolve()), "--service", "--port", "0", "--data-dir", d],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE)
        try:
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            deadline = time.monotonic() + 15
            info = None
            while time.monotonic() < deadline:
                require(proc.poll() is None)
                if runtime.is_file():
                    info = json.loads(runtime.read_bytes())
                    require(stat.S_IMODE(runtime.stat().st_mode) == 0o600)
                    require(info["pid"] == proc.pid and 0 < info["port"] <= 65535)
                    require(isinstance(info["token"], str) and len(info["token"]) == 48)
                    url = f"http://127.0.0.1:{info['port']}"
                    try:
                        req = urllib.request.Request(url + "/api/health", headers={"X-Lxseek-Token": info["token"]})
                        with opener.open(req, timeout=1) as r:
                            health = json.load(r)
                            require(r.status == 200 and health["app"] == "lxseek-desktop" and health["pid"] == proc.pid)
                        break
                    except (urllib.error.URLError, TimeoutError):
                        pass
                time.sleep(0.05)
            else:
                raise RuntimeError("headless health timed out")
            # Test the same isolated child only, and never start its core.
            for headers in ({}, {"X-Lxseek-Token": "synthetic-invalid"}):
                req = urllib.request.Request(url + "/api/health", headers=headers)
                try:
                    with opener.open(req, timeout=1):
                        raise RuntimeError("unauthenticated health request succeeded")
                except urllib.error.HTTPError as error:
                    require(error.code == 401)
            req = urllib.request.Request(url + "/api/app/quit", data=b"", method="POST",
                                         headers={"X-Lxseek-Token": info["token"]})
            with opener.open(req, timeout=3) as r:
                require(r.status == 200)
            out, err = proc.communicate(timeout=10)
            require(proc.returncode == 0 and not runtime.exists())
            require(f"LXSEEK_SERVICE_URL={url}/".encode() in out)
            require(b"LXSEEK_RUNTIME_FILE=" in out)
            both = out + err
            require(info["token"].encode() not in both)
            require(b"LXSEEK_SERVICE_TOKEN=" not in both and b"LXSEEK_OPEN_URL=" not in both)
        except BaseException:
            # Only handle the subprocess created by this test; never emit captured output or credential.
            if proc.poll() is None:
                proc.terminate()
                try:
                    proc.communicate(timeout=3)
                except subprocess.TimeoutExpired:
                    proc.kill()
                    proc.communicate(timeout=3)
            raise RuntimeError("headless runtime acceptance failed") from None
    print("headless private runtime and authenticated health/quit: passed")


if __name__ == "__main__":
    main(sys.argv[1])
