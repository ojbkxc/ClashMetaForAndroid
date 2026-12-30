# Isolated Windows private-store primitive probe

This independent crate is **not** a plugin store, persistent service,
installer, privilege broker, or generic file-management adapter.
It uses only a fixed synthetic fixture and existing public Win32 bindings.
The existing Linux package catalogue remains the sole production store,
and Windows/macOS remain unsupported as production package stores.
No APK or service dependency links this crate.

`probe_private_empty_directory` accepts only an explicitly prepared
canonical, existing, owner-private **empty scratch directory**. It creates
only five fixed test names with public synthetic contents. It refuses a
populated directory, arbitrary caller data, unknown security or unsupported
native primitives. Existing files never get permissions "fixed". Probe
files remain for inspection on success or failure; no automatic deletion
or recovery of unknown data is attempted. Non-Windows and non-64-bit
targets return Unsupported without opening a file.

## Narrow evidence and boundaries

- The current effective identity is independently checked: no impersonating
  thread token; actual process TokenUser (reject the three built-in service SIDs), TokenElevation
  false and enabled Administrators membership false. No credential,
  privilege assignment, account creation, group change, or administrative
  access is requested. The optional native CI must use an ordinary token;
  a hosted elevated runner is a **real blocker**, not a passing test.
- Explicit private root DACL must be protected, non-default, present and
  non-null, exact current TokenUser owner, one simple explicit allow ACE
  for that same verified SID with FILE_ALL_ACCESS and no inheritance
  flags. No Everyone, Users, Administrators, SYSTEM or unknown inherited/
  conditional grant is silently accepted. Even known benign extra ACEs
  are outside the deliberately narrow probe. Files receive precisely
  this security descriptor at exclusive creation and are verified again
  by live handle; the existing root's DACL is never changed.
- Only a canonical absolute local DOS-disk path (extended form) on owned
  fixed NTFS with persistent ACLs. Every ancestor including root is opened
  separately with FILE_FLAG_OPEN_REPARSE_POINT, checked for the actual
  normalized final handle path, disk/directory type, reparse tag,
  volume/file ID, then held **without share-delete** during the operation.
  No UNC, remote drive, unsafe aliases, ADS, reparse traversal, directory
  replacement, hard-linked file or unknown volume is accepted. Ancestor
  DACLs need not be private (Windows system directories often aren't);
  their held no-delete-sharing native handles protect the observed path,
  while the root and file protected DACLs control access. This is a
  point-in-time ordinary local account check, not a sandbox against
  malicious same-UID processes or privileged administrators.
- Actual CREATE_NEW, no overwrite (verified existing-name refusal),
  native LockFileEx fail-immediate exclusive lock on one byte, same-
  process incompatible independent open, and mandatory native child
  process lock busy then reacquired receipts in tests.
- Native NTFS `SetFileInformationByHandle(FileRenameInfo)`, relative to
  the held destination directory, ReplaceIfExists false, source and target
  exact native identity checks and verified collision preservation. For
  the constrained replacement proof, a cooperative single lock guards
  compare of exact old/new file IDs and bytes, independent CREATE_NEW
  backup of old bytes with flush/readback, a second current check, then
  native FileRenameInfo with ReplaceIfExists true. The resulting active
  file must be the original replacement inode with exact new bytes; the
  old backup bytes must still be verified. No MoveFile/cross-volume
  copy/delete or pathname-only replacement, no claiming that this is
  an atomic kernel **compare-and-swap** against an uncooperative writer.
  No automatic rollback if results are unknown.
- Actual write-through file handle and FlushFileBuffers calls, exact
  final-file, root/ancestor path and DACL readback. This demonstrates
  specific native same-volume replacement and file-level flush receipts,
  not full crash/power-loss atomicity or directory metadata durability.
  No request for a privileged volume flush. The receipt's
  `directory_durability_verified` and `production_store_available` remain
  false regardless of result. Unknown or inconsistent evidence is an
  error, not successful settlement.

## Native tests and CI

The manually dispatched
`.github/workflows/rust-windows-store-probe.yaml` proposes actual Windows
2025 AMD64 and Windows 11 ARM64 hosted runner tests at the exact Git SHA
and pinned Rust 1.100.1. It uses publicly locked windows-sys 0.61.2 and
windows-link 0.2.1, no APK/signing material, service registration,
credential retrieval or privilege changes. The **ordinary_owner_receipt**
guard is exercised before any filesystem fixture: if the runner's default
token is elevated or an enabled administrator, the job honestly fails
before writing a test directory. The same native tests can run in an
ordinary-user native Windows environment. Never reinterpret an elevated
runner's result as ordinary-owner evidence or create another user, turn
on Developer Mode, grant a privilege or loosen the DACL for this test.

Actual target-only fixtures create a private temporary directory **with
the native protected DACL at creation**. Positive broad-DACL tests create
an extra Everyone read ACE only on their own new synthetic directory/file
and assert rejection. The actual reparse test creates an NTFS junction
between two dedicated synthetic directories using FSCTL_SET_REPARSE_POINT
on an ordinary handle; it asserts native reparse tag/identity rejection,
and removes only that junction name with RemoveDirectoryW rather than
recursing through it. If the OS denies junction creation, record a test
failure; do not enable privileges or silently skip. Other fixtures check
noncanonical paths, hard-link refusal, no delete-sharing root handles,
exact bytes, existing output, old backup preservation, and real native
child lock receipt. Child-only fixture is invoked by its parent with
exact expected busy/free result; an ordinary test enumeration does not
count as child-process evidence.

```sh
cargo fmt --all -- --check
cargo clippy --locked --offline --all-targets -- -D warnings
cargo test --locked --offline native::tests::ordinary_owner_receipt -- --exact --nocapture
cargo test --locked --offline -- --nocapture --test-threads=1
cargo test --locked --offline --release -- --nocapture --test-threads=1
```

Development host is Linux AMD64: D/R tests here establish only explicit
Unsupported; both Windows 64-bit targets are cross-type-checked and linted
against the pinned public bindings, **not** linked/running natively.
macOS AArch64/AMD64 compile-only unsupported fallback is separate from the
independent native macOS candidate. Native Windows access checks,
DACL creation/readback, locking, source-relative rename, replacement,
junction behavior and actual flush receipts still require native CI.
A successful run would support further audited schema adapter work, not
automatically enable a package manager or waive power-loss verification.

## Technical reference

- Microsoft [GetSecurityInfo](https://learn.microsoft.com/windows/win32/api/aclapi/nf-aclapi-getsecurityinfo),
  [ACL inspection](https://learn.microsoft.com/windows/win32/secauthz/getting-information-from-an-acl),
  [security descriptors](https://learn.microsoft.com/windows/win32/secauthz/security-descriptor-operations).
- Microsoft [CreateFileW](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-createfilew),
  [FILE_RENAME_INFO](https://learn.microsoft.com/windows/win32/api/winbase/ns-winbase-file_rename_info),
  [native file ID behavior](https://learn.microsoft.com/windows/win32/api/fileapi/ns-fileapi-by_handle_file_information),
  [LockFileEx](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-lockfileex),
  [FlushFileBuffers](https://learn.microsoft.com/windows/win32/api/fileapi/nf-fileapi-flushfilebuffers).
- Microsoft [reparse point handling](https://learn.microsoft.com/windows/win32/fileio/reparse-points-and-file-operations),
  [FSCTL_SET_REPARSE_POINT](https://learn.microsoft.com/windows/win32/api/winioctl/ni-winioctl-fsctl_set_reparse_point),
  and [mount-point data format](https://learn.microsoft.com/openspecs/windows_protocols/ms-fscc/ca069dad-ed16-42aa-b057-b6b207f447cc).
- GitHub [hosted runner labels](https://docs.github.com/en/actions/reference/runners/github-hosted-runners),
  native availability and token policy independently verified at run time.
