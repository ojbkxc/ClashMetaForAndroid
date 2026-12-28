#!/usr/bin/env python3
"""Apply (or reverse) only the checked-in, pinned Mihomo patches.

The pinned submodule remains an upstream commit. Do not update, reset or
commit the submodule here. A changed upstream hunk fails the build so it
cannot silently lose instrumentation or scheduling guards.
Repeated invocations are safe.
"""

from __future__ import annotations

import argparse
from pathlib import Path
import subprocess


def apply(core: Path, patches: list[Path], revert: bool = False) -> None:
    if not patches:
        raise RuntimeError("No Mihomo diagnostic patches found")
    if not (core / "adapter" / "adapter.go").is_file():
        raise RuntimeError("Mihomo source unavailable; initialize submodules")

    def git(*args: str, capture: bool = True) -> subprocess.CompletedProcess:
        return subprocess.run(
            ["git", "-C", str(core), "apply", *args],
            capture_output=capture,
            check=False,
        )

    pending = []
    direction = ["--reverse"] if revert else []
    opposite = [] if revert else ["--reverse"]
    ordered = reversed(patches) if revert else patches
    for patch in ordered:
        patch = str(patch.resolve())
        if git("--check", *direction, patch).returncode == 0:
            pending.append(patch)
        elif git("--check", *opposite, patch).returncode != 0:
            raise RuntimeError(f"Mihomo diagnostic patch drift: {Path(patch).name}")

    # Validate the whole set before making any edits, and use Git's default
    # all-or-nothing patch application (never --reject).
    if pending:
        if git("--check", *direction, *pending, capture=False).returncode:
            raise RuntimeError("Mihomo diagnostic patches cannot apply together")
        if git(*direction, *pending, capture=False).returncode:
            raise RuntimeError("Mihomo diagnostic patch application failed")

    for patch in patches:
        if git("--check", *opposite, str(patch.resolve())).returncode != 0:
            raise RuntimeError(f"Mihomo diagnostic patch verification failed: {patch.name}")


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--revert", action="store_true")
    args = parser.parse_args()
    root = Path(__file__).resolve().parents[1]
    try:
        apply(root / "core/src/foss/golang/clash",
              sorted((root / ".github/mihomo-patch").glob("*.patch")), args.revert)
    except RuntimeError as exc:
        parser.exit(1, f"{exc}\n")


if __name__ == "__main__":
    main()
