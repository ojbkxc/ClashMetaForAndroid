# Isolated macOS private-store primitive probe

This independently built crate is **not** a plugin store adapter. The
existing Linux catalogue remains the only actual on-disk package schema
authority; Windows/macOS package production support is unchanged and
unsupported. This crate has no install, catalogue, runtime, network,
privilege, OS registration, persistence scheduling or APK dependency.

The sole entry point `probe_private_empty_directory` accepts an explicitly
provisioned **empty scratch directory**, created by the ordinary current
non-root owner with mode 0700 and canonical absolute path. It writes only
small fixed synthetic fixture records under fixed names; on completion or
failure those evidence files remain for inspection. It never touches
populated directories, guesses a store, repairs permissions, deletes
unknown files or writes arbitrary caller data. No production consumer
should depend on the probe's receipt. `production_store_available` is
always false. On non-macOS or non-64-bit targets, the function is
Unsupported without opening or creating anything.

Native checks are intentionally narrow:

- APFS, local volume, ownership enforced, and actual valid volume
  capability bits for extended security, whole-file advisory lock,
  exclusive rename and exchange. No use of a remote volume or a default
  claim when capabilities cannot be obtained.
- Canonical absolute pathname, native F_GETPATH on actual descriptors,
  device/inode/owner/mode checks, strict private root, safe root/current
  UID ancestors and only root-owned sticky writable ancestor exceptions.
  Symlink, hard-linked, non-regular, overlong or other-writable file
  evidence is rejected. No generalized APFS alias/sandbox authorization:
  other unresolved aliases return refusal rather than being normalized.
- Descriptor extended-ACL query only on an ACL-capable local APFS volume.
  A fresh ENOENT from the native ACL call, with stable descriptor identity
  and ctime, is the narrow **observed no ACL** condition used here. Null
  with any other/no fresh errno is Unknown; *any* explicit ACL is refused.
  The native test also installs an ACL grant on a newly-created, empty
  synthetic directory and checks actual rejection while 0700 remains.
  APFS volume support does not by itself prove object ACL absence; these
  observations are insufficient for a general production authorization
  or for interpreting arbitrary ACLs. A previously unknown/omitted ACL
  representation on a future platform must remain unsupported pending
  native proof. This conservative probe may reject legitimate paths
  (including benign deny ACLs).
- Open native files relative to the checked directory descriptor, with
  exclusive creation/no-follow/nonblock/CLOEXEC and actual 0600
  single-link file state; bounded exact readback. One native nonblocking
  exclusive flock; verify another independent open cannot acquire it.
  Native tests additionally launch a real separate child and require a
  busy receipt, then verify child reacquisition after release.
- Actual same-directory `renameatx_np(RENAME_EXCL)` moves a fresh record
  and refuses collision; never substitute ordinary overwrite rename.
  Under that same live verified lock, compare expected old and new bytes
  and identities, reject stale expected, then use
  `renameatx_np(RENAME_SWAP)` to atomically exchange both file names.
  Verify *both* displaced and active bytes/inodes afterwards. This is a
  cooperative lock-based compare/atomic exchange, not a kernel CAS
  against a malicious same-UID process bypassing the lock.
- Actual file fsync and `F_FULLFSYNC` request, then directory fsync and
  caller-visible path/inode/byte readback. The probe fails rather than
  weakening an unsupported operation. Any uncertain rename/readback
  preserves evidence (no automatic rollback or destructive cleanup).
  Flush success proves those system calls returned success, not immunity
  to power loss, drive firmware behavior, subsequent same-UID modifications
  or actual end-to-end production transaction durability.

## Native CI acceptance

`.github/workflows/rust-macos-store-probe.yaml` is an optional manually
dispatched native test matrix for hosted macOS 15 ARM64 and Intel AMD64
using exact Rust 1.100.1, public locked libc 0.2.192 and actual test target.
It has read-only repository access, no artifact publication, service
registration, network test, privileged action, or production trust/account
material. Tests after dependency provisioning are offline. Do not skip
failures because a VM/filesystem lacks ACL, exact pathname, lock, rename,
or flush support. A failed probe is precise missing/unsafe capability
evidence, not grounds to substitute POSIX mode alone, ordinary rename,
or a simulated OS. No tester should adjust a real directory's ACL to
obtain success. All mutation is confined to test-generated synthetic
fixtures.

Tests run:

```sh
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline -- --nocapture --test-threads=1
cargo test --locked --offline --release -- --nocapture --test-threads=1
```

The native suite includes actual successful native primitive probe if
supported, populated-directory preservation, root mode and symlink alias
refusal, positive ACL grant rejection, hardlink/symlink/unsafe file mode
refusal, caller-path relocation conflict and a separate native process
lock test. The child-only fixture has no effect in an ordinary suite
enumeration; its parent test verifies actual subprocess receipts.

Development environment is Linux AMD64: Linux tests confirm only explicit
Unsupported; macOS ARM64/AMD64 and Windows ARM64/AMD64 type-check/lint can
inspect target-gated code, never native runtime behavior. Mac SDK linking,
actual OS/volume/ACL/rename/fullsync behavior and actual tests remain
pending the native matrix. Windows store still needs separate native
Security Descriptor/DACL, reparse point, handle identity, sharing/locking,
atomic no-replace/replace and durability implementation and receipts.

## OS references

- Apple [extended ACL retrieval API](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man3/acl_get_fd_np.3.html)
  and [native implementation](https://github.com/apple-oss-distributions/Libc/blob/main/posix1e/acl_file.c);
  the call queries the actual descriptor, not merely mode bits.
- Apple [volume attribute layout](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/getattrlist.2.html),
  [exclusive rename capability](https://developer.apple.com/documentation/foundation/urlresourcekey/volumesupportsexclusiverenamingkey),
  [local volume detection](https://developer.apple.com/library/archive/qa/nw09/_index.html).
- Apple [fcntl/full-sync](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/fcntl.2.html)
  and [fsync semantics](https://developer.apple.com/library/archive/documentation/System/Conceptual/ManPages_iPhoneOS/man2/fsync.2.html).
  These are best-effort system primitives, not power-loss guarantees.
- GitHub [hosted runner labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners);
  availability/resources depend on the repository plan.
