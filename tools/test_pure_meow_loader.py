"""Compile the pinned Android adapter on Linux and exercise its actual loader."""
import argparse
import hashlib
import json
import os
import re
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

from prepare_meow_ffi import prepare, repository, ROOT, TOOLCHAIN
from prepare_pure_profile import attach


LOADER_TESTS = {
    "pure_meow_loader::strict_import_and_meow_loader_agree_on_mobile_protocols",
    "pure_meow_loader::prepared_runtime_starts_and_stops_on_a_one_mb_caller_stack",
    "pure_meow_node_feeds::direct_helpers_validate_exact_runtime",
    "pure_meow_legacy_primary::accepted_installed_legacy_primaries_validate_without_conversion",
}
PROTECT_INSTALL_TESTS = {"protect::tests::acquisition_failure_never_publishes_or_claims_protection"}
PURPOSE_OWNER_TESTS = {
    "purpose_owner::tests::per_connection_guard_never_caches_or_falls_back",
    "purpose_owner::tests::pinned_parser_and_compiled_rules_match_only_verified_owner",
}
OFFLINE_CLASH_TESTS = {
    "offline_meow_clash_profile::ordinary_static_clash_profile_reaches_pinned_offline_loader",
    "offline_meow_clash_profile::advanced_profile_is_never_silently_simplified",
}
OFFLINE_MIXED_GEO_TESTS = {
    "offline_meow_mixed_geo::mixed_22_with_real_mmdb_reaches_pinned_loader",
}
GEO_FIXTURE = ROOT / "tools/fixtures/geo-mmdb/GeoIP2-Country-Test.mmdb"
GEO_SHA256 = "36d2b906033bf2d0337f0600e9ff7bba7120671ec32ac5418c986c39f5490274"
LIVE_MIXED_GEO_TESTS = {
    "offline_meow_mixed_geo::mixed_22_with_real_mmdb_reaches_live_android_validator",
}
OFFLINE_NATIVE_PARAMS_TESTS = {"offline_meow_native_params::common_native_parameters_reach_pinned_loader"}
OFFLINE_STATIC_SELECT_TESTS = {"offline_meow_static_select::static_select_include_all_reaches_pinned_loader"}
OFFLINE_FALLBACK_GEOSITE_TESTS = {"offline_meow_fallback_geosite::pinned_meow_fallback_geosite_gap"}
STATIC_SELECT_FIXTURE = ROOT / "platform/rust-profile-import/tests/fixtures/static_select_include_all.yaml"
STATIC_SELECT_SHA256 = "a44e455dc0540fbf67e51688581ad2fcb957bd9a34f2fa18f4c06e27d61e76b3"
NATIVE_PARAMS_FIXTURE = ROOT / "platform/rust-profile-import/tests/fixtures/native_parameter_parity.yaml"
SING_DURATIONS_FIXTURE = ROOT / "platform/rust-profile-import/tests/fixtures/singbox_anytls_durations.json"
VLESS_EMPTY_FIXTURE = ROOT / "platform/rust-profile-import/tests/fixtures/vless_empty_encryption.yaml"
VLESS_EMPTY_SHA256 = "8328be49146b12c463c7aecd6fba40dc9c0545c1bd8c96b9c023c420f99b133f"
IDNA_RULES_FIXTURE = ROOT / "platform/rust-profile-import/tests/fixtures/idna_domain_rules.yaml"
IDNA_RULES_SHA256 = "ea713e537a960a50f279e4c92265b85283167418321c0e9d52a4f5cc78ca8f9b"
SING_DURATIONS_SHA256 = "60a74f3ed1c21065a181bd696e7ebdf5dede3c4b4ece8529c8ecd7e3d572584e"
NATIVE_PARAMS_SHA256 = "93c099c527f9bb7f63477fa689788d3f264c8ec2e80c97c52a6ed36fd3cc925f"
LOADER_MODULES = ("pure_meow_loader", "pure_meow_node_feeds", "pure_meow_legacy_primary",
                  "offline_meow_clash_profile", "offline_meow_mixed_geo", "offline_meow_native_params",
                  "offline_meow_static_select")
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


def stage_mixed_geo(crate, fixture=GEO_FIXTURE):
    # Only the explicitly pinned small synthetic test dataset is accepted.
    if not fixture.is_file() or fixture.is_symlink() or fixture.stat().st_size != 17_314:
        raise RuntimeError("Unexpected mixed Geo fixture file")
    data = fixture.read_bytes()
    if len(data) != 17_314 or hashlib.sha256(data).hexdigest() != GEO_SHA256:
        raise RuntimeError("Mixed Geo fixture digest mismatch")
    home = crate / "mixed-geo-home"
    home.mkdir(mode=0o700)
    meow = home / "meow"
    meow.mkdir(mode=0o700)
    with (meow / "Country.mmdb").open("xb") as stream:
        stream.write(data)
    if hashlib.sha256((meow / "Country.mmdb").read_bytes()).hexdigest() != GEO_SHA256:
        raise RuntimeError("Mixed Geo fixture staging mismatch")
    return home


def stage_native_params(crate, fixture=NATIVE_PARAMS_FIXTURE, duration_fixture=SING_DURATIONS_FIXTURE, vless_fixture=VLESS_EMPTY_FIXTURE, idna_fixture=IDNA_RULES_FIXTURE):
    if not fixture.is_file() or fixture.is_symlink():
        raise RuntimeError("Missing native parameter fixture")
    data = fixture.read_bytes()
    if hashlib.sha256(data).hexdigest() != NATIVE_PARAMS_SHA256:
        raise RuntimeError("Native parameter fixture digest mismatch")
    if not duration_fixture.is_file() or duration_fixture.is_symlink():
        raise RuntimeError("Missing sing-box duration fixture")
    duration_data = duration_fixture.read_bytes()
    if hashlib.sha256(duration_data).hexdigest() != SING_DURATIONS_SHA256:
        raise RuntimeError("Sing-box duration fixture digest mismatch")
    if not vless_fixture.is_file() or vless_fixture.is_symlink():
        raise RuntimeError("Missing VLESS empty encryption fixture")
    vless_data = vless_fixture.read_bytes()
    if hashlib.sha256(vless_data).hexdigest() != VLESS_EMPTY_SHA256:
        raise RuntimeError("VLESS empty encryption fixture digest mismatch")
    if not idna_fixture.is_file() or idna_fixture.is_symlink():
        raise RuntimeError("Missing synthetic IDNA rule fixture")
    idna_data = idna_fixture.read_bytes()
    if hashlib.sha256(idna_data).hexdigest() != IDNA_RULES_SHA256:
        raise RuntimeError("Synthetic IDNA rule fixture digest mismatch")
    target = crate / "native-parameter-fixture"
    target.mkdir(mode=0o700)
    (target / "native_parameter_parity.yaml").write_bytes(data)
    (target / "singbox_anytls_durations.json").write_bytes(duration_data)
    (target / "vless_empty_encryption.yaml").write_bytes(vless_data)
    (target / "idna_domain_rules.yaml").write_bytes(idna_data)
    home = crate / "native-params-home"
    home.mkdir(mode=0o700)
    return home


def stage_static_select(crate, fixture=STATIC_SELECT_FIXTURE):
    if not fixture.is_file() or fixture.is_symlink():
        raise RuntimeError("Missing synthetic static selector fixture")
    data = fixture.read_bytes()
    if hashlib.sha256(data).hexdigest() != STATIC_SELECT_SHA256:
        raise RuntimeError("Synthetic static selector fixture digest mismatch")
    target = crate / "static-select-fixture"
    target.mkdir(mode=0o700)
    with (target / "profile.yaml").open("xb") as stream:
        stream.write(data)
    if hashlib.sha256((target / "profile.yaml").read_bytes()).hexdigest() != STATIC_SELECT_SHA256:
        raise RuntimeError("Synthetic static selector staging mismatch")
    home = crate / "static-select-home"
    home.mkdir(mode=0o700)
    return home


def verify_results(stdout, expected=LOADER_TESTS):
    # A successful exit alone is insufficient: a test filter typo may run none.
    # Insist on the exact named successful receipts and zero ignored tests.
    names = re.findall(r"^test (\S+) \.\.\. ok$", stdout, re.MULTILINE)
    if (len(names) != len(expected) or set(names) != expected or
            not re.search(rf"^test result: ok\. {len(expected)} passed; 0 failed; 0 ignored; 0 measured;",
                          stdout, re.MULTILINE)):
        raise RuntimeError("Expected every exact pinned Meow loader test")


JNI_LIFECYCLE_RECEIPT = "PINNED_JNI_LIFECYCLE_OK: validate,start,auth,duplicate,stop,restart; no TUN"


def require_jni_hosted_ci():
    # Never invoke privileged isolation commands from the normal local runner.
    if (sys.platform != "linux" or os.environ.get("GITHUB_ACTIONS") != "true" or
            os.environ.get("RUNNER_OS") != "Linux" or os.environ.get("RUNNER_ENVIRONMENT") != "github-hosted" or
            os.getuid() == 0 or
            os.getuid() != os.geteuid()):
        raise RuntimeError("Hosted CI isolated JNI fixture required")


JNI_PHASES = ("VM", "LIBRARY", "HOME", "INIT", "HOME_SET", "SYSTEM_DNS", "NEGATIVE", "VALIDATE",
              "FIRST_START", "FIRST_STOP", "SECOND_START", "SECOND_STOP")
JNI_ASSERTIONS = frozenset((
    "controller status framing", "old controller still accepting connections", "stopped engine",
    "retired secret", "stopped IPv6", "fixture starts without primary", "malformed YAML rejected",
    "missing config must not fallback", "failed validation and start do not create primary",
    "actual JNI validates synthetic config", "successful validation does not create primary",
    "distinct restart port", "actual JNI start", "engine ownership", "native family readback",
    "actual loopback auth", "retired credential rejected", "duplicate start leaves current owner",
    "authored synthetic primary unchanged", "arguments", "fixture home basename",
))


def jni_load_failure(stderr):
    prefix = 'Exception in thread "main" java.lang.UnsatisfiedLinkError: '
    detail = next((line[len(prefix):] for line in stderr.splitlines() if line.startswith(prefix)), "")
    lower = detail.lower()
    family = "OTHER"
    if "undefined symbol" in lower:
        match = re.search(r"undefined symbol: ([A-Za-z_][A-Za-z0-9_]*)", detail)
        symbol = match.group(1) if match else ""
        for label, prefixes in (
                ("ANDROID_LOG", ("__android_log_",)),
                ("CPP_ABI", ("__cxa_", "_Unwind_", "_Z")),
                ("ATOMIC", ("__atomic_",)),
                ("LWIP", ("lwip_", "sys_now")),
                ("TLS", ("SSL_", "EVP_", "CRYPTO_", "BIO_")),
                ("ANDROID_RUNTIME", ("__system_property_", "android_", "ANativeWindow_"))):
            if symbol.startswith(prefixes):
                family = label
                break
        return "SYMBOL_UNDEFINED", family
    if "version" in lower and "not found" in lower:
        return "SYMBOL_VERSION", "CPP_ABI" if "glibcxx_" in lower or "cxxabi_" in lower else "GLIBC" if "glibc_" in lower else family
    if "cannot open shared object file" in lower and "no such file" in lower:
        for label, names in (
                ("ANDROID_LOG", ("liblog.so",)),
                ("CPP_ABI", ("libc++abi.so", "libc++.so", "libstdc++.so", "libgcc_s.so")),
                ("TLS", ("libssl.so", "libcrypto.so")),
                ("GLIBC", ("libc.so", "libpthread.so", "libm.so", "libdl.so")),
                ("ANDROID_RUNTIME", ("libandroid.so",))):
            if any(name in lower for name in names):
                family = label
                break
        return "DEPENDENCY_MISSING", family
    if "failed to map segment" in lower or "permission denied" in lower:
        return "MAPPING_PERMISSION", family
    if "wrong elf class" in lower or "elfclass" in lower:
        return "ELF_CLASS", family
    if "invalid elf header" in lower or "file too short" in lower:
        return "ELF_INVALID", family
    if "already loaded" in lower:
        return "ALREADY_LOADED", family
    if "unsupported jni version" in lower:
        return "JNI_VERSION", family
    return "UNKNOWN", family


def selected_jni_elf_summary(artifact):
    # Examine the exact compiler-selected artifact without executing it.
    # Never output dependency names outside the finite family labels or raw symbols.
    try:
        result = subprocess.run(["/usr/bin/readelf", "--file-header", "--dynamic", "--dyn-syms", "--wide", str(artifact)],
                                stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, timeout=10, check=False,
                                env={"PATH": "/usr/bin:/bin", "LC_ALL": "C"})
    except (OSError, subprocess.TimeoutExpired):
        return "JNI ELF summary: unavailable"
    if result.returncode:
        return "JNI ELF summary: unavailable"
    data = result.stdout
    elf = "ELF64" if re.search(r"Class:\s+ELF64", data) else "ELF32" if re.search(r"Class:\s+ELF32", data) else "OTHER"
    machine = "AMD64" if "Advanced Micro Devices X86-64" in data else "ARM64" if "AArch64" in data else "OTHER"
    kind = "DYN" if re.search(r"Type:\s+DYN", data) else "OTHER"
    needed = re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", data)
    families = [label for label, prefixes in (
        ("GLIBC", ("libc.so", "libm.so", "libdl.so", "libpthread.so")),
        ("CPP_ABI", ("libstdc++.so", "libc++.so", "libc++abi.so", "libgcc_s.so")),
        ("ANDROID_LOG", ("liblog.so",)), ("ANDROID_RUNTIME", ("libandroid.so",)),
        ("TLS", ("libssl.so", "libcrypto.so")))
        if any(name.startswith(prefixes) for name in needed)]
    undefined = len(re.findall(r"(?m)^\s*\d+:\s+.*?\bGLOBAL\b.*?\bUND\b", data))
    return (f"JNI ELF summary: class={elf}; machine={machine}; type={kind}; "
            f"needed={len(needed)}; families={','.join(families) or 'NONE'}; undefined_global={undefined}")


def verify_jni_receipt(stdout, stderr, returncode):
    lines = stdout.splitlines()
    count = lines.count(JNI_LIFECYCLE_RECEIPT)
    warning = "WARNING in native method" in stdout + stderr
    if returncode == 0 and count == 1 and not warning:
        return
    phases = [p for p in JNI_PHASES if f"PINNED_JNI_PHASE:{p}" in lines]
    phase = phases[-1] if phases else ("LOOPBACK_READY" if "PINNED_JNI_ISOLATION:LO" in lines else "NOT_ENTERED")
    assertion = "UNKNOWN"
    prefix = 'Exception in thread "main" java.lang.AssertionError: '
    for line in stderr.splitlines():
        if line.startswith(prefix) and line[len(prefix):] in JNI_ASSERTIONS:
            assertion = line[len(prefix):]
            break
    # Report only allowlisted stage and assertion labels, never child output.
    reason = "unclassified"
    if warning:
        reason = "jni-warning"
    elif returncode in (124, 137):
        reason = "timeout-or-killed"
    elif phase in ("NOT_ENTERED", "LOOPBACK_READY") and any(
            line.startswith(("sudo:", "unshare:", "runuser:", "RTNETLINK answers:")) for line in stderr.splitlines()):
        reason = "isolation-or-launch"
    elif "java.lang.UnsatisfiedLinkError" in stderr:
        reason = "jni-linkage"
    elif assertion != "UNKNOWN":
        reason = "fixture-assertion"
    elif returncode != 0:
        reason = "process-exit"
    elif count != 1:
        reason = "receipt-count"
    status = returncode if type(returncode) is int and -255 <= returncode <= 255 else "unknown"
    details = ""
    if reason == "jni-linkage" and phase == "VM":
        load_kind, symbol_family = jni_load_failure(stderr)
        details = f"; load={load_kind}; family={symbol_family}"
    raise RuntimeError(f"JNI lifecycle failed: reason={reason}; exit={status}; receipts={min(count, 2)}; "
                       f"phase={phase}; assertion={assertion}{details}")


def verify_jni_lifecycle(crate, tmp):
    require_jni_hosted_ci()
    import pwd
    # Select exactly the full pinned native cdylib from the compiler receipt.
    build = subprocess.run(["rustup", "run", TOOLCHAIN, "cargo", "build", "--locked", "--offline", "--lib",
                            "--message-format=json-render-diagnostics"], cwd=crate,
                           stdout=subprocess.PIPE, text=True, check=True)
    libraries = []
    for line in build.stdout.splitlines():
        try:
            row = json.loads(line)
        except json.JSONDecodeError:
            continue
        target = row.get("target", {})
        if (row.get("reason") == "compiler-artifact" and target.get("name") == "meow_android_ffi" and
                "cdylib" in target.get("crate_types", [])):
            libraries.extend(Path(f).resolve(strict=True) for f in row["filenames"]
                             if f.endswith("/libmeow_android_ffi.so"))
    if len(libraries) != 1 or not libraries[0].is_file():
        raise RuntimeError("Expected exact full pinned JNI cdylib receipt")
    classes = tmp / "jni-lifecycle-classes"
    classes.mkdir()
    fixture = ROOT / "tools/fixtures/pinned_jni_lifecycle/MeowCore.java"
    subprocess.run(["javac", "-d", str(classes), str(fixture)], check=True)
    java = shutil.which("java")
    # Privileged commands must not be selected through a caller-controlled PATH.
    sudo, unshare, runuser = "/usr/bin/sudo", "/usr/bin/unshare", "/usr/sbin/runuser"
    ip = "/usr/sbin/ip" if Path("/usr/sbin/ip").is_file() else "/usr/bin/ip"
    timeout = "/usr/bin/timeout"
    if not java or not all(Path(path).is_file() and os.access(path, os.X_OK)
                           for path in (sudo, unshare, runuser, ip, timeout)):
        raise RuntimeError("JNI CI network isolation tools unavailable")
    # Fresh namespace, only loopback up; drop privilege before launching Java.
    # No direct fallback if isolation fails. The child inherits no CI secrets.
    owner = pwd.getpwuid(os.getuid()).pw_name
    home = tmp / "jni-lifecycle-private"
    home.mkdir(mode=0o700)
    command = [sudo, "-n", unshare, "--net", "--", "/bin/bash", "-p", "-ceu",
               '"$1" link set lo up; printf "%s\\n" PINNED_JNI_ISOLATION:LO; shift; exec "$@"', "jni-loopback", ip,
               runuser, "-u", owner, "--", "/usr/bin/env", "-i", "PATH=/usr/bin:/bin",
               f"HOME={home}", f"XDG_CONFIG_HOME={home}", timeout, "--signal=TERM", "--kill-after=5s", "165s",
               str(Path(java).resolve()),
               "-ea", "-Xcheck:jni", "-Xss1m", "-cp", str(classes),
               "io.github.madeye.meow.core.MeowCore", str(libraries[0]), str(home / "meow")]
    try:
        result = subprocess.run(command, cwd=home, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                text=True, timeout=180, check=False)
    except subprocess.TimeoutExpired:
        raise RuntimeError("JNI lifecycle timed out; no complete receipt") from None
    try:
        verify_jni_receipt(result.stdout, result.stderr, result.returncode)
    except RuntimeError:
        print(selected_jni_elf_summary(libraries[0]))
        raise
    print(JNI_LIFECYCLE_RECEIPT)


def verify_fallback_geosite_gap(crate, command, env):
    """Reuse the compiled FFI lib-test target, running only this probe under seccomp."""
    home = crate / "fallback-geosite-home"
    subprocess.run([sys.executable, "-B", str(ROOT / "tools/fixtures/fallback_geosite_fixture.py"),
                    str(home)], check=True)
    probe_env = dict(env)
    probe_env.update(HOME=str(home), XDG_CONFIG_HOME=str(home), CARGO_NET_OFFLINE="true",
                     CMFA_FALLBACK_GEOSITE_FIXTURE="1")
    built = subprocess.run(command + ["--offline", "--no-run", "--message-format=json"],
                           cwd=crate, env=probe_env, text=True, stdout=subprocess.PIPE, check=True)
    rows = [json.loads(line) for line in built.stdout.splitlines()]
    paths = [Path(row["executable"]) for row in rows
             if row.get("reason") == "compiler-artifact" and
             row.get("target", {}).get("name") == "meow_android_ffi" and
             row.get("profile", {}).get("test") is True and row.get("executable")]
    if len(paths) != 1:
        raise RuntimeError("Expected one exact compiled Meow FFI lib-test executable")
    binary = paths[0]
    target = Path(probe_env.get("CARGO_TARGET_DIR", crate / "target"))
    if not target.is_absolute():
        target = crate / target
    if (not binary.is_absolute() or binary.resolve(strict=True) != binary or
            not binary.is_file() or not binary.is_relative_to(target.resolve(strict=True))):
        raise RuntimeError("Meow FFI lib-test executable outside expected target")
    deny = home / "deny_socket"
    subprocess.run(["cc", "-O2", "-Wall", "-Wextra", "-Werror",
                    str(ROOT / "tools/fixtures/rust-region-private/deny_network_linux_x86_64.c"),
                    "-o", str(deny)], check=True)
    launcher = home / "run-probe"
    launcher.write_text('#!/bin/sh\nexec "$CMFA_FALLBACK_RUST_TEST_BIN" '
                        'offline_meow_fallback_geosite::pinned_meow_fallback_geosite_gap '
                        '--exact --format pretty --test-threads=1\n', encoding="ascii")
    launcher.chmod(0o700)
    probe_env["CMFA_FALLBACK_RUST_TEST_BIN"] = str(binary)
    result = subprocess.run([str(deny), str(launcher)], cwd=crate, env=probe_env,
                            stdout=subprocess.PIPE, text=True, timeout=60, check=False)
    print(result.stdout)
    result.check_returncode()
    verify_results(result.stdout, OFFLINE_FALLBACK_GEOSITE_TESTS)
    print("SCOPE=PINNED_MEOW_CORE_ONLY_IN_MEMORY_FALLBACK_GAP")


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--jni-lifecycle", action="store_true")
    parser.add_argument("--fallback-geosite-gap", action="store_true",
                        help="opt-in, x86_64 Linux seccomp-isolated synthetic core probe")
    opts = parser.parse_args(argv)
    if opts.jni_lifecycle:
        require_jni_hosted_ci()
    if opts.fallback_geosite_gap and (sys.platform != "linux" or os.uname().machine != "x86_64"):
        parser.error("fallback GeoSite probe requires x86_64 Linux seccomp")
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
        geo_home = stage_mixed_geo(crate)
        params_home = stage_native_params(crate)
        static_select_home = stage_static_select(crate)
        with (crate / "src/lib.rs").open("a") as lib:
            modules = LOADER_MODULES + (("offline_meow_fallback_geosite",)
                                        if opts.fallback_geosite_gap else ())
            for module in modules:
                shutil.copyfile(ROOT / f"tools/fixtures/{module}.rs",
                                crate / f"src/{module}.rs")
                lib.write(f"\n#[cfg(test)] mod {module};\n")
        command = ["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--lib"]
        # The upstream offline-validation flag is process-global and never
        # reset. Run the new validation-only module in a separate test process
        # so the original live loopback fixture remains genuine. Both reuse
        # the same prepared crate, lockfile and compilation target.
        for pattern, expected in (("pure_meow_", LOADER_TESTS),
                                  ("protect::tests::acquisition_failure_never_publishes_or_claims_protection", PROTECT_INSTALL_TESTS),
                                  ("purpose_owner::tests::", PURPOSE_OWNER_TESTS),
                                  ("offline_meow_clash_profile::", OFFLINE_CLASH_TESTS)):
            result = subprocess.run(command + [pattern, "--", "--format", "pretty", "--test-threads=1"],
                                    cwd=crate, stdout=subprocess.PIPE, text=True, check=False)
            print(result.stdout)
            result.check_returncode()
            verify_results(result.stdout, expected)
        # Separate process and private home; no network dependency fetch.
        env = dict(os.environ)
        env.setdefault("CARGO_HOME", str(Path.home() / ".cargo"))
        env.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
        env.update(HOME=str(geo_home), XDG_CONFIG_HOME=str(geo_home), CARGO_NET_OFFLINE="true")
        result = subprocess.run(command + [next(iter(OFFLINE_MIXED_GEO_TESTS)), "--", "--exact", "--format", "pretty", "--test-threads=1"],
                                cwd=crate, env=env, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        verify_results(result.stdout, OFFLINE_MIXED_GEO_TESTS)
        # Independent process, real validator rather than offline shortcut.
        # Synthetic reserved IP endpoints only; no user's data or credentials.
        result = subprocess.run(command + [next(iter(LIVE_MIXED_GEO_TESTS)), "--", "--exact", "--format", "pretty", "--test-threads=1"],
                                cwd=crate, env=env, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        verify_results(result.stdout, LIVE_MIXED_GEO_TESTS)
        env.update(HOME=str(params_home), XDG_CONFIG_HOME=str(params_home))
        result = subprocess.run(command + ["offline_meow_native_params::", "--", "--format", "pretty", "--test-threads=1"],
                                cwd=crate, env=env, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        verify_results(result.stdout, OFFLINE_NATIVE_PARAMS_TESTS)
        env.update(HOME=str(static_select_home), XDG_CONFIG_HOME=str(static_select_home))
        result = subprocess.run(command + ["offline_meow_static_select::", "--", "--format", "pretty", "--test-threads=1"],
                                cwd=crate, env=env, stdout=subprocess.PIPE, text=True, check=False)
        print(result.stdout)
        result.check_returncode()
        verify_results(result.stdout, OFFLINE_STATIC_SELECT_TESTS)
        if opts.fallback_geosite_gap:
            verify_fallback_geosite_gap(crate, command, env)
        if opts.jni_lifecycle:
            verify_jni_lifecycle(crate, tmp)


if __name__ == "__main__":
    main()
