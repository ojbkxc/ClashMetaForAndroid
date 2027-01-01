"""Independent offline signed *candidate review* for native viewer bundles.

Test/review only. No signing key access, native launch, download, extraction,
installation, WASM ABI, OS signature, production trust or release approval.
The caller supplies an already reviewed external signer and exact archive
expectations. Signing a build-only candidate cannot make it launchable.
"""
from dataclasses import dataclass
import hashlib
import io
import json
import re
from zipfile import ZipFile, BadZipFile
from verify_plugin_isolation import binary_kind, TARGETS
from package_browser_viewer import LOCK_SHA256, MAX_BINARY, MAX_METADATA

DOMAIN = b"lxseek-native-browser-viewer-candidate-review-v1\0"
MAX_ARCHIVE = 128 * 1024 * 1024
MAX_INFLATED = 2 * MAX_BINARY + 5 * MAX_METADATA
HEX = re.compile(r"[0-9a-f]{64}\Z")
COMMIT = re.compile(r"[0-9a-f]{40}\Z")
VERSION = re.compile(r"(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})\.(?:0|[1-9][0-9]{0,8})\Z")

class Refusal(ValueError):
    pass

def need(ok, why):
    if not ok:
        raise Refusal(why)

def sha(data):
    return hashlib.sha256(data).hexdigest()

def canonical(obj):
    return (json.dumps(obj, sort_keys=True, indent=2) + "\n").encode("utf-8")

def unique_object(pairs):
    obj = {}
    for key, value in pairs:
        need(key not in obj, "duplicate metadata field")
        obj[key] = value
    return obj

def decode_exact(raw):
    need(0 < len(raw) <= MAX_METADATA, "metadata bounds")
    obj = json.loads(raw, object_pairs_hook=unique_object)
    need(isinstance(obj, dict) and canonical(obj) == raw, "noncanonical metadata")
    return obj

def digest_record(row):
    need(isinstance(row, dict) and set(row) == {"bytes", "sha256"} and
         type(row["bytes"]) is int and 0 < row["bytes"] <= MAX_METADATA and
         isinstance(row["sha256"], str) and HEX.fullmatch(row["sha256"]),
         "invalid evidence record")

@dataclass(frozen=True)
class Expected:
    # From independent native owner/publisher review, not derived from archive
    # name, page, plugin, or a self-reported manifest/signature.
    source_commit: str
    target: str
    version: str
    archive_sha256: str
    signer_sha256: str

def validate_expectation(e):
    need(isinstance(e, Expected) and COMMIT.fullmatch(e.source_commit) and
         e.target in TARGETS and VERSION.fullmatch(e.version) and
         HEX.fullmatch(e.archive_sha256) and HEX.fullmatch(e.signer_sha256),
         "invalid reviewed expectation")

def verify_candidate_archive(raw, expected):
    validate_expectation(expected)
    need(isinstance(raw, bytes) and 0 < len(raw) <= MAX_ARCHIVE and
         sha(raw) == expected.archive_sha256, "archive digest or bounds mismatch")
    extension = ".exe" if "windows" in expected.target else ""
    binary_names = {"bin/lxseek-browser-preview"+extension, "bin/lxseek-browser-origin"+extension}
    members = binary_names | {"README.md", "LICENSE", "NOTICE", "Cargo.lock", "candidate-manifest.json"}
    with ZipFile(io.BytesIO(raw)) as z:
        infos = z.infolist()
        need(len(infos) == len(members) and {i.filename for i in infos} == members,
             "unexpected or duplicate archive member")
        need(sum(i.file_size for i in infos) <= MAX_INFLATED, "expanded candidate too large")
        for i in infos:
            executable = i.filename in binary_names
            limit = MAX_BINARY if executable else MAX_METADATA
            need(i.create_system == 3 and i.external_attr >> 16 == (0o100755 if executable else 0o100644)
                 and not i.flag_bits & 1 and 0 < i.file_size <= limit,
                 "wrong archive member mode, encryption or size")
        manifest_raw = z.read("candidate-manifest.json")
        m = decode_exact(manifest_raw)
        need(set(m) == {"schema_version", "kind", "version", "source_commit", "target", "lock_sha256",
             "native_compiler", "native_target_probe", "pure_policy_test", "target_dependency_graph",
             "binaries", "requires_explicit_local_review", "autostart", "plugin_runtime_included",
             "gui_execution_verified", "navigation_verified", "storage_cleanup_verified",
             "network_or_proxy_isolation_verified", "signed", "release_eligible"},
             "unexpected candidate manifest fields")
        need(type(m["schema_version"]) is int and m["schema_version"] == 1 and
             m["kind"] == "standalone_native_browser_viewer_candidate" and
             m["version"] == expected.version and m["source_commit"] == expected.source_commit and
             m["target"] == expected.target and m["native_compiler"] == "1.100.1",
             "unexpected candidate manifest identity")
        need(m["requires_explicit_local_review"] is True and all(m[k] is False for k in (
             "autostart", "plugin_runtime_included", "gui_execution_verified", "navigation_verified",
             "storage_cleanup_verified", "network_or_proxy_isolation_verified", "signed", "release_eligible")),
             "candidate flags changed")
        need(m["lock_sha256"] == LOCK_SHA256 and sha(z.read("Cargo.lock")) == LOCK_SHA256,
             "candidate lock mismatch")
        for k in ("native_target_probe", "pure_policy_test"):
            digest_record(m[k])
        graph = m["target_dependency_graph"]
        need(isinstance(graph, dict) and set(graph) == {"bytes", "sha256", "unique_names"} and
             type(graph["unique_names"]) is int and 0 < graph["unique_names"] <= 4096,
             "graph evidence shape")
        digest_record({k: graph[k] for k in ("bytes", "sha256")})
        need(isinstance(m["binaries"], dict) and set(m["binaries"]) == binary_names,
             "candidate binary inventory")
        for name in binary_names:
            data = z.read(name)
            row = m["binaries"][name]
            need(row == {"bytes": len(data), "sha256": sha(data),
                         "format": binary_kind(data[:1 << 20], expected.target)},
                 "candidate binary readback or header mismatch")
        # Read all remaining data to verify CRC and archive integrity. No extraction.
        for name in ("README.md", "LICENSE", "NOTICE"):
            z.read(name)
    # Evidence shape/recorded hashes are not independent GUI/OS signatures;
    # exact trust in the selected archive is the local reviewer's authority.
    return sha(manifest_raw)

def prepare_review(raw, expected):
    # Public, unsigned detached message for separately authorized reviewer.
    # This is never a production release manifest.
    manifest_sha = verify_candidate_archive(raw, expected)
    record = {
        "schema_version": 1,
        "kind": "native_browser_viewer_candidate_review",
        "target": expected.target,
        "source_commit": expected.source_commit,
        "version": expected.version,
        "archive_bytes": len(raw),
        "archive_sha256": expected.archive_sha256,
        "candidate_manifest_sha256": manifest_sha,
        "reviewer_public_key_sha256": expected.signer_sha256,
        "execution_authorized": False,
        "release_eligible": False,
    }
    return canonical(record)

@dataclass(frozen=True)
class VerifiedReview:
    record_sha256: str
    archive_sha256: str
    source_commit: str
    target: str
    version: str
    reviewer_public_key_sha256: str
    # Fixed review-only state; no caller-supplied success/enable/launch fields.
    @property
    def state(self):
        return "candidate_verified_not_launchable"

def verify_review(raw, expected, record, signature, externally_pinned_key):
    # Optional offline tool dependency only, never base/runtime/manager.
    try:
        from cryptography.hazmat.primitives.asymmetric.ed25519 import Ed25519PublicKey
        from cryptography.exceptions import InvalidSignature
    except ImportError as exc:
        raise Refusal("optional offline review verifier unavailable") from exc
    validate_expectation(expected)
    need(isinstance(record, bytes) and 0 < len(record) <= MAX_METADATA and
         isinstance(signature, bytes) and len(signature) == 64 and
         isinstance(externally_pinned_key, bytes) and len(externally_pinned_key) == 32 and
         sha(externally_pinned_key) == expected.signer_sha256,
         "missing or wrong externally reviewed key/signature")
    try:
        Ed25519PublicKey.from_public_bytes(externally_pinned_key).verify(signature, DOMAIN + record)
        need(prepare_review(raw, expected) == record, "signed review does not match candidate")
    except (InvalidSignature, BadZipFile, ValueError, TypeError, OSError) as exc:
        raise Refusal("candidate signature/bytes verification failed") from exc
    return VerifiedReview(sha(record), expected.archive_sha256, expected.source_commit,
                          expected.target, expected.version, expected.signer_sha256)


@dataclass(frozen=True)
class ReviewScope:
    # Supplied by the trusted local native owner; not a webpage request token.
    owner_epoch: int
    session_epoch: int
    trust_epoch: int

class CandidateReviewSession:
    """Transient read-only management projection. No installed/active state,
    start/stop, grant, OS adapter, disk persistence or launch method exists.
    A real host must obtain scope/trust from its live authority, not the UI."""
    def __init__(self, scope):
        need(isinstance(scope, ReviewScope) and all(type(i) is int and i > 0 for i in
             (scope.owner_epoch, scope.session_epoch, scope.trust_epoch)), "scope required")
        self._scope = scope
        self._closed = False
        self._receipt = None

    def observe(self, current, raw, expected, record, signature, externally_pinned_key,
                explicit_local_review):
        # Refresh always clears old metadata first. No sticky success after
        # revocation, source mismatch or cancellation.
        self._receipt = None
        if self._closed or current != self._scope:
            self.close()
            return False
        if explicit_local_review is not True:
            return False
        try:
            self._receipt = verify_review(raw, expected, record, signature, externally_pinned_key)
        except Refusal:
            return False
        return True

    def view(self, current):
        if self._closed or current != self._scope:
            self.close()
            return None
        return self._receipt

    def close(self):
        self._receipt = None
        self._closed = True
