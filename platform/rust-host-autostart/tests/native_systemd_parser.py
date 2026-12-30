"""Run a native systemd parser on bounded synthetic generated unit files.

No daemon, registration, activation, launcher execution, OS permission,
network probe or manager readback. This is an opt-in acceptance fixture,
not a native autostart adapter or a source of Capability/Ready receipts.
"""
from pathlib import Path
import os
import resource
import subprocess
import tempfile

MAX_UNIT_BYTES = 8192
DEADLINE_SECONDS = 10
CRATE = Path(__file__).resolve().parents[1]
GENERATOR = CRATE / "target/startup-parser/debug/examples/synthetic_descriptor"
PARSER = Path("/usr/bin/systemd-analyze")
UNIT_NAME = "lxseek-managed-host.service"


def require(condition, message):
    if not condition:
        raise RuntimeError(message)


def limit_fixture_output():
    resource.setrlimit(resource.RLIMIT_FSIZE, (MAX_UNIT_BYTES, MAX_UNIT_BYTES))


def run_generated_fixture(unit, launcher, env, root):
    # The compiled existing generator is the sole source of the positive
    # fixture; do not reconstruct or copy the expected unit here.
    with unit.open("xb") as output:
        result = subprocess.run(
            [str(GENERATOR), "linux-user", str(launcher)],
            cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=output,
            stderr=subprocess.DEVNULL, timeout=DEADLINE_SECONDS,
            preexec_fn=limit_fixture_output, check=False,
        )
    require(result.returncode == 0, "native descriptor generation failed")
    with unit.open("rb") as source:
        content = source.read(MAX_UNIT_BYTES + 1)
    require(0 < len(content) <= MAX_UNIT_BYTES, "descriptor size invalid")
    return content


def verify_unit(unit, env, root, *, expected, label):
    # verify constructs an offline test manager; --generators=no prevents
    # even unit generators from executing. No generic command or path input.
    result = subprocess.run(
        [str(PARSER), "--user", "--man=no", "--generators=no",
         "--recursive-errors=no", "--no-pager", "verify", str(unit)],
        cwd=root, env=env, stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL, timeout=DEADLINE_SECONDS, check=False,
    )
    require(result.returncode == expected,
            f"{label}: expected native parser exit {expected}, got {result.returncode}")


def main():
    require(os.geteuid() != 0, "ordinary user required for this fixture")
    require(GENERATOR.is_file() and GENERATOR.stat().st_mode & 0o100,
            "build the existing synthetic_descriptor example first")
    require(PARSER.is_file(), "native systemd-analyze unavailable")
    with tempfile.TemporaryDirectory(prefix="lxseek parser-", dir="/tmp") as stage:
        root = Path(stage)
        for name in ("home", "run", "units", "config", "data", "cache"):
            (root / name).mkdir(mode=0o700)
        # No actual user config, current session/system bus or inherited
        # environment. The only unit search locations outside the fixture
        # are standard installed systemd *user* unit directories, read-only.
        env = {
            "LC_ALL": "C", "PATH": "/usr/bin:/bin", "HOME": str(root / "home"),
            "XDG_RUNTIME_DIR": str(root / "run"),
            "XDG_CONFIG_HOME": str(root / "config"),
            "XDG_CONFIG_DIRS": str(root / "config"),
            "XDG_DATA_HOME": str(root / "data"),
            "XDG_DATA_DIRS": str(root / "data"),
            "XDG_CACHE_HOME": str(root / "cache"),
            "DBUS_SESSION_BUS_ADDRESS": "unix:path=" + str(root / "no-session-bus"),
            "DBUS_SYSTEM_BUS_ADDRESS": "unix:path=" + str(root / "no-system-bus"),
            "SYSTEMD_UNIT_PATH": f"{root / 'units'}:/usr/lib/systemd/user:/lib/systemd/user",
        }
        unit = root / "units" / UNIT_NAME
        launcher = root / "lxseek-managed-host"
        marker = root / "unexpected-launch"
        # Synthetic only. A parser must never invoke even this inert
        # launcher; the marker would make any unexpected invocation fail.
        launcher.write_text(f"#!/bin/sh\nprintf unexpected > '{marker}'\nexit 77\n", encoding="ascii")
        launcher.chmod(0o700)
        valid = run_generated_fixture(unit, launcher, env, root)
        verify_unit(unit, env, root, expected=0, label="generated user unit")

        # Native syntax acceptance is deliberately not trusted policy.
        # Restart=always can parse but existing observer exact policy rejects it.
        require(valid.count(b"Restart=no\n") == 1, "fixture policy changed")
        unit.write_bytes(valid.replace(b"Restart=no\n", b"Restart=always\n"))
        verify_unit(unit, env, root, expected=0, label="syntax-valid policy drift")

        lines = valid.splitlines(keepends=True)
        exec_lines = [line for line in lines if line.startswith(b"ExecStart=")]
        require(len(exec_lines) == 1, "fixture execution shape changed")
        unit.write_bytes(b"".join(line for line in lines if line != exec_lines[0]))
        verify_unit(unit, env, root, expected=1, label="missing ExecStart")

        unit.write_bytes(valid)
        launcher.unlink()
        verify_unit(unit, env, root, expected=1, label="missing launcher")
        require(not marker.exists(), "unexpected launcher execution")
    # Explicitly scoped receipt; no claim of native registration/readback.
    print("native systemd user-unit parser fixtures: 4/4 (syntax only; no activation)")


if __name__ == "__main__":
    main()
