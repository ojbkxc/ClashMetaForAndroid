# Portable shared Rust contract verification (manual candidate)

This opt-in workflow is a build/test milestone, not a product release,
system adapter, executable proxy, service installation or daemon. It does
not replace the existing automatic Linux/Android migration, native host,
private IPC or WebUI CI. It runs only from explicit workflow dispatch on main;
all six standard runner jobs are independent, not fail-fast.

## Native matrix (64-bit only)

| Runner image | Expected native Rust compiler/target |
| --- | --- |
| ubuntu-24.04 | x86_64-unknown-linux-gnu |
| ubuntu-24.04-arm | aarch64-unknown-linux-gnu |
| windows-2025 | x86_64-pc-windows-msvc |
| windows-11-arm | aarch64-pc-windows-msvc |
| macos-15-intel | x86_64-apple-darwin |
| macos-15 | aarch64-apple-darwin |

These fixed runner labels and architectures are documented in GitHub's
[hosted runner reference](https://docs.github.com/en/actions/reference/runners/github-hosted-runners).
The Windows ARM image is documented by the
[official runner image inventory](https://github.com/actions/runner-images/blob/main/images/windows/Windows11-VS2026-Arm64-Readme.md);
GitHub's [workflow shell reference](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idstepsshell)
specifies Git for Windows Bash for an explicitly requested Bash shell.
Rust documents these host-tool targets in the
[MSVC platform](https://doc.rust-lang.org/rustc/platform-support/windows-msvc.html),
[Apple Darwin platform](https://doc.rust-lang.org/rustc/platform-support/apple-darwin.html)
and [platform support](https://doc.rust-lang.org/rustc/platform-support.html)
references. Published runner labels do not prove project runner quota,
availability, actual OS image execution or complete application support.
A missing runner/target/compiler or mismatched architecture fails or remains
unverified; no default-target fallback or emulation is used.

The exact native host toolchain 1.100.1 is selected per matrix target.
The script validates GitHub-hosted runner OS/architecture metadata, rustc's
reported host and release, and directly executes a tiny synthetic native
binary printing OS, architecture and 64-bit pointer width. Cargo tests
use the same explicit target. Cargo toolchain/dependency installation
occurs only in bootstrap; tested commands use locked offline dependencies.
No credentials, artifact upload, runtime external service requests or release
operations are included; bootstrap alone may fetch the pinned compiler and
locked build prerequisites.

## Tested domain boundaries

- rust-control: existing complete platform-neutral authorization, state,
  plan/receipt/undo and scoped snapshot tests.
- rust-module-lifecycle: existing complete pure owner/recovery/admission
  state machine; not OS service management.
- rust-web-projection: existing complete pure bounded read/display projection
  including checked synthetic history goldens; not a browser connection or
  a fresh JVM producer invocation on these runners (existing separate JVM and
  Node fixtures retain their own verification).
- rust-profile-import: in-memory parser, node feeds, policy, synthetic
  compatibility, static options, triple/primary/oracle tests. Four exact
  filesystem-specific cases are deliberately excluded (installed globe
  identity, staged install/recovery, provider identity snapshot and provider
  symlink/path escape). Test targets may compile profile-stage/install
  dev-dependencies, but no non-Linux platform filesystem safety support is
  inferred. Existing Linux migration CI continues its full suite.

Each selected test runs in Debug and Release; rustfmt/Clippy are checked.
No Linux actual host/Unix socket/system-manager test duplication. No
Windows SCM, Wintun, macOS NetworkExtension, launchd, root/TUN, DNS or route
change, service daemon, browser UI, APK, desktop packaging, signing or
publishing. The operating system-specific adapters still need independent
real validation. History tests are synthetic readback fixtures, not user
traffic or a newly installed persistent store.

Reproduce with the already installed native toolchain and cached locked
dependencies from repository root:

    PORTABLE_CONTRACT_TARGET=x86_64-unknown-linux-gnu \
      bash .github/scripts/check-portable-rust-contracts.sh verify

For a verified supported native runner, bootstrap may install the pinned
toolchain and fetch only locked build dependencies before the verify phase.
Do not run bootstrap to acquire other platform host toolchains on an
unrelated local computer and call that native execution. Local x64 testing
does not establish the other five matrix jobs, which need actual CI logs.

Local verification of this candidate against main 42f1b532: Linux
x86_64 native probe and pinned Rust 1.100.1 passed. Each of Debug and
Release executed 143 selected tests (control 26, lifecycle 24, Web
projection 45, profile-import 48), zero failures/ignored; four named
filesystem tests per mode were intentionally not selected here.
Formatting and Clippy passed; the Bash syntax and manual matrix structure
were checked, and invalid target/runner/local-bootstrap mismatches
rejected before downloads. Other five native runner jobs, bootstrap
installation on those systems and all system adapters remain unverified
until actual CI/host results. No workflow was dispatched by this check.
