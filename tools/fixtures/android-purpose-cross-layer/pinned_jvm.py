#!/usr/bin/env python3
"""Fetch/verify only the exact Maven JVM fixture dependencies, before isolation."""
import argparse
import hashlib
from pathlib import Path
import subprocess
import tempfile
import time
from urllib.parse import urlsplit

MAVEN = "https://repo.maven.apache.org/maven2"
# Sonatype documents these as canonical TLS endpoints of the same service:
# https://central.sonatype.org/faq/ssl/
# https://central.sonatype.org/faq/429-shared-egress/
# The original coordinate is always requested first. The other spelling may
# only be contacted if the response itself explicitly supplies it.
CANONICAL_HOSTS = frozenset(("repo.maven.apache.org", "repo1.maven.org"))
REDIRECT_CODES = frozenset((301, 302, 303, 307, 308))
MAX_REDIRECTS = 1
ARTIFACTS = (
    ("org.jetbrains.kotlin", "kotlin-compiler-embeddable", "2.1.0", "c1b139a6f251c3b99e92befa326cb75d93a001d74c3ac601155a8cdb0d253783"),
    ("org.jetbrains.kotlin", "kotlin-daemon-embeddable", "2.1.0", "6aa581bd53c3500e380e4bb6b2407f6d233910012f425349c2ed5a8ddbe29eac"),
    ("org.jetbrains.kotlin", "kotlin-reflect", "1.6.10", "3277ac102ae17aad10a55abec75ff5696c8d109790396434b496e75087854203"),
    ("org.jetbrains.kotlin", "kotlin-script-runtime", "2.1.0", "15a2b82119e9f145ea028029bd31166584648a419157c20948c124fa33d40e50"),
    ("org.jetbrains.kotlin", "kotlin-stdlib", "2.1.0", "d6f91b7b0f306cca299fec74fb7c34e4874d6f5ec5b925a0b4de21901e119c3f"),
    ("org.jetbrains.kotlinx", "kotlinx-coroutines-core-jvm", "1.6.4", "c24c8bb27bb320c4a93871501a7e5e0c61607638907b197aef675513d4c820be"),
    ("org.jetbrains.intellij.deps", "trove4j", "1.0.20200330", "c5fd725bffab51846bf3c77db1383c60aaaebfe1b7fe2f00d23fe1b7df0a439d"),
    ("org.jetbrains", "annotations", "13.0", "ace2a10dc8e2d5fd34925ecac03e4988b2c0f851650c94b8cef49ba1bd111478"),
    ("org.jetbrains.kotlinx", "kotlinx-serialization-core-jvm", "1.3.3", "7ef62d1a0114052608d0f541c17b25f1faac17a270d5e26217ac4329ea164752"),
    ("org.jetbrains.kotlinx", "kotlinx-serialization-json-jvm", "1.3.3", "2a0dd7c162c3cc6d713610b81d809bd5976a140dc9efb1eb7152caf093509965"),
)
RUNTIME_NAMES = {"kotlin-stdlib", "annotations", "kotlinx-serialization-core-jvm", "kotlinx-serialization-json-jvm"}
MAX_JAR = 128 * 1024 * 1024
MAX_FETCH_ATTEMPTS = 3


def verified_jar(path, expected):
    if path.is_symlink() or not path.is_file() or not 0 < path.stat().st_size <= MAX_JAR:
        raise RuntimeError(f"missing/invalid pinned artifact: {path.name}")
    digest = hashlib.sha256()
    length = 0
    with path.open("rb") as stream:
        for block in iter(lambda: stream.read(1024 * 1024), b""):
            length += len(block)
            if length > MAX_JAR:
                raise RuntimeError("pinned artifact too large")
            digest.update(block)
    actual = digest.hexdigest()
    if actual != expected:
        raise RuntimeError(f"pinned Maven SHA256 mismatch: {path.name}; "
                           f"bytes={length} expected={expected} actual={actual}")
    return path


def verified_paths(root):
    root = root.resolve(strict=True)
    compiler, runtime = [], []
    for group, name, version, digest in ARTIFACTS:
        jar = verified_jar(root / f"{name}-{version}.jar", digest)
        if not name.startswith("kotlinx-serialization-"):
            compiler.append(jar)
        if name in RUNTIME_NAMES:
            runtime.append(jar)
    return compiler, runtime


class PermanentDownloadError(RuntimeError):
    """External denial or untrusted redirect; no automatic retry."""


def response_fields(result):
    # curl produces its status/size on the first line, and redirect_url
    # (resolved Location) on the second line, if present. No raw output is
    # logged. Unknown/multiline destinations are never followed.
    lines = result.stdout.splitlines()
    fields = lines[0].split() if lines else []
    if (len(fields) != 2 or len(fields[0]) != 3 or not fields[0].isascii()
            or not fields[0].isdigit() or not fields[1].isascii() or not fields[1].isdigit()):
        return None, None, None
    location = lines[1] if len(lines) == 2 else None
    return int(fields[0]), int(fields[1]), location


def canonical_redirect(original, location):
    # Compare exact coordinate paths, not decoded/prefix-matched strings.
    # Do not send credentials, queries or fragments; do not follow a
    # same-host self-loop. Port 443 and no explicit port are equivalent.
    if (not location or not location.isascii() or any(ord(c) <= 32 or ord(c) >= 127 for c in location)
            or "?" in location or "#" in location):
        raise PermanentDownloadError("redirect destination not approved")
    try:
        source = urlsplit(original)
        target = urlsplit(location)
        allowed = (source.scheme == target.scheme == "https"
                   and source.hostname in CANONICAL_HOSTS and target.hostname in CANONICAL_HOSTS
                   and target.hostname != source.hostname
                   and target.netloc in (target.hostname, target.hostname + ":443")
                   and target.port in (None, 443)
                   and target.username is None and target.password is None
                   and not target.query and not target.fragment
                   and target.path == source.path)
    except ValueError:
        allowed = False
    if not allowed:
        raise PermanentDownloadError("redirect destination not approved")
    return location


def verify_download(result, staged, digest):
    # curl --fail does not reject HTTP 206 by itself; require the complete
    # representation, and independently verify exact bytes with pinned SHA256.
    status, size, _ = response_fields(result)
    if status is not None and (300 <= status < 500):
        raise PermanentDownloadError(f"external HTTP status {status}; no retry")
    if result.returncode != 0:
        raise RuntimeError(f"curl exit {result.returncode}")
    if status != 200:
        raise RuntimeError(f"expected complete HTTP 200 response; status={status if status is not None else 'unknown'}")
    if not staged.is_file() or size != staged.stat().st_size:
        raise RuntimeError("downloaded byte count differs from staged file")
    return verified_jar(staged, digest)


def download_exact(root, url, dest, digest):
    # Retry only an incomplete/transient response from the original exact
    # coordinate. Stop on external 4xx denial or an unverified 3xx; no
    # proactive alternate endpoint, and never promote partial bytes.
    for attempt in range(1, MAX_FETCH_ATTEMPTS + 1):
        with tempfile.TemporaryDirectory(prefix="maven-pinned-", dir=root) as tmp:
            headers = ["--header", "Cache-Control: no-cache"] if attempt > 1 else []
            current = url
            hops = 0
            try:
                while True:
                    # A redirect response remains in its own temporary file.
                    # The next request uses a fresh staging file.
                    hop_dir = Path(tmp) / f"hop-{hops}"
                    hop_dir.mkdir()
                    staged = hop_dir / dest.name
                    result = subprocess.run(["curl", "-q", "--fail", "--silent", "--show-error",
                                             "--proto", "=https", "--tlsv1.2", "--max-redirs", "0",
                                             "--connect-timeout", "15", "--max-time", "180",
                                             "--max-filesize", str(MAX_JAR), *headers,
                                             "--write-out", "%{http_code} %{size_download}\n%{redirect_url}",
                                             "--output", str(staged), current],
                                            text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE, check=False)
                    status, _, location = response_fields(result)
                    if status is not None and 300 <= status < 400:
                        if result.returncode != 0 or status not in REDIRECT_CODES or hops >= MAX_REDIRECTS:
                            raise PermanentDownloadError(f"unapproved or exhausted redirect; status={status}")
                        current = canonical_redirect(url, location)
                        hops += 1
                        print(f"pinned Maven fetch {dest.name}: approved official coordinate redirect; status={status}",
                              flush=True)
                        continue
                    verify_download(result, staged, digest)
                    staged.replace(dest)
                    return
            except PermanentDownloadError as error:
                # No raw Location/response/header/body; do not retry an
                # unrelated redirect, denied status, or excessive chain.
                raise RuntimeError(f"pinned Maven fetch {dest.name} stopped: {error}") from None
            except RuntimeError as error:
                print(f"pinned Maven fetch {dest.name}: attempt {attempt}/{MAX_FETCH_ATTEMPTS} failed: {error}",
                      flush=True)
                if attempt == MAX_FETCH_ATTEMPTS:
                    raise RuntimeError(f"unable to verify pinned Maven artifact after bounded retries: {dest.name}") from None
        time.sleep(2 ** (attempt - 1))


def fetch(root):
    root.mkdir(mode=0o700, parents=True, exist_ok=True)
    root = root.resolve(strict=True)
    for group, name, version, digest in ARTIFACTS:
        filename = f"{name}-{version}.jar"
        dest = root / filename
        if dest.exists() or dest.is_symlink():
            # Existing bytes must already be exact; never overwrite an
            # unexpected local file as a side effect of retrying downloads.
            verified_jar(dest, digest)
            continue
        url = f"{MAVEN}/{group.replace('.', '/')}/{name}/{version}/{filename}"
        download_exact(root, url, dest, digest)
    verified_paths(root)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--directory", type=Path, required=True)
    parser.add_argument("--fetch", action="store_true", help="public dependency setup only, before isolation")
    args = parser.parse_args()
    if args.fetch:
        fetch(args.directory)
    compiler, runtime = verified_paths(args.directory)
    print(f"PINNED_JVM_ARTIFACTS_OK: {len(ARTIFACTS)} exact SHA256, {len(compiler)} compiler, {len(runtime)} runtime")
