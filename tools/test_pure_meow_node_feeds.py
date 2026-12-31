"""Run only the actual pinned Meow validation-only node-feed fixture offline."""
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

from prepare_meow_ffi import prepare, ROOT, TOOLCHAIN
from prepare_pure_profile import attach
from test_pure_meow_loader import stage_native_params


def main():
    # Require previously verified local Git objects and cached Cargo deps.
    # No controller, loopback socket test, engine start or network call.
    source = os.environ.get("MEOW_ANDROID_SOURCE")
    if not source:
        raise RuntimeError("set MEOW_ANDROID_SOURCE to the local pinned FFI repo")
    env = dict(os.environ, CARGO_NET_OFFLINE="true")
    with tempfile.TemporaryDirectory() as workspace:
        crate = Path(workspace) / "crate"
        prepare(Path(source), crate)
        attach(crate)
        stage_native_params(crate)
        shutil.copyfile(ROOT / "tools/fixtures/pure_meow_node_feeds.rs",
                        crate / "src/pure_meow_node_feeds.rs")
        with (crate / "src/lib.rs").open("a") as lib:
            lib.write("\n#[cfg(test)] mod pure_meow_node_feeds;\n")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked",
                   "--offline", "--lib", "pure_meow_node_feeds::direct_helpers_validate_exact_runtime",
                   "--", "--exact", "--test-threads=1"]
        result = subprocess.run(command, cwd=crate, env=env, stdout=subprocess.PIPE,
                                text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        if "test result: ok. 1 passed; 0 failed;" not in result.stdout:
            raise RuntimeError("Expected the exact validation-only pinned test")


if __name__ == "__main__":
    main()
