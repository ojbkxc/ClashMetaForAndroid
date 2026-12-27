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


def probe_once(endpoint, limit, timeout, connection_factory=http.client.HTTPSConnection):
    """Measure one application-level GET; never follow redirects or retain body."""
    host, port, path = endpoint
    start = time.monotonic()
    total = 0
    headers_ms = None
    status = None
    conn = None
    ok = False
    reason = "io"
    complete = False
    body_seconds = 0.0
    try:
        conn = connection_factory(host, port, timeout=timeout, context=ssl.create_default_context())
        conn.request("GET", path, headers={
            "Connection": "close", "Accept-Encoding": "identity",
            "User-Agent": "ClashMetaForAndroid-network-acceptance/1",
            "Range": "bytes=0-%d" % (limit - 1),
        })
        response = conn.getresponse()
        status = response.status
        headers_at = time.monotonic()
        headers_ms = millis(headers_at - start)
        if not 200 <= status < 300:
            reason = "redirect" if 300 <= status < 400 else "http"
        else:
            # Deadline and bytes are bounded independently. HTTP response bodies
            # are intentionally discarded and never included in output.
            deadline = headers_at + timeout
            body_start = headers_at
            # HTTPResponse.read1 can return EOF without IncompleteRead on
            # a truncated Content-Length body. Check against the original size.
            expected = response.length
            while total < limit:
                remaining = deadline - time.monotonic()
                if remaining <= 0:
                    raise TimeoutError()
                if conn.sock is not None:
                    conn.sock.settimeout(max(0.001, min(timeout, remaining)))
                block = response.read1(min(64 * 1024, limit - total))
                if not block:
                    complete = expected is None or total == expected
                    break
                total += len(block)
            body_seconds = time.monotonic() - body_start
            # A bounded transfer can end at the limit intentionally.
            if expected is not None:
                complete = total == expected
            truncated = expected is not None and total < min(limit, expected)
            ok = total > 0 and not truncated
            reason = "truncated" if truncated else ("ok" if ok else "empty")
    except ssl.SSLError:
        reason = "tls"
    except (TimeoutError, socket.timeout):
        reason = "timeout"
    except (OSError, http.client.HTTPException, ValueError):
        reason = "io"
    finally:
        if conn is not None:
            try:
                conn.close()
            except OSError:
                pass
    throughput = (round(total * 8 / body_seconds / 1_000_000, 3)
                  if ok and total >= 64 * 1024 and body_seconds > 0 else None)
    return dict(ok=ok, reason=reason, status=status, headers_ms=headers_ms,
                elapsed_ms=millis(time.monotonic()-start), bytes=total,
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
    remaining = args.budget_mib * MIB
    start = time.monotonic()
    for number in range(1, args.samples + 1):
        if remaining <= 0:
            break
        sample = probe_once(endpoint, min(args.sample_mib * MIB, remaining), args.timeout)
        remaining -= sample["bytes"]
        output(dict(kind="probe", **sample_identity(args), at_utc=timestamp(),
                    elapsed_from_run_ms=millis(time.monotonic()-start), sample=number, **sample))
        if number != args.samples and remaining > 0:
            time.sleep(args.interval)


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


def summarize_rows(rows):
    groups = {}
    for row in rows:
        if row.get("kind") != "probe" or row.get("network") not in NETWORKS or row.get("mode") not in MODES:
            continue
        version = row.get("version_code")
        if type(version) is not int or version <= 0 or type(row.get("ok")) is not bool:
            continue
        protocol = row.get("protocol", "unknown")
        if protocol not in PROTOCOLS:
            continue
        groups.setdefault((version, row["network"], row["mode"], protocol), []).append(row)
    def values(rows, key):
        return [row[key] for row in rows
                if type(row.get(key)) in (float, int) and math.isfinite(row[key]) and row[key] >= 0]
    for (version, network, mode, protocol), samples in sorted(groups.items()):
        good = [row for row in samples if row["ok"]]
        throughput = values(good, "throughput_mbps")
        header = values(good, "headers_ms")
        elapsed = values(good, "elapsed_ms")
        yield dict(kind="summary", version_code=version, network=network, mode=mode, protocol=protocol,
                   samples=len(samples), succeeded=len(good), failed=len(samples)-len(good),
                   headers_median_ms=statistics.median(header) if header else None,
                   headers_p95_ms=nearest_rank(header, .95),
                   request_p95_ms=nearest_rank(elapsed, .95),
                   throughput_samples=len(throughput),
                   throughput_median_mbps=statistics.median(throughput) if throughput else None,
                   throughput_min_mbps=min(throughput) if throughput else None,
                   throughput_max_mbps=max(throughput) if throughput else None)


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
    def summarize(args):
        rows = []
        for path in args.input:
            with open(path, encoding="utf-8") as file:
                for line in file:
                    try:
                        value = json.loads(line)
                    except json.JSONDecodeError:
                        continue
                    if isinstance(value, dict):
                        rows.append(value)
        for row in summarize_rows(rows):
            output(row)
    m.set_defaults(action=summarize)
    args = parser.parse_args()
    args.action(args)


if __name__ == "__main__":
    main()
