"""Compile the pinned Android adapter on Linux and exercise its actual loader."""
import os
import re
from pathlib import Path
import shutil
import subprocess
import tempfile

from prepare_meow_ffi import prepare, repository, ROOT, TOOLCHAIN
from prepare_pure_profile import attach


LOADER_TESTS = {
    "pure_meow_loader::strict_import_and_meow_loader_agree_on_mobile_protocols",
    "pure_meow_loader::prepared_runtime_starts_and_stops_on_a_one_mb_caller_stack",
    "pure_meow_node_feeds::direct_helpers_validate_exact_runtime",
}
LOADER_MODULES = ("pure_meow_loader", "pure_meow_node_feeds")


def verify_results(stdout):
    # A successful exit alone is insufficient: a test filter typo may run none.
    # Insist on the exact named successful receipts and zero ignored tests.
    names = re.findall(r"^test (pure_meow_\S+) \.\.\. ok$", stdout, re.MULTILINE)
    if (len(names) != len(LOADER_TESTS) or set(names) != LOADER_TESTS or
            not re.search(r"^test result: ok\. 3 passed; 0 failed; 0 ignored; 0 measured;",
                          stdout, re.MULTILINE)):
        raise RuntimeError("Expected all three pinned Meow loader tests")


def main():
    with tempfile.TemporaryDirectory() as workspace:
        tmp = Path(workspace)
        source = os.getenv("MEOW_ANDROID_SOURCE")
        repo = repository(Path(source) if source else None, tmp, bool(source))
        crate = tmp / "crate"
        prepare(repo, crate)
        attach(crate)
        # Both test modules share this exact prepared source and one Cargo
        # invocation. The new node-feed fixture is validation-only.
        with (crate / "src/lib.rs").open("a") as lib:
            for module in LOADER_MODULES:
                shutil.copyfile(ROOT / f"tools/fixtures/{module}.rs",
                                crate / f"src/{module}.rs")
                lib.write(f"\n#[cfg(test)] mod {module};\n")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--lib",
                   "pure_meow_", "--", "--format", "pretty", "--test-threads=1"]
        result = subprocess.run(command, cwd=crate, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        verify_results(result.stdout)


if __name__ == "__main__":
    main()
