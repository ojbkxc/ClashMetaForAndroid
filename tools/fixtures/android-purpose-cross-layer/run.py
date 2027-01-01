#!/usr/bin/env python3
"""Opt-in full host FFI and Kotlin typed readback; no TUN or real device."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import socket
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
sys.path.insert(0, str(ROOT / "tools"))
from prepare_meow_ffi import prepare, TOOLCHAIN
from prepare_pure_profile import attach, LOCK
from pinned_jvm import verified_paths

SOURCE_SHA = "9563ec925877ae826c5a6bc038a0233ac6509c47a473d0e9a81b144a0a2d9feb"
RECEIPT = "ANDROID_PURPOSE_HOST_JNI_AND_TYPED_READBACK_OK: synthetic only; no TUN"
TEST = "purpose_cross_layer_fixture::jni_prepared_rules_match_guarded_owner_without_cache"
PHASES = ("JVM", "SOURCE_IDENTITY", "LIBRARY", "INIT", "JNI_COMPOSE", "DECODE", "DUPLICATE_UID", "HOME", "VALIDATE", "STAGED", "ENGINE_START", "RULE_READBACK", "WRONG_TARGET_REJECTED", "GLOBAL_READBACK", "RULE_RESTORED", "STOPPED", "IDENTITY_MATRIX", "RECEIPT")
JAVA_FAILURES = frozenset((
    "java.lang.IllegalStateException", "java.lang.IllegalArgumentException",
    "java.lang.AssertionError", "java.lang.UnsatisfiedLinkError", "java.lang.NoClassDefFoundError",
    "java.lang.ClassNotFoundException", "java.lang.NullPointerException",
    "java.lang.ExceptionInInitializerError", "java.lang.SecurityException",
    "java.io.IOException", "java.net.ConnectException", "java.net.SocketTimeoutException",
    "kotlin.KotlinNullPointerException", "kotlin.UninitializedPropertyAccessException",
    "kotlinx.serialization.SerializationException", "kotlinx.serialization.json.internal.JsonDecodingException",
    "com.github.kr328.clash.core.rust.RustControlException",
))
JAVA_FILES = ("PurposeCrossLayer.kt", "RustPurposePrepared.kt", "RustPurposeReadback.kt",
              "RustControlHttp.kt", "AppIdentityVerifier.kt", "RustNodeShares.kt")


def phases(stdout):
    return [name for name in re.findall(r"^ANDROID_PURPOSE_PHASE:([A-Z_]+)$", stdout, re.MULTILINE)
            if name in PHASES]


def safe_failure(stage, stdout, stderr):
    # Finite phase/classes and allowlisted synthetic fixture source line
    # coordinates only. Never include exception messages, URLs, native logs,
    # controller bodies, config receipt or generated controller bearer.
    if stage == "host-jni":
        done = phases(stdout)
        failure = re.search(r'^Exception in thread "main" ([\w.$]+)', stderr, re.MULTILINE)
        category = failure.group(1) if failure and failure.group(1) in JAVA_FAILURES else "OTHER"
        locations = []
        for file, number in re.findall(r"\(([A-Za-z]+\.kt):(\d{1,5})\)", stderr):
            if file in JAVA_FILES and (file, number) not in locations:
                locations.append((file, number))
                if len(locations) == 4:
                    break
        details = [f"last_phase={done[-1] if done else 'NONE'}", f"exception={category}"]
        details.extend(f"at={file}:{number}" for file, number in locations)
        if category == "java.lang.UnsatisfiedLinkError":
            from test_pure_meow_loader import jni_load_failure
            code, family = jni_load_failure(stderr)
            details.extend((f"jni_load={code}", f"family={family}"))
        return "host fixture diagnostic: " + " ".join(details)
    if stage == "native-matcher":
        location = re.search(r"purpose_cross_layer_fixture\.rs:(\d{1,5})", stdout + stderr)
        return "native matcher diagnostic: " + (f"fixture_line={location.group(1)}" if location else "no fixture line")
    return f"{stage} diagnostic: subprocess failed before runtime receipt"



def sha(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def run(argv, *, cwd, env, stage="build"):
    result = subprocess.run([str(p) for p in argv], cwd=cwd, env=env, text=True,
                            stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False,
                            timeout=2400)
    if result.returncode:
        # Only fixed synthetic inputs, but never print private receipt/body/token.
        print(safe_failure(stage, result.stdout, result.stderr), flush=True)
        raise RuntimeError(f"fixture subprocess failed: {stage}; exit {result.returncode}")
    return result.stdout


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--meow-android-source", type=Path, required=True)
    parser.add_argument("--jvm-dependencies", type=Path, required=True,
                        help="directory containing the exact pinned Maven jars")
    args = parser.parse_args()
    # Caller must already have an isolated loopback-only Linux namespace. No
    # automatic escalation or fallback to ordinary host networking.
    if sys.platform != "linux" or {name for _, name in socket.if_nameindex()} != {"lo"}:
        parser.error("requires pre-existing isolated Linux namespace containing only loopback")
    with socket.socket() as probe:
        probe.bind(("127.0.0.1", 0))
    src = args.meow_android_source.resolve(strict=True)
    compiler_jars, runtime_jars = verified_paths(args.jvm_dependencies)
    for tool in ("rustup", "java", "javac"):
        if not shutil.which(tool):
            parser.error(f"missing local {tool}")
    version = subprocess.run(["java", "-version"], text=True, capture_output=True, check=True)
    if not re.search(r'version "21(?:[.+-]|")', version.stdout + version.stderr):
        parser.error("JDK 21 required")
    javac = subprocess.run(["javac", "-version"], text=True, capture_output=True, check=True)
    if not re.search(r"\bjavac 21(?:[.+-]|$)", javac.stdout + javac.stderr):
        parser.error("JDK 21 javac required")
    env = dict(os.environ, CARGO_NET_OFFLINE="true", CARGO_TERM_COLOR="never",
               GIT_CONFIG_NOSYSTEM="1", GIT_CONFIG_GLOBAL="/dev/null", GIT_TERMINAL_PROMPT="0")
    env.setdefault("CARGO_HOME", str(Path.home() / ".cargo"))
    env.setdefault("RUSTUP_HOME", str(Path.home() / ".rustup"))
    cases = json.loads((ROOT / "platform/rust-profile-import/tests/fixtures/local_policy_go_v1.json").read_bytes())
    source_cases = [c for c in cases if c["name"] == "empty"]
    if len(source_cases) != 1:
        raise RuntimeError("missing exact synthetic Go oracle source")
    source = source_cases[0]["source"].encode("utf-8")
    if hashlib.sha256(source).hexdigest() != SOURCE_SHA:
        raise RuntimeError("synthetic Go oracle source changed")
    with tempfile.TemporaryDirectory(prefix="cmfa-purpose-cross-layer-") as tmp:
        root = Path(tmp)
        private = root / "private"
        private.mkdir(mode=0o700)
        env.update(HOME=str(private), XDG_CONFIG_HOME=str(private), CARGO_TARGET_DIR=str(root / "target"))
        crate = root / "crate"
        prepare(src, crate)
        attach(crate)
        if sha(crate / "Cargo.lock") != LOCK:
            raise RuntimeError("pinned prepared FFI lock mismatch")
        shutil.copyfile(HERE / "purpose_cross_layer_fixture.rs", crate / "src/purpose_cross_layer_fixture.rs")
        with (crate / "src/lib.rs").open("a") as out:
            out.write("\n#[cfg(test)] mod purpose_cross_layer_fixture;\n")
        build = run(["rustup", "run", TOOLCHAIN, "cargo", "build", "--locked", "--offline",
                     "--lib", "--message-format=json-render-diagnostics"], cwd=crate, env=env)
        libs = []
        for line in build.splitlines():
            try:
                row = json.loads(line)
            except json.JSONDecodeError:
                continue
            target = row.get("target", {})
            if (row.get("reason") == "compiler-artifact" and target.get("name") == "meow_android_ffi"
                    and "cdylib" in target.get("crate_types", [])):
                libs.extend(Path(f).resolve(strict=True) for f in row["filenames"]
                            if f.endswith("/libmeow_android_ffi.so"))
        if len(libs) != 1 or not libs[0].is_file() or root not in libs[0].parents:
            raise RuntimeError("expected exact full pinned FFI cdylib")
        classes = root / "classes"
        classes.mkdir()
        run(["javac", "-d", classes, HERE / "MeowCore.java"], cwd=private, env=env)
        core = ROOT / "core/src/main/java/com/github/kr328/clash/core/rust"
        service = ROOT / "service/src/main/java/com/github/kr328/clash/service/route"
        jar = root / "fixture.jar"
        # The full compiler and runtime dependencies are independently SHA256
        # pinned; use their explicit classpaths, never a host kotlinc install.
        run(["java", "-cp", os.pathsep.join(map(str, compiler_jars)),
             "org.jetbrains.kotlin.cli.jvm.K2JVMCompiler", "-no-stdlib", "-no-reflect",
             "-jvm-target", "17", "-classpath", os.pathsep.join(map(str, [classes, *runtime_jars])),
             "-d", jar,
             HERE / "FixtureHostSeams.kt", HERE / "FixtureBridge.kt", HERE / "PurposeCrossLayer.kt",
             core / "RustPurposePrepared.kt", core / "RustPurposeReadback.kt", core / "RustControlHttp.kt",
             core / "RustNodeShares.kt", service / "AppIdentityVerifier.kt"], cwd=private, env=env)
        primary = private / "source.yaml"
        primary.write_bytes(source)
        receipt = private / "receipt.json"
        stdout = run(["java", "-ea", "-Xcheck:jni", "-Xss1m",
                      "-cp", os.pathsep.join(map(str, [jar, classes, *runtime_jars])),
                      "com.github.kr328.clash.core.rust.PurposeCrossLayerKt",
                      libs[0], primary, private / "meow", receipt], cwd=private, env=env, stage="host-jni")
        if (stdout.splitlines().count(RECEIPT) != 1 or tuple(phases(stdout)) != PHASES
                or not receipt.is_file()):
            raise RuntimeError("no complete actual host JNI and typed controller readback receipt")
        envelope = json.loads(receipt.read_bytes())
        runtime = envelope["wire"]["yaml"].encode("utf-8")
        if (hashlib.sha256(runtime).hexdigest() != envelope["wire"]["runtimeDigest"]
                or sha(primary) != SOURCE_SHA or len(envelope["scenarios"]) != 11):
            raise RuntimeError("synthetic receipt identity mismatch")
        env["CMFA_PURPOSE_SYNTHETIC_RECEIPT"] = str(receipt)
        native = run(["rustup", "run", TOOLCHAIN, "cargo", "test", "--locked", "--offline", "--lib",
                      TEST, "--", "--exact", "--format", "pretty", "--test-threads=1"], cwd=crate, env=env, stage="native-matcher")
        if (re.findall(r"^test (\S+) \.\.\. ok$", native, re.MULTILINE) != [TEST] or
                not re.search(r"^test result: ok\. 1 passed; 0 failed; 0 ignored; 0 measured;", native, re.MULTILINE)):
            raise RuntimeError("no complete pinned matcher receipt")
        if sha(crate / "Cargo.lock") != LOCK or sha(primary) != SOURCE_SHA:
            raise RuntimeError("lock or fixed synthetic primary changed")
        print(RECEIPT)
        print("ANDROID_PURPOSE_NATIVE_MATCHER_OK: 11 synthetic scenarios, TCP and UDP metadata; no packets")
        print("No Android OS owner attribution, native TUN attach or permission revocation was tested.")


if __name__ == "__main__":
    main()
