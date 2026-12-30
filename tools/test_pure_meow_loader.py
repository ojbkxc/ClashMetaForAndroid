"""Compile the pinned Android adapter on Linux and exercise its actual loader."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from prepare_meow_ffi import prepare, repository, ROOT, TOOLCHAIN
from prepare_pure_profile import attach


def main():
    with tempfile.TemporaryDirectory() as workspace:
        tmp = Path(workspace)
        source = os.getenv("MEOW_ANDROID_SOURCE")
        repo = repository(Path(source) if source else None, tmp, bool(source))
        crate = tmp / "crate"
        prepare(repo, crate)
        attach(crate)
        shutil.copyfile(ROOT / "tools/fixtures/pure_meow_loader.rs", crate / "src/pure_meow_loader.rs")
        with (crate / "src/lib.rs").open("a") as lib:
            lib.write("\n#[cfg(test)] mod pure_meow_loader;\n")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--lib",
                   "pure_meow_loader::", "--", "--test-threads=1"]
        result = subprocess.run(command, cwd=crate, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        if "test result: ok. 2 passed; 0 failed;" not in result.stdout:
            raise RuntimeError("Expected both pure Meow loader tests")


if __name__ == "__main__":
    main()
