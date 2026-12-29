#!/usr/bin/env python3
"""Opt-in, finite device/network measurements. Stdlib only; no automatic uploads."""
import argparse
import datetime as dt
import http.client
import json
import math
import re
import secrets
import socket
import ssl
import statistics
import subprocess
import time
import urllib.parse

MIB = 1024 * 1024
NETWORKS = ("wifi", "4g", "5g", "ethernet", "switching", "unknown")
MODES = ("tun", "control", "legacy-proxy")
PROTOCOLS = ("hy2", "vless", "anytls", "other", "unknown")
PACKAGE = "com.lxseek.alpha"
# Fixed codes only; never copy an exception string or arbitrary input into output.
FAILURE_PHASES = ("dns", "dns_or_tcp", "tcp", "tls", "http_request", "http_headers",
                  "http_response", "http_body", "unknown")
FAILURE_REASONS = ("dns", "tls", "timeout", "io", "redirect", "http", "encoding",
                   "range", "truncated", "empty", "unknown")


class ObservedHTTPSConnection(http.client.HTTPSConnection):
    """Observe endpoint-client phases without changing address selection or trust."""

    def connect(self):
        # The stdlib's TCP connector includes the resolver, so a generic
        # failure before connection is not necessarily a pure TCP failure.
        self.failure_phase = "dns_or_tcp"
        http.client.HTTPConnection.connect(self)
        self.failure_phase = "tls"
        # Match HTTPSConnection.connect's SNI handling and trust context.
        # No HTTP CONNECT tunnel is configured by this tool.
        server_hostname = self._tunnel_host or self.host
        self.sock = self._context.wrap_socket(self.sock, server_hostname=server_hostname)
        self.failure_phase = "http_request"



def timestamp():
    return dt.datetime.now(dt.timezone.utc).isoformat(timespec="milliseconds")


def endpoint_parts(value):
    if any(ord(ch) < 32 or ord(ch) == 127 for ch in value):
        raise ValueError("invalid endpoint")
    u = urllib.parse.urlsplit(value)
    if (u.scheme != "https" or not u.hostname or u.username is not None or
            u.password is not None or u.query or u.fragment or "?" in value or "#" in value):
        raise ValueError("use an HTTPS test resource without credentials, query or fragment")
    try:
        port = u.port if u.port is not None else 443
        if port == 0:
            raise ValueError("invalid endpoint port")
    except ValueError:
        raise ValueError("invalid endpoint port") from None
    return u.hostname, port, u.path or "/"


def millis(seconds):
    return round(seconds * 1000, 2)


def probe_once(endpoint, limit, timeout, connection_factory=ObservedHTTPSConnection,
               tls_context=None):
    """Measure one GET; never follow redirects or retain body."""
    host, port, path = endpoint
    # Loading platform trust stores is local harness setup, not network latency.
    context = tls_context if tls_context is not None else ssl.create_default_context()
    start = time.monotonic()
    deadline = start + timeout
    total = 0
    headers_ms = None
    status = None
    conn = None
    ok = False
    reason = "io"
    complete = False
    body_seconds = 0.0
    phase = "unknown"
    try:
        conn = connection_factory(host, port, timeout=timeout, context=context)
        conn.request("GET", path, headers={
            "Connection": "close", "Accept-Encoding": "identity",
            "User-Agent": "ClashMetaForAndroid-network-acceptance/1",
            "Range": "bytes=0-%d" % (limit - 1),
        })
        phase = "http_headers"
        response = conn.getresponse()
        status = response.status
        headers_at = time.monotonic()
        headers_ms = millis(headers_at - start)
        if headers_at >= deadline:
            raise TimeoutError()
        phase = "http_response"
        if status not in (200, 206):
            reason = "redirect" if 300 <= status < 400 else "http"
        elif response.getheader("Content-Encoding", "identity").strip().lower() != "identity":
            # Compressed bytes cannot be compared with identity representations.
            reason = "encoding"
        else:
            # Do not reset the wall deadline after the headers arrive. DNS and
            # individual protocol reads may overrun it (OS/socket timeouts are
            # inactivity limits), so check it whenever Python regains control.
            body_start = headers_at
            # HTTPResponse.read1 can return EOF without IncompleteRead on
            # a truncated Content-Length body. Check against the original size.
            expected = response.length
            # A valid 206 must begin at the requested zero offset. The range
            # itself also supplies an expected size for chunked responses.
            if status == 206:
                match = re.fullmatch(r"bytes 0-([0-9]+)/(?:([0-9]+)|\*)",
                                     response.getheader("Content-Range", ""), re.IGNORECASE)
                if not match:
                    reason = "range"
                else:
                    range_size = int(match.group(1)) + 1
                    representation_size = (int(match.group(2)) if match.group(2) else None)
                    if (range_size > limit or
                            (representation_size is not None and range_size > representation_size) or
                            (expected is not None and expected != range_size)):
                        reason = "range"
                    else:
                        expected = range_size
            while reason != "range" and total < limit:
                phase = "http_body"
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError()
                if conn.sock is not None:
                    conn.sock.settimeout(max(0.001, min(timeout, remaining)))
                block = response.read1(min(64 * 1024, limit - total))
                total += len(block)
                if time.monotonic() >= deadline:
                    raise TimeoutError()
                if not block:
                    complete = expected is None or total == expected
                    break
            body_seconds = time.monotonic() - body_start
            if reason != "range":
                # A bounded transfer can end at the limit intentionally.
                if expected is not None:
                    complete = total == expected
                truncated = expected is not None and total != min(limit, expected)
                ok = total > 0 and not truncated
                reason = "truncated" if truncated else ("ok" if ok else "empty")
    except socket.gaierror:
        reason = "dns"
        phase = "dns"
    except ssl.SSLError:
        reason = "tls"
        # A TLS record/read error after successful handshake belongs to the
        # HTTP stage, not falsely to initial certificate negotiation.
        if phase == "unknown":
            phase = getattr(conn, "failure_phase", "unknown")
    except (TimeoutError, socket.timeout):
        reason = "timeout"
        if phase == "unknown":
            phase = getattr(conn, "failure_phase", "unknown")
    except (OSError, http.client.HTTPException, ValueError) as error:
        reason = "io"
        if phase == "unknown":
            phase = getattr(conn, "failure_phase", "unknown")
        if phase == "dns_or_tcp" and isinstance(error, ConnectionError):
            # Refused/reset/aborted connections are actual socket errors;
            # generic timeouts stay conservative (resolver or connection).
            phase = "tcp"
    finally:
        if conn is not None:
            try:
                conn.close()
            except OSError:
                pass
    # A short but complete resource proves reachability, not the intended
    # fixed-size throughput. Only transfers filling the requested cap qualify.
    full_size = ok and total == limit
    throughput = (round(total * 8 / body_seconds / 1_000_000, 3)
                  if full_size and total >= 64 * 1024 and body_seconds > 0 else None)
    if phase not in FAILURE_PHASES:
        phase = "unknown"
    return dict(ok=ok, reason=reason, failure_phase=None if ok else phase,
                status=status, headers_ms=headers_ms,
                elapsed_ms=millis(time.monotonic()-start), bytes=total,
                requested_bytes=limit, full_size=full_size,
                response_complete=complete, throughput_mbps=throughput)


def output(row):
    print(json.dumps(row, ensure_ascii=False, separators=(",", ":"), allow_nan=False), flush=True)


def sample_identity(args):
    return dict(version_code=args.version_code, network=args.network,
                network_source="user_observed", mode=args.mode,
                protocol=getattr(args, "protocol", "unknown"))


def run_probe(args):
    if not args.confirm_owned_endpoint:
        raise SystemExit("Pass --confirm-owned-endpoint only for your authorized test resource.")
    try:
        endpoint = endpoint_parts(args.endpoint)
    except ValueError as error:
        raise SystemExit(str(error)) from None
    # A random opaque cohort token supplied by the tester separates A/B
    # setups without recording endpoint addresses, node names or credentials.
    cohort = getattr(args, "cohort", None)
    if cohort is not None and not re.fullmatch(r"[0-9a-f]{16}", cohort):
        raise SystemExit("Use a random 16-digit lowercase hex cohort token, not an identifying label.")
    identity = dict(**sample_identity(args), cohort=cohort, run_id=secrets.token_hex(8),
                    timeout_s=args.timeout, interval_s=args.interval)
    try:
        context = ssl.create_default_context()
    except (OSError, ValueError):
        raise SystemExit("Cannot initialize TLS trust for the test client.") from None
    budget = args.budget_mib * MIB
    remaining = budget
    start = time.monotonic()
    attempted = succeeded = full_size = 0
    for number in range(1, args.samples + 1):
        if remaining <= 0:
            break
        sample_started = timestamp()
        sample = probe_once(endpoint, min(args.sample_mib * MIB, remaining), args.timeout,
                            tls_context=context)
        attempted += 1
        succeeded += int(sample["ok"])
        full_size += int(sample["full_size"])
        remaining -= sample["bytes"]
        output(dict(kind="probe", **identity, started_at_utc=sample_started, at_utc=timestamp(),
                    elapsed_from_run_ms=millis(time.monotonic()-start), sample=number, **sample))
        if number != args.samples and remaining > 0:
            time.sleep(args.interval)
    output(dict(kind="probe_run", **identity, planned_samples=args.samples, attempted=attempted,
                succeeded=succeeded, failed=attempted-succeeded, full_size_succeeded=full_size,
                not_attempted=args.samples-attempted, budget_bytes=budget, bytes=budget-remaining,
                elapsed_ms=millis(time.monotonic()-start)))


def udp_echo_once(sock, timeout, token_factory=secrets.token_bytes):
    """A nonce-checked UDP echo measures path RTT to a controlled endpoint only."""
    token = token_factory(32)
    start = time.monotonic()
    try:
        sock.settimeout(timeout)
        sock.send(token)
        while True:
            remaining = timeout - (time.monotonic() - start)
            if remaining <= 0:
                raise TimeoutError()
            sock.settimeout(max(.001, remaining))
            if sock.recv(1024) == token:
                return dict(ok=True, reason="ok", udp_echo_rtt_ms=millis(time.monotonic()-start))
    except (TimeoutError, socket.timeout):
        return dict(ok=False, reason="timeout", udp_echo_rtt_ms=None)
    except OSError:
        return dict(ok=False, reason="io", udp_echo_rtt_ms=None)


def run_udp(args):
    if not args.confirm_owned_endpoint:
        raise SystemExit("Pass --confirm-owned-endpoint only for your authorized UDP echo service.")
    if not args.host or any(ch.isspace() or ch in "/?#@" for ch in args.host):
        raise SystemExit("Use only the hostname or IP of your authorized echo service.")
    family = {"auto": socket.AF_UNSPEC, "ipv4": socket.AF_INET, "ipv6": socket.AF_INET6}[args.family]
    try:
        address = socket.getaddrinfo(args.host, args.port, family, socket.SOCK_DGRAM)[0]
        used_family = "ipv6" if address[0] == socket.AF_INET6 else "ipv4"
    except (OSError, IndexError, ValueError):
        output(dict(kind="udp_summary", **sample_identity(args), sent=0,
                    succeeded=0, reason="resolve", family=None))
        return
    results = []
    try:
        with socket.socket(address[0], socket.SOCK_DGRAM) as sock:
            sock.connect(address[4])
            for number in range(1, args.samples+1):
                result = udp_echo_once(sock, args.timeout)
                results.append(result)
                output(dict(kind="udp", **sample_identity(args), family=used_family,
                            sample=number, at_utc=timestamp(), **result))
                if number < args.samples:
                    time.sleep(.25)
    except OSError:
        output(dict(kind="udp_summary", **sample_identity(args), family=used_family,
                    sent=len(results), succeeded=sum(r["ok"] for r in results), reason="io"))
        return
    times = [r["udp_echo_rtt_ms"] for r in results if r["ok"]]
    output(dict(kind="udp_summary", **sample_identity(args), family=used_family,
                sent=len(results), succeeded=len(times),
                loss_pct=round(100*(len(results)-len(times))/len(results), 2) if results else None,
                udp_echo_rtt_median_ms=statistics.median(times) if times else None,
                udp_echo_rtt_p95_ms=nearest_rank(times, .95), reason="complete"))


def field(text, pattern):
    match = re.search(pattern, text, flags=re.MULTILINE | re.IGNORECASE)
    return int(match.group(1)) if match else None


def cpu_stat(text):
    # Linux /proc/PID/stat field 2 may contain spaces or ')' characters.
    end = text.rfind(")")
    if end <= 0:
        return {}
    fields = text[end+1:].split()
    try:
        return dict(cpu_user_ticks=int(fields[11]), cpu_system_ticks=int(fields[12]),
                    process_start_ticks=int(fields[19]))
    except (IndexError, ValueError):
        return {}


def meminfo(text):
    return dict(pss_kib=field(text, r"\bTOTAL PSS:\s*(\d+)"),
                rss_kib=field(text, r"\bTOTAL RSS:\s*(\d+)"))


def battery_info(text):
    return dict(battery_level_pct=field(text, r"^\s*level:\s*(\d+)"),
                charge_counter_uah=field(text, r"^\s*charge counter:\s*(\d+)"),
                temperature_deci_c=field(text, r"^\s*temperature:\s*(-?\d+)"))


def frame_info(text):
    return dict(total_frames=field(text, r"^\s*Total frames rendered:\s*(\d+)"),
                janky_frames=field(text, r"^\s*Janky frames:\s*(\d+)"))


def adb_read(serial, *args):
    # Only explicit-device, read-only app-specific commands. Never emit
    # stderr, adb serial, full dumps, network addresses or other apps' records.
    try:
        result = subprocess.run(["adb", "-s", serial, "shell", *args],
                                capture_output=True, text=True, timeout=12, check=False)
        return result.stdout if result.returncode == 0 else ""
    except (OSError, subprocess.TimeoutExpired):
        return ""


def snapshot(args):
    if not args.confirm_owned_device:
        raise SystemExit("Pass --confirm-owned-device only for your authorized test phone.")
    rows = []
    for role, process in (("ui", PACKAGE), ("core", PACKAGE + ":background")):
        pids = adb_read(args.serial, "pidof", process).split()
        for pid in pids:
            if not re.fullmatch(r"[1-9][0-9]{0,9}", pid):
                continue
            before = cpu_stat(adb_read(args.serial, "cat", "/proc/" + pid + "/stat"))
            memory = meminfo(adb_read(args.serial, "dumpsys", "meminfo", pid))
            # Discard a snapshot if the app process exited or its PID was
            # recycled between the reads. No other process metadata is emitted.
            current = adb_read(args.serial, "pidof", process).split()
            after = cpu_stat(adb_read(args.serial, "cat", "/proc/" + pid + "/stat"))
            if pid not in current:
                continue
            if (before.get("process_start_ticks") is not None and after.get("process_start_ticks") is not None
                    and before["process_start_ticks"] != after["process_start_ticks"]):
                continue
            rows.append(dict(role=role, **after, **memory))
    ticks = adb_read(args.serial, "getconf", "CLK_TCK").strip()
    output(dict(kind="snapshot", **sample_identity(args), at_utc=timestamp(),
                processes=rows, clock_ticks_per_second=int(ticks) if ticks.isdigit() and int(ticks)>0 else None,
                **battery_info(adb_read(args.serial, "dumpsys", "battery")),
                **frame_info(adb_read(args.serial, "dumpsys", "gfxinfo", PACKAGE))))


def nearest_rank(values, percentile):
    if not values:
        return None
    ordered = sorted(values)
    return ordered[max(0, math.ceil(len(ordered)*percentile)-1)]


def valid_run_id(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{16}", value) is not None


def complete_probe_run(samples, footer):
    """Determine capture completeness, not successful network reachability."""
    if footer is None or not samples:
        return False
    identity = ("version_code", "network", "mode", "protocol", "cohort", "timeout_s", "interval_s")
    numbers = [row.get("sample") for row in samples]
    if (any(type(n) is not int for n in numbers)
            or sorted(numbers) != list(range(1, len(samples) + 1))
            or any(any(row.get(key) != footer.get(key) for key in identity) for row in samples)
            or any(type(row.get("ok")) is not bool or type(row.get("full_size")) is not bool
                   or type(row.get("requested_bytes")) is not int or not 1 <= row["requested_bytes"] <= 64 * MIB
                   or type(row.get("bytes")) is not int or not 0 <= row["bytes"] <= row["requested_bytes"]
                   or row["full_size"] != (row["ok"] and row["bytes"] == row["requested_bytes"])
                   for row in samples)):
        return False
    integer_fields = ("planned_samples", "attempted", "succeeded", "failed",
                      "full_size_succeeded", "not_attempted", "budget_bytes", "bytes")
    if any(type(footer.get(key)) is not int for key in integer_fields):
        return False
    planned, attempted, budget = footer["planned_samples"], footer["attempted"], footer["budget_bytes"]
    succeeded = sum(row["ok"] for row in samples)
    total_bytes = sum(row["bytes"] for row in samples)
    # In this harness only budget exhaustion permits the footer to skip
    # planned attempts. Interrupted or partial JSONL is not a complete run.
    return (1 <= attempted == len(samples) <= planned <= 60
            and MIB <= budget <= 256 * MIB
            and footer["succeeded"] == succeeded and footer["failed"] == attempted - succeeded
            and footer["full_size_succeeded"] == sum(row["full_size"] for row in samples)
            and footer["not_attempted"] == planned - attempted
            and footer["bytes"] == total_bytes <= budget
            and (attempted == planned or total_bytes == budget))



def summarize_rows(rows):
    groups = {}
    seen = {}
    run_rows = {}
    footers = {}
    for row in rows:
        run_id = row.get("run_id")
        if row.get("kind") == "probe_run" and valid_run_id(run_id):
            if run_id in footers and footers[run_id] != row:
                raise ValueError("Conflicting completion records for one run.")
            footers[run_id] = row
            continue
        if row.get("kind") != "probe" or row.get("network") not in NETWORKS or row.get("mode") not in MODES:
            continue
        version = row.get("version_code")
        if type(version) is not int or version <= 0 or type(row.get("ok")) is not bool:
            continue
        protocol = row.get("protocol", "unknown")
        if protocol not in PROTOCOLS:
            continue
        cohort = row.get("cohort")
        if not isinstance(cohort, str) or not re.fullmatch(r"[0-9a-f]{16}", cohort):
            cohort = None
        size = row.get("requested_bytes")
        timeout = row.get("timeout_s")
        interval = row.get("interval_s")
        # Old JSONL remains readable but is kept apart and cannot substantiate
        # a controlled same-size A/B comparison. Never merge a final smaller
        # budget-capped request into the intended larger transfer size.
        if type(size) is not int or not 1 <= size <= 64 * MIB:
            size = None
        if type(timeout) is not int or not 2 <= timeout <= 120:
            timeout = None
        if type(interval) is not int or not 1 <= interval <= 30:
            interval = None
        run_id = row.get("run_id")
        number = row.get("sample")
        if valid_run_id(run_id) and type(number) is int and 1 <= number <= 60:
            sample_key = (run_id, number)
            if sample_key in seen:
                if seen[sample_key] != row:
                    raise ValueError("Conflicting records for one run/sample. Use the original measurement files.")
                continue
            seen[sample_key] = row
        if valid_run_id(run_id):
            run_rows.setdefault(run_id, []).append(row)
        key = (version, row["network"], row["mode"], protocol, cohort, size, timeout, interval)
        groups.setdefault(key, []).append(row)

    # A completion footer without its samples cannot be silently dropped
    # from controlled results. Retain observed partial runs but mark them
    # explicitly and withhold their validated comparison flag.
    if any(run_id not in run_rows for run_id in footers):
        raise ValueError("A completed probe run has no retained samples; include the original measurement file.")
    complete = {run_id: complete_probe_run(samples, footers.get(run_id))
                for run_id, samples in run_rows.items()}

    def values(rows, key):
        return [row[key] for row in rows
                if type(row.get(key)) in (float, int) and math.isfinite(row[key]) and row[key] >= 0]

    # Mixed None/str/int keys need a stable total order.
    for key in sorted(groups, key=lambda items: tuple("" if value is None else str(value) for value in items)):
        version, network, mode, protocol, cohort, size, timeout, interval = key
        samples = groups[key]
        tracked = {row["run_id"] for row in samples if valid_run_id(row.get("run_id"))}
        complete_runs = sum(complete[run_id] for run_id in tracked)
        incomplete_runs = len(tracked) - complete_runs
        untracked_samples = sum(not valid_run_id(row.get("run_id")) for row in samples)
        coverage = ("incomplete" if incomplete_runs else
                    "untracked" if untracked_samples else "complete")
        labeled = cohort is not None and size is not None and timeout is not None and interval is not None
        good = [row for row in samples if row["ok"]]
        if size is None:
            # Explicitly marked legacy: retain the old summary, never imply
            # its historical throughput estimates used the same sample size.
            full = []
            throughput = values(good, "throughput_mbps")
        else:
            full = [row for row in good if row.get("full_size") is True and
                    type(row.get("bytes")) is int and row["bytes"] == size]
            throughput = values(full, "throughput_mbps")
        header = values(good, "headers_ms")
        elapsed = values(good, "elapsed_ms")
        attempt_elapsed = values(samples, "elapsed_ms")
        # Count only completed fixed-size payloads as useful delivery and
        # include each failed/short attempt's request duration. Exclude
        # intersample pacing; if any duration is missing, don't guess.
        total_ms = sum(attempt_elapsed)
        effective = (round(len(full) * size * 8 / total_ms / 1000, 3)
                     if size is not None and len(attempt_elapsed) == len(samples)
                     and total_ms > 0 else None)
        failure_counts = {code: 0 for code in FAILURE_PHASES}
        reason_counts = {code: 0 for code in FAILURE_REASONS}
        for row in samples:
            if not row["ok"]:
                phase = row.get("failure_phase")
                reason = row.get("reason")
                failure_counts[phase if phase in FAILURE_PHASES else "unknown"] += 1
                reason_counts[reason if reason in FAILURE_REASONS else "unknown"] += 1
        yield dict(kind="summary", version_code=version, network=network, mode=mode, protocol=protocol,
                   cohort=cohort, requested_bytes=size, timeout_s=timeout, interval_s=interval,
                   comparison_basis=("user_labeled" if labeled else "uncontrolled"),
                   coverage_status=coverage, comparison_eligible=labeled and coverage == "complete",
                   complete_runs=complete_runs, incomplete_runs=incomplete_runs,
                   untracked_samples=untracked_samples,
                   samples=len(samples), succeeded=len(good), failed=len(samples)-len(good),
                   # Legacy failure_pct remains the observed subset rate,
                   # never an estimate of missing attempts.
                   failure_pct=round(100 * (len(samples)-len(good))/len(samples), 2),
                   observed_success_pct=round(100 * len(good)/len(samples), 2),
                   observed_full_size_success_pct=(round(100 * len(full)/len(samples), 2)
                                                   if size is not None else None),
                   failure_phase_counts=failure_counts, failure_reason_counts=reason_counts,
                   full_size_succeeded=len(full) if size is not None else None,
                   short_succeeded=len(good)-len(full) if size is not None else None,
                   headers_median_ms=statistics.median(header) if header else None,
                   headers_p95_ms=nearest_rank(header, .95),
                   request_p95_ms=nearest_rank(elapsed, .95),
                   attempt_p95_ms=nearest_rank(attempt_elapsed, .95),
                   attempt_latency_samples=len(attempt_elapsed),
                   throughput_samples=len(throughput),
                   throughput_median_mbps=statistics.median(throughput) if throughput else None,
                   throughput_min_mbps=min(throughput) if throughput else None,
                   throughput_max_mbps=max(throughput) if throughput else None,
                   full_payload_goodput_mbps=effective)


def matrix_rows(rows):
    """Inventory same-size TUN observations. Coverage is not a pass/fail verdict."""
    networks = ("wifi", "4g", "5g")
    protocols = ("hy2", "vless", "anytls")
    by_version = {}
    for group in summarize_rows(rows):
        if group["mode"] != "tun":
            continue
        cells = by_version.setdefault(group["version_code"], {})
        key = (group["network"], group["protocol"])
        if key[0] not in networks or key[1] not in protocols:
            continue
        # Keep every setup separate. In particular, two partial cohorts or
        # different body caps must never add up to five comparable attempts.
        record = {field: group[field] for field in (
            "cohort", "requested_bytes", "timeout_s", "interval_s", "coverage_status",
            "comparison_eligible", "samples", "complete_runs", "incomplete_runs")}
        record["metrics"] = None
        if group["comparison_eligible"]:
            record["metrics"] = {field: group[field] for field in (
                "succeeded", "failed", "full_size_succeeded", "observed_success_pct",
                "observed_full_size_success_pct", "attempt_latency_samples", "attempt_p95_ms",
                "headers_median_ms", "headers_p95_ms", "throughput_samples",
                "throughput_median_mbps", "full_payload_goodput_mbps")}
        cells.setdefault(key, []).append(record)
    if not by_version:
        raise ValueError("No TUN probe samples found. Supply original Android probe JSONL files.")
    for version, cells in sorted(by_version.items()):
        for network in networks:
            for protocol in protocols:
                groups = cells.get((network, protocol), [])
                largest = max((g["samples"] for g in groups if g["comparison_eligible"]), default=0)
                coverage = ("missing" if not groups else "unverified" if not largest else
                            "under_sampled" if largest < 5 else "recorded")
                yield dict(kind="matrix_cell", version_code=version, mode="tun",
                           network=network, protocol=protocol, coverage=coverage, groups=groups)


def utc_marker(value):
    """Only UTC wall-clock markers from the test phone, never a free-form label."""
    if not isinstance(value, str) or not re.fullmatch(
            r"\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(?:\.\d{1,6})?(?:Z|\+00:00)", value):
        raise ValueError("Use a UTC ISO-8601 timestamp.")
    try:
        return dt.datetime.fromisoformat(value.replace("Z", "+00:00"))
    except ValueError:
        raise ValueError("Invalid UTC timestamp.") from None


def recovery_result(rows, restored_at):
    """Analyze one complete switching run after a tester-observed link restore.

    This does not determine actual Internet recovery time. Only complete-size
    successful requests starting after the marker count; in-flight requests,
    short bodies and unobserved tail windows cannot establish recovery.
    """
    marker = utc_marker(restored_at)
    records = [r for r in rows if r.get("kind") in ("probe", "probe_run")]
    footers = [r for r in records if r["kind"] == "probe_run"]
    if len(footers) != 1:
        raise ValueError("Recovery requires one complete switching run with its summary record.")
    footer, = footers
    run_id = footer.get("run_id")
    cohort = footer.get("cohort")
    if (not isinstance(run_id, str) or not re.fullmatch(r"[0-9a-f]{16}", run_id)
            or not isinstance(cohort, str) or not re.fullmatch(r"[0-9a-f]{16}", cohort)
            or footer.get("network") != "switching" or footer.get("mode") not in MODES
            or footer.get("protocol") not in PROTOCOLS
            or type(footer.get("version_code")) is not int or not 1 <= footer["version_code"] <= 2_147_483_647
            or type(footer.get("timeout_s")) is not int or not 2 <= footer["timeout_s"] <= 120
            or type(footer.get("interval_s")) is not int or not 1 <= footer["interval_s"] <= 30):
        raise ValueError("Recovery requires a labeled switching run.")
    identity = {k: footer.get(k) for k in
                ("run_id", "cohort", "network", "mode", "protocol", "version_code", "timeout_s", "interval_s")}
    samples = [r for r in records if r["kind"] == "probe"]
    if (not 1 <= len(samples) <= 60 or type(footer.get("attempted")) is not int
            or footer["attempted"] != len(samples)
            or any(any(row.get(k) != v for k, v in identity.items()) for row in samples)
            or any(type(row.get("sample")) is not int for row in samples)):
        raise ValueError("Missing or mismatched switching samples.")
    ordered = sorted(samples, key=lambda row: row["sample"])
    if [row["sample"] for row in ordered] != list(range(1, len(ordered) + 1)):
        raise ValueError("Missing or duplicate switching samples.")
    timed = []
    prior_end = prior_elapsed = None
    for row in ordered:
        start = utc_marker(row.get("started_at_utc"))
        end = utc_marker(row.get("at_utc"))
        elapsed = row.get("elapsed_from_run_ms")
        duration = row.get("elapsed_ms")
        requested = row.get("requested_bytes")
        if (type(requested) is not int or not 1 <= requested <= 64 * MIB
                or type(row.get("ok")) is not bool
                or type(elapsed) not in (int, float) or not math.isfinite(elapsed) or elapsed < 0
                or type(duration) not in (int, float) or not math.isfinite(duration) or duration < 0
                or end < start or abs((end - start).total_seconds() * 1000 - duration) > 1000
                or (prior_end is not None and (start < prior_end or elapsed < prior_elapsed
                    or abs((end - prior_end).total_seconds() * 1000 - (elapsed - prior_elapsed)) > 1000))):
            raise ValueError("Invalid sample or inconsistent clock; repeat with a stable phone clock.")
        timed.append((row, start, end))
        prior_end, prior_elapsed = end, elapsed
    if (type(footer.get("succeeded")) is not int
            or footer["succeeded"] != sum(row["ok"] for row in ordered)
            or type(footer.get("failed")) is not int
            or footer["failed"] != len(ordered) - footer["succeeded"]):
        raise ValueError("Switching summary counts do not match its samples.")
    if not complete_probe_run(ordered, footer):
        raise ValueError("Switching run coverage or byte totals are inconsistent.")
    # Do not credit a smaller final budget-capped sample with recovery to
    # the original load. Earlier run samples use the intended cap.
    size = ordered[0]["requested_bytes"]
    def full(row):
        return (row["ok"] and row.get("full_size") is True and row["requested_bytes"] == size
                and type(row.get("bytes")) is int and row["bytes"] == size)

    before = [row for row, start, end in timed if end < marker]
    spanning = [row for row, start, end in timed if start < marker <= end]
    after = [(row, end) for row, start, end in timed if start >= marker]
    first = confirmation = None
    confirmation_index = None
    consecutive = 0
    for index, (row, end) in enumerate(after):
        if full(row):
            if first is None:
                first = end
            consecutive += 1
            if consecutive == 2 and confirmation is None:
                confirmation = end
                confirmation_index = index
        else:
            consecutive = 0
    followup = after[confirmation_index + 1:] if confirmation_index is not None else []
    baseline_count = sum(full(row) for row in before)
    if not baseline_count:
        status = "baseline_not_established"
    elif not after:
        status = "no_post_marker_samples"
    elif confirmation is None:
        status = "not_confirmed"
    else:
        status = "confirmed"
    # An observation bound, not lower/upper causality bounds on service
    # recovery. Marker and full sample end UTC are measured on the test phone.
    return dict(kind="recovery", **identity, requested_bytes=size,
                status=status, baseline_samples=len(before), baseline_full_size=baseline_count,
                spanning_samples=len(spanning), post_marker_samples=len(after),
                post_marker_failed=sum(not row["ok"] for row, end in after),
                post_marker_short_or_capped=sum(row["ok"] and not full(row) for row, end in after),
                post_marker_full_size=sum(full(row) for row, end in after),
                post_marker_success_pct=(round(100 * sum(row["ok"] for row, end in after)/len(after), 2)
                                         if after else None),
                post_marker_full_size_success_pct=(round(100 * sum(full(row) for row, end in after)/len(after), 2)
                                                   if after else None),
                post_confirmation_samples=len(followup) if baseline_count and confirmation is not None else None,
                post_confirmation_failed=(sum(not row["ok"] for row, end in followup)
                                          if baseline_count and confirmation is not None else None),
                post_confirmation_full_size=(sum(full(row) for row, end in followup)
                                             if baseline_count and confirmation is not None else None),
                # Require at least one additional full request after the
                # initial confirmation before claiming stability through the
                # end of the observed run; do not infer unobserved intervals.
                stable_through_observed_end=(all(full(row) for row, end in followup)
                                             if baseline_count and confirmation is not None and followup else None),
                first_full_success_after_marker_ms=(millis((first - marker).total_seconds())
                                                     if first is not None and baseline_count else None),
                confirmed_after_marker_ms=(millis((confirmation - marker).total_seconds())
                                            if confirmation is not None and baseline_count else None),
                observed_post_marker_until_ms=(millis((after[-1][1] - marker).total_seconds())
                                                if after else None))


def read_jsonl(paths):
    rows = []
    for path in paths:
        with open(path, encoding="utf-8") as file:
            for line in file:
                try:
                    value = json.loads(line)
                except json.JSONDecodeError:
                    continue
                if isinstance(value, dict):
                    rows.append(value)
    return rows


def bounded_int(low, high):
    def parse(value):
        n = int(value)
        if not low <= n <= high:
            raise argparse.ArgumentTypeError("must be %d..%d" % (low, high))
        return n
    return parse


def common_args(parser):
    parser.add_argument("--version-code", type=bounded_int(1, 2_147_483_647), required=True)
    parser.add_argument("--network", choices=NETWORKS, required=True, help="User-observed network label, not device telemetry.")
    parser.add_argument("--mode", choices=MODES, required=True)
    parser.add_argument("--protocol", choices=PROTOCOLS, type=str.lower, default="unknown",
                        help="Manually confirmed proxy protocol. Never inferred from latency.")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    commands = parser.add_subparsers(dest="command", required=True)
    p = commands.add_parser("probe", help="Run on an authorized Android test client, not the desktop.")
    common_args(p)
    p.add_argument("--endpoint", required=True)
    p.add_argument("--confirm-owned-endpoint", action="store_true")
    p.add_argument("--cohort", help="Random 16-digit lowercase hex token shared only by identical A/B test setups.")
    p.add_argument("--sample-mib", type=bounded_int(1, 64), default=1)
    p.add_argument("--budget-mib", type=bounded_int(1, 256), default=8)
    p.add_argument("--samples", type=bounded_int(1, 60), default=5)
    p.add_argument("--interval", type=bounded_int(1, 30), default=2)
    p.add_argument("--timeout", type=bounded_int(2, 120), default=10)
    p.set_defaults(action=run_probe)
    u = commands.add_parser("udp", help="Run on the test phone against your authorized nonce-echo UDP service.")
    common_args(u)
    u.add_argument("--host", required=True)
    u.add_argument("--port", type=bounded_int(1, 65535), required=True)
    u.add_argument("--family", choices=("auto", "ipv4", "ipv6"), default="auto")
    u.add_argument("--confirm-owned-endpoint", action="store_true")
    u.add_argument("--samples", type=bounded_int(1, 100), default=20)
    u.add_argument("--timeout", type=bounded_int(1, 10), default=2)
    u.set_defaults(action=run_udp)
    s = commands.add_parser("snapshot", help="Read one app/phone metrics snapshot over explicit adb.")
    common_args(s)
    s.add_argument("--serial", required=True)
    s.add_argument("--confirm-owned-device", action="store_true")
    s.set_defaults(action=snapshot)
    m = commands.add_parser("summarize", help="Aggregate local JSONL probe results.")
    m.add_argument("input", nargs="+")
    matrix = commands.add_parser("matrix", help="Show offline Wi-Fi, 4G and 5G TUN coverage by build and protocol.")
    matrix.add_argument("input", nargs="+")
    def summarize(args):
        rows = read_jsonl(args.input)
        try:
            for row in args.aggregate(rows):
                output(row)
        except ValueError as error:
            raise SystemExit(str(error)) from None
    m.set_defaults(action=summarize, aggregate=summarize_rows)
    matrix.set_defaults(action=summarize, aggregate=matrix_rows)
    r = commands.add_parser("recovery", help="Analyze one local switching run after a manual UTC link-restored marker.")
    r.add_argument("input")
    r.add_argument("--restored-at", required=True, help="UTC ISO-8601 marker from the test phone, Z or +00:00.")
    def recovery(args):
        try:
            output(recovery_result(read_jsonl([args.input]), args.restored_at))
        except ValueError as error:
            raise SystemExit(str(error)) from None
    r.set_defaults(action=recovery)
    args = parser.parse_args()
    args.action(args)


if __name__ == "__main__":
    main()
