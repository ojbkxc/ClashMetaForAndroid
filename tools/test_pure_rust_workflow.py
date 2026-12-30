"""Check pure-Android CI watches shared inputs, not legacy native-only work."""
from pathlib import Path
import re
import unittest

WORKFLOW = Path(__file__).resolve().parents[1] / ".github/workflows/build-pure-rust.yaml"


def read_push_paths(source):
    """Parse only the current workflow's push.paths block (no PyYAML dependency)."""
    match = re.search(r"(?ms)^  push:\n    branches: \[main\]\n    paths:\n(.*?)(?=^\S|^  \S|\Z)", source)
    if match is None:
        raise ValueError("missing main push path filter")
    patterns = []
    for line in match[1].splitlines():
        if not line.strip() or line.lstrip().startswith("#"):
            continue
        item = re.fullmatch(r"      - '([^']+)'", line)
        if item is None:
            raise ValueError("unexpected push path syntax")
        patterns.append(item[1])
    return patterns


def matches(patterns, path):
    # Match exactly the small subset of GitHub path glob syntax used here:
    # ** spans directories, * does not, and later matches override earlier.
    selected = False
    for entry in patterns:
        excluded = entry.startswith("!")
        glob = entry[1:] if excluded else entry
        regex = re.escape(glob).replace(r"\*\*", "\0").replace(r"\*", "[^/]*").replace("\0", ".*")
        if re.fullmatch(regex, path):
            selected = not excluded
    return selected


class PureRustWorkflowPathsTest(unittest.TestCase):
    def setUp(self):
        self.source = WORKFLOW.read_text()
        self.patterns = read_push_paths(self.source)

    def test_shared_android_input_changes_trigger_pure_build(self):
        for module in ("app", "service", "design", "common", "core", "v2board", "hideapi"):
            for path in (
                f"{module}/build.gradle.kts",
                f"{module}/consumer-rules.pro",
                f"{module}/src/main/AndroidManifest.xml",
                f"{module}/src/main/java/example/Changed.kt",
                f"{module}/src/main/res/values/strings.xml",
                f"{module}/src/main/assets/changed.dat",
                f"{module}/src/test/java/example/ChangedTest.kt",
                f"{module}/src/foss/java/example/Foss.java",
            ):
                with self.subTest(path=path):
                    self.assertTrue(matches(self.patterns, path))

    def test_build_inputs_and_transitive_verifier_dependencies(self):
        for path in (
            "settings.gradle.kts", "build.gradle.kts", "gradle.properties",
            "gradlew", "gradlew.bat", "gradle/libs.versions.toml",
            "gradle/wrapper/gradle-wrapper.properties", "buildSrc/src/main/kotlin/Plugin.kt",
            "core/src/pure/java/profile/Bridge.kt", "core/src/pureTest/java/profile/Test.kt",
            "core/src/rust/profile-jni.patch", "platform/rust-profile-import/Cargo.lock",
            "platform/rust-profile-stage/src/lib.rs", "tools/build_meow_ffi.py",
            "tools/prepare_meow_ffi.py", "tools/prepare_pure_profile.py",
            "tools/test_pure_rust_apk.py", "tools/test_home_globe_apk.py",
            "tools/test_purpose_serializer_gate.py", "tools/test_pure_rust_workflow.py",
            ".github/workflows/build-pure-rust.yaml", ".github/scripts/verify-pure-rust-apk.py",
            ".github/scripts/verify-engine-apk.py", ".github/scripts/verify-home-globe-apk.py",
            ".github/scripts/verify-connection-jni.py", ".github/scripts/verify-purpose-serializer.py",
        ):
            with self.subTest(path=path):
                self.assertTrue(matches(self.patterns, path))

    def test_legacy_only_changes_do_not_trigger_pure_build(self):
        for path in (
            "core/src/main/golang/native/config/convert.go",
            "core/src/foss/golang/clash/adapter/changed.go",
            "core/src/main/cpp/CMakeLists.txt", "core/src/main/cpp/bridge.c",
            ".github/mihomo-patch/changed.patch", ".github/workflows/build-debug.yaml",
            ".github/workflows/release.yaml", "docs/README.md",
        ):
            with self.subTest(path=path):
                self.assertFalse(matches(self.patterns, path))
        self.assertIn("  workflow_dispatch:", self.source)
        self.assertIn("          submodules: false", self.source)
        self.assertIn("python3 -B -m unittest discover -s tools -p test_pure_rust_workflow.py", self.source)


if __name__ == "__main__":
    unittest.main()
