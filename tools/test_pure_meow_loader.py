"""Compile the pinned Android adapter on Linux and exercise its actual loader."""
import hashlib
import json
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
    "pure_meow_legacy_primary::accepted_installed_legacy_primaries_validate_without_conversion",
}
OFFLINE_CLASH_TESTS = {
    "offline_meow_clash_profile::ordinary_static_clash_profile_reaches_pinned_offline_loader",
    "offline_meow_clash_profile::advanced_profile_is_never_silently_simplified",
}
LOADER_MODULES = ("pure_meow_loader", "pure_meow_node_feeds", "pure_meow_legacy_primary",
                  "offline_meow_clash_profile")
LEGACY_PRIMARIES = ("native-static", "old-singbox-nodes")
LEGACY_SOURCE = ROOT / "platform/rust-profile-import/tests/fixtures/legacy_go"


def verify_empty_provider_fixture(root=ROOT):
    # The pinned FFI does not directly depend on sha2. Verify the exact
    # synthetic Go/Rust oracle input before staging any Rust host tests.
    rust = (root / "tools/fixtures/offline_meow_clash_profile.rs").read_bytes()
    go = (root / "core/src/main/golang/native/config/rust_empty_providers_test.go").read_bytes()
    parts = []
    for name in (b"STATIC", b"SAFE_OPTIONS"):
        found = re.findall(rb'(?m)^const ' + name + rb': &str = r#"([^"]*)"#;$', rust)
        if len(found) != 1:
            raise RuntimeError("Missing exact synthetic Rust oracle input")
        parts.append(found[0])
    found = re.findall(rb'(?m)^const emptyProviderStaticFixture = `([^`]*)`$', go)
    combined = b"".join(parts)
    if (len(found) != 1 or combined != found[0] or
            hashlib.sha256(combined).hexdigest() !=
            "c25b9719c18f28404f9e7a2df2d117bbf73699afd5896db913e389793515ad0b"):
        raise RuntimeError("Empty-provider oracle inputs no longer exactly match")


def stage_legacy_primaries(crate, source=LEGACY_SOURCE):
    # Never import arbitrary files or unsupported profiles into this fixture.
    # Check both exact source commitments before exposing any fixture bytes
    # to the prepared host crate. No converter or user data is involved.
    manifest = json.loads((source / "manifest.json").read_text())
    checked = []
    for name in LEGACY_PRIMARIES:
        data = (source / f"{name}.config").read_bytes()
        receipt = manifest[name]
        if (receipt["old_preview"] != "ok" or
                hashlib.sha256(data).hexdigest() != receipt["primary_sha256"]):
            raise RuntimeError("Legacy primary does not match the frozen fixture receipt")
        checked.append((name, data))
    target = crate / "legacy-primary-fixtures"
    target.mkdir()
    for name, data in checked:
        (target / f"{name}.config").write_bytes(data)


def verify_results(stdout, expected=LOADER_TESTS):
    # A successful exit alone is insufficient: a test filter typo may run none.
    # Insist on the exact named successful receipts and zero ignored tests.
    names = re.findall(r"^test (\S+) \.\.\. ok$", stdout, re.MULTILINE)
    if (len(names) != len(expected) or set(names) != expected or
            not re.search(rf"^test result: ok\. {len(expected)} passed; 0 failed; 0 ignored; 0 measured;",
                          stdout, re.MULTILINE)):
        raise RuntimeError("Expected every exact pinned Meow loader test")


def main():
    verify_empty_provider_fixture()
    with tempfile.TemporaryDirectory() as workspace:
        tmp = Path(workspace)
        source = os.getenv("MEOW_ANDROID_SOURCE")
        repo = repository(Path(source) if source else None, tmp, bool(source))
        crate = tmp / "crate"
        prepare(repo, crate)
        attach(crate)
        # All test modules share this exact prepared source and one Cargo
        # invocation. Both conversion/legacy primary fixtures are validation-only.
        stage_legacy_primaries(crate)
        with (crate / "src/lib.rs").open("a") as lib:
            for module in LOADER_MODULES:
                shutil.copyfile(ROOT / f"tools/fixtures/{module}.rs",
                                crate / f"src/{module}.rs")
                lib.write(f"\n#[cfg(test)] mod {module};\n")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--lib"]
        # The upstream offline-validation flag is process-global and never
        # reset. Run the new validation-only module in a separate test process
        # so the original live loopback fixture remains genuine. Both reuse
        # the same prepared crate, lockfile and compilation target.
        for pattern, expected in (("pure_meow_", LOADER_TESTS),
                                  ("offline_meow_clash_profile::", OFFLINE_CLASH_TESTS)):
            result = subprocess.run(command + [pattern, "--", "--format", "pretty", "--test-threads=1"],
                                    cwd=crate, stdout=subprocess.PIPE, text=True, check=False)
            print(result.stdout)
            result.check_returncode()
            verify_results(result.stdout, expected)


if __name__ == "__main__":
    main()
