"""Synthetic Linux headless health/quit; never starts a core or touches user state."""
import json
import os
from pathlib import Path
import stat
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def require(ok):
    if not ok:
        raise RuntimeError("headless runtime acceptance failed")


def main(binary, default_headless=False):
    # Test a standalone copy, not a binary with access to the repository's
    # web-ui directory by its working directory or executable directory.
    with tempfile.TemporaryDirectory(prefix="lxseek-embedded-only-") as d:
        isolated = Path(d) / Path(binary).name
        shutil.copy2(Path(binary).resolve(), isolated)
        _verify(isolated, default_headless)


def _verify(binary, default_headless=False):
    command = [str(Path(binary).resolve())]
    if default_headless:
        require(subprocess.check_output(command + ["--build-flavor"], text=True).strip() == "headless")
    else:
        command += ["--service"]
    # Test on a genuinely display-less process, never a user's GUI session.
    env = dict(os.environ)
    for key in ("DISPLAY", "WAYLAND_DISPLAY", "XAUTHORITY"):
        env.pop(key, None)
    with tempfile.TemporaryDirectory(prefix="lxseek-headless-fixture-") as d:
        runtime = Path(d) / "runtime.json"
        proc = subprocess.Popen(command + ["--port", "0", "--data-dir", d],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, env=env,
                                cwd=Path(binary).resolve().parent)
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
            # Verify all served assets byte-for-byte against the build's
            # independent source inputs, with no standalone web-ui directory.
            require(not (Path(binary).resolve().parent / "web-ui").exists())
            platform = Path(__file__).resolve().parents[1] / "platform"
            assets = {
                "/": platform / "rust-desktop-app/ui/desktop.html",
                "/index.html": platform / "rust-desktop-app/ui/desktop.html",
                "/styles.css": platform / "web-ui/styles.css",
                "/desktop.css": platform / "rust-desktop-app/ui/desktop.css",
                "/desktop.js": platform / "rust-desktop-app/ui/desktop.js",
                "/brand-logo.png": platform / "web-ui/brand-logo.png",
                "/globe-earth-texture.jpg": platform / "web-ui/globe-earth-texture.jpg",
            }
            for path, source in assets.items():
                expected = source.read_bytes()
                with opener.open(url + path, timeout=2) as response:
                    require(response.status == 200 and response.read(len(expected) + 1) == expected)
            request = urllib.request.Request(url + "/api/state",
                headers={"X-Lxseek-Token": info["token"]})
            with opener.open(request, timeout=2) as response:
                state = json.load(response)
                require(state["service_mode"] is True and state["has_tray"] is False
                        and state["profiles_count"] == 0 and state["core"]["running"] is False)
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

    # Verify --print-systemd-unit outputs a valid SIGTERM-managed user unit.
    unit_out = subprocess.check_output(
        [str(Path(binary).resolve()), "--print-systemd-unit"], text=True,
        cwd=Path(binary).resolve().parent,
    )
    require("[Service]" in unit_out and "--service" in unit_out and "KillSignal=SIGTERM" in unit_out)

    # Verify SIGTERM cleanly stops --service mode and removes runtime.json.
    with tempfile.TemporaryDirectory(prefix="lxseek-headless-sigterm-") as d:
        runtime = Path(d) / "runtime.json"
        proc = subprocess.Popen(
            command + ["--port", "0", "--data-dir", d],
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            env=env,
            cwd=Path(binary).resolve().parent,
        )
        try:
            deadline = time.monotonic() + 15
            while time.monotonic() < deadline:
                require(proc.poll() is None)
                if runtime.is_file():
                    break
                time.sleep(0.05)
            else:
                raise RuntimeError("sigterm runtime.json timed out")
            proc.terminate()
            proc.communicate(timeout=10)
            require(proc.returncode == 0 and not runtime.exists())
        except BaseException:
            if proc.poll() is None:
                proc.kill()
                proc.communicate(timeout=3)
            raise RuntimeError("headless SIGTERM cleanup acceptance failed") from None

    print("headless embedded assets, private runtime, authenticated health/quit, systemd unit, and SIGTERM cleanup: passed")


if __name__ == "__main__":
    main(sys.argv[1], default_headless="--default-headless" in sys.argv[2:])
