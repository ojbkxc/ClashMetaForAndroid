"""Explicit future native acceptance. Requires exact independently verified
official artifact and native AF_UNIX isolation gate. No automatic download,
configuration, service, IP network, or alternate executable.
"""
import errno
import os
from pathlib import Path
import pty
import re
import select
import shutil
import signal
import subprocess
import sys
import tempfile
import time


def assert_case(condition, label):
    if not condition:
        raise RuntimeError(label)


def run_pty(argv, answer):
    pid, fd = pty.fork()
    if pid == 0:
        os.execv(argv[0], argv)
    result = None
    try:
        end = time.monotonic() + 75
        output = bytearray()
        answered = False
        eof = False
        while time.monotonic() < end:
            if not eof and select.select([fd], [], [], 0.05)[0]:
                try:
                    data = os.read(fd, 1024)
                except OSError as error:
                    if error.errno != errno.EIO:
                        raise
                    data = b""
                if data:
                    output.extend(data)
                    assert_case(len(output) <= 8192, "PTY output limit")
                    match = re.search(rb"Type exactly (RUN [0-9a-f]{32}) within", output)
                    if match and not answered:
                        assert_case(answer is not None, "unexpected approval prompt")
                        line = match[1] if answer else b"DENY"
                        assert_case(os.write(fd, line + b"\n") == len(line) + 1, "PTY write")
                        answered = True
                else:
                    eof = True
            if result is None:
                done, status = os.waitpid(pid, os.WNOHANG)
                if done:
                    result = os.waitstatus_to_exitcode(status)
            if result is not None and eof:
                return result, bytes(output), answered
        raise RuntimeError("PTY deadline")
    finally:
        os.close(fd)
        if result is None:
            # Exact unreaped child only; no PID enumeration or foreign process.
            try:
                os.kill(pid, signal.SIGKILL)
            except ProcessLookupError:
                pass
            os.waitpid(pid, 0)


def main():
    assert_case(len(sys.argv) == 2, "provide only exact verified engine path")
    engine = Path(sys.argv[1])
    assert_case(engine.is_absolute() and engine.resolve() == engine, "canonical engine path")
    cli = Path(__file__).resolve().parents[1] / "target/release/lxseek-control-fixture"
    assert_case(cli.is_file(), "build the opt-in release CLI first")
    root = Path(tempfile.mkdtemp(prefix="mcf-cli-", dir="/tmp"))
    def workspace(name):
        p = root / name
        p.mkdir(mode=0o700)
        return p
    def argv(work, exe=engine):
        return [str(cli), "--engine", str(exe), "--workspace", str(work)]
    # All workspaces are fresh, synthetic and private. On any failure
    # preserve the fixture evidence, rather than deleting unknown residue.
    no_tty = workspace("no-tty")
    result = subprocess.run(argv(no_tty), start_new_session=True, stdin=subprocess.DEVNULL,
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=10)
    assert_case(result.returncode == 3 and not list(no_tty.iterdir()), "no-TTY rejection")
    denied = workspace("denied")
    status, _, answered = run_pty(argv(denied), False)
    assert_case(status == 3 and answered and not list(denied.iterdir()), "real TTY denial")
    wrong = workspace("wrong-pin")
    wrong_file = root / "wrong"
    wrong_file.write_bytes(b"synthetic incorrect pin")
    wrong_file.chmod(0o500)
    status, _, answered = run_pty(argv(wrong, wrong_file), None)
    assert_case(status == 4 and not answered and not list(wrong.iterdir()), "wrong pin rejection")
    accepted = workspace("approved")
    status, text, answered = run_pty(argv(accepted), True)
    receipt = b'{"control_only_verified":true,"stopped":true,"lifecycle_ready":false,"data_plane_verified":false}'
    assert_case(status == 0 and answered and receipt in text, "official control-only receipt")
    assert_case({p.name for p in accepted.iterdir()} == {"j", "r"} and not list((accepted / "r").iterdir()),
                "owned clean stage and retained journal")
    shutil.rmtree(root)  # all controlled fixtures definitively settled
    print("native CLI PTY 4/4; control_only_verified=true; lifecycle_ready=false; data_plane_verified=false")


if __name__ == "__main__":
    main()
