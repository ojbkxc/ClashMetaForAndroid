#!/usr/bin/env python3
"""Linux X11 test-only acceptance of the exact source-built inert viewer.

Run inside a fresh no-network namespace and private display/session. Never
extract or launch a reviewed candidate archive, origin viewer, or user data.
"""
import errno
import hashlib
import os
import pathlib
import pty
import re
import select
import signal
import subprocess
import sys
import time

TITLE = "BluePlanet — Local preview"
PROMPT = b"Type PREVIEW to open: "
def run(*args, **kw):
    return subprocess.run(args, check=True, timeout=10, **kw)

def wait_for(predicate, timeout=15):
    until = time.monotonic() + timeout
    while time.monotonic() < until:
        result = predicate()
        if result:
            return result
        time.sleep(.15)
    raise AssertionError("timed out waiting for native acceptance evidence")

def windows():
    output = run("wmctrl", "-lp", capture_output=True, text=True).stdout
    results = []
    for line in output.splitlines():
        fields = line.split(maxsplit=4)
        if len(fields) == 5 and fields[4] == TITLE:
            results.append((fields[0], int(fields[2])))
    return results

def processes():
    result = {}
    for p in pathlib.Path("/proc").iterdir():
        if not p.name.isdecimal():
            continue
        try:
            tail = (p / "stat").read_text().rsplit(")", 1)[1].split()
            result[int(p.name)] = (int(tail[1]), tail[0], tail[19])
        except (OSError, IndexError, ValueError):
            pass
    return result

def descendants(pid):
    snapshot = processes()
    parents = {pid}
    found = {}
    while True:
        more = {i: data[2] for i,data in snapshot.items()
                if data[0] in parents and i not in parents}
        if not more:
            return found
        found.update(more)
        parents.update(more)

def still_alive(identities):
    current = processes()
    return [pid for pid,start in identities.items()
            if pid in current and current[pid][2] == start and current[pid][1] != "Z"]

def prompt(fd, process):
    data = bytearray()
    deadline = time.monotonic() + 10
    while PROMPT not in data and time.monotonic() < deadline:
        if process.poll() is not None or len(data) > 8192:
            break
        if select.select([fd], [], [], .25)[0]:
            try:
                data.extend(os.read(fd, 1024))
            except OSError as error:
                if error.errno == errno.EIO:
                    break
                raise
    if PROMPT not in data:
        raise AssertionError("exact native TTY confirmation prompt missing")

def launch(binary, answer):
    master, slave = pty.openpty()
    try:
        child = subprocess.Popen([binary, "--show-local-preview"],
                                 stdin=slave, stdout=slave, stderr=slave,
                                 start_new_session=True)
    finally:
        os.close(slave)
    try:
        prompt(master, child)
        assert not windows(), "window appeared before consent"
        os.write(master, answer + b"\n")
        return child, master
    except BaseException:
        child.kill()
        child.wait()
        os.close(master)
        raise

def close_child(child, fd):
    try:
        if child.poll() is None:
            os.killpg(child.pid, signal.SIGKILL)
        child.wait(timeout=10)
    finally:
        os.close(fd)

def screenshot_text(window):
    pixels = run("import", "-window", window, "png:-", capture_output=True).stdout
    # OCR detects actual document rendering rather than merely a title/window.
    # Pixels only come from this isolated virtual synthetic display.
    output = run("tesseract", "stdin", "stdout", "--psm", "6",
                 input=pixels, capture_output=True).stdout.decode("utf-8").lower()
    normalized = re.sub(r"\s+", " ", output)
    if ("local preview" in normalized and
        "built-in document is inert" in normalized and
        "optional browser logic" in normalized and
        "unavailable in this preview" in normalized):
        return hashlib.sha256(pixels).hexdigest()
    return None

def accept(binary):
    assert not windows(), "display already contains preview windows"
    # Pipes may supply identical words, but are not a local terminal.
    result = run(binary, "--show-local-preview", input=b"PREVIEW\n", capture_output=True)
    assert b"local TTY are required" in result.stderr
    assert not windows()
    child, fd = launch(binary, b"NO")
    try:
        assert child.wait(timeout=10) == 0 and not windows()
    finally:
        close_child(child, fd)
    child, fd = launch(binary, b"PREVIEW")
    observed = {}
    try:
        def ready():
            observed.update(descendants(child.pid))
            matching = windows()
            if matching:
                assert len(matching) == 1 and matching[0][1] == child.pid
                return matching[0][0]
            assert child.poll() is None, "native viewer exited before rendering"
        window = wait_for(ready, 20)
        def rendered():
            observed.update(descendants(child.pid))
            assert child.poll() is None
            return screenshot_text(window)
        digest = wait_for(rendered, 30)
        observed.update(descendants(child.pid))
        assert observed, "expected native WebKit helper process was not observed"
        run("wmctrl", "-ic", window)
        assert child.wait(timeout=20) == 0, "normal window close failed"
        wait_for(lambda: not windows() and not still_alive(observed), 20)
        print("linux_native_inert_preview_rendered_and_closed=true")
        print("synthetic_window_png_sha256=" + digest)
        print("observed_descendant_process_identities_drained=true")
    finally:
        close_child(child, fd)

if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("provide exact source-built preview executable and SHA256")
    binary = str(pathlib.Path(sys.argv[1]).resolve(strict=True))
    if pathlib.Path(binary).name != "lxseek-browser-preview":
        raise SystemExit("only inert preview binary accepted")
    if hashlib.sha256(pathlib.Path(binary).read_bytes()).hexdigest() != sys.argv[2]:
        raise SystemExit("source-built binary digest mismatch")
    # namespace contains no default route or external interface.
    links = run("ip", "-o", "link", "show", capture_output=True, text=True).stdout
    assert len(links.splitlines()) == 1 and re.match(r"^\d+: lo:", links)
    assert not run("ip", "route", "show", capture_output=True, text=True).stdout.strip()
    assert not run("ip", "-6", "route", "show", capture_output=True, text=True).stdout.strip()
    accept(binary)
