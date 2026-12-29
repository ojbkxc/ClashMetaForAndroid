"""Offline tests: fake transport and sanitized parsers; zero external traffic."""
import http.client
import io
import socket
import ssl
import unittest
from types import SimpleNamespace
from unittest.mock import patch
from network_acceptance import endpoint_parts, probe_once, udp_echo_once, run_probe, run_udp, cpu_stat, meminfo, battery_info, frame_info, summarize_rows, recovery_result, matrix_rows


class FakeResponse:
    def __init__(self, status=200, length=100_000, headers=None):
        self.status = status
        self.length = length
        self.headers = headers or {}
        self.read = 0

    def getheader(self, name, default=None):
        return self.headers.get(name, default)

    def read1(self, requested):
        n = min(requested, self.length)
        self.read += n
        self.length -= n
        return b"x" * n


class FakeConnection:
    def __init__(self, response):
        self.response = response
        self.sock = None
        self.closed = False

    def request(self, method, path, headers):
        self.method, self.path, self.headers = method, path, headers

    def getresponse(self):
        return self.response

    def close(self):
        self.closed = True


class NetworkAcceptanceTest(unittest.TestCase):
    def test_credential_or_query_endpoint_rejected(self):
        for url in ("https://host:0/a", "http://host/a", "https://u:p@host/a", "https://host/a?token=x",
                    "https://host/a#private", "https://host/a\nsecret"):
            with self.assertRaises(ValueError):
                endpoint_parts(url)
        self.assertEqual(("example.invalid", 443, "/test"), endpoint_parts("https://example.invalid/test"))

    def test_probe_respects_budget_and_never_outputs_endpoint(self):
        conn = FakeConnection(FakeResponse())
        with patch("network_acceptance.ssl.create_default_context", return_value=object()):
            result = probe_once(("example.invalid", 443, "/test"), 65536, 5,
                                lambda *args, **kwargs: conn)
        self.assertTrue(result["ok"])
        self.assertEqual(65536, result["bytes"])
        self.assertEqual(65536, conn.response.read)
        self.assertEqual("bytes=0-65535", conn.headers["Range"])
        self.assertTrue(conn.closed)
        self.assertNotIn("example.invalid", repr(result))
        self.assertIsNotNone(result["throughput_mbps"])
        self.assertTrue(result["full_size"])
        self.assertEqual(65536, result["requested_bytes"])

    def test_pre_http_failures_do_not_disclose_exception_text(self):
        secret = "fixture-private-name"
        for error, phase, reason in (
                (socket.gaierror(socket.EAI_AGAIN, secret), "dns", "dns"),
                (ConnectionRefusedError(secret), "tcp", "io"),
                (TimeoutError(secret), "dns_or_tcp", "timeout")):
            with patch("http.client.HTTPConnection.connect", side_effect=error):
                result = probe_once(("example.invalid", 443, "/fixture"), 65536, 5,
                                    tls_context=object())
            self.assertFalse(result["ok"])
            self.assertEqual(phase, result["failure_phase"])
            self.assertEqual(reason, result["reason"])
            self.assertNotIn(secret, repr(result))
            self.assertNotIn("example.invalid", repr(result))

    def test_tls_handshake_timeout_and_verification_failure_are_distinct(self):
        class FakeSocket:
            def close(self):
                pass

        def tcp_connected(conn):
            conn.sock = FakeSocket()

        class FakeContext:
            def __init__(self, error):
                self.error = error
                self.host = None

            def wrap_socket(self, sock, server_hostname):
                self.host = server_hostname
                raise self.error

        for error, reason in ((TimeoutError("secret"), "timeout"),
                              (ssl.SSLCertVerificationError("secret"), "tls")):
            context = FakeContext(error)
            with patch("http.client.HTTPConnection.connect", tcp_connected):
                result = probe_once(("example.invalid", 443, "/fixture"), 65536, 5,
                                    tls_context=context)
            self.assertEqual("example.invalid", context.host)
            self.assertEqual("tls", result["failure_phase"])
            self.assertEqual(reason, result["reason"])
            self.assertNotIn("secret", repr(result))

    def test_http_stage_timeout_cannot_be_misreported_as_tls_handshake(self):
        class HeaderTimeout(FakeConnection):
            def getresponse(self):
                raise TimeoutError("secret")

        class BodyTlsReadError(FakeResponse):
            def read1(self, requested):
                raise ssl.SSLError("secret")

        for conn, phase, reason in (
                (HeaderTimeout(FakeResponse()), "http_headers", "timeout"),
                (FakeConnection(BodyTlsReadError()), "http_body", "tls"),
                (FakeConnection(FakeResponse(status=403)), "http_response", "http")):
            result = probe_once(("example.invalid", 443, "/fixture"), 65536, 5,
                                lambda *args, **kwargs: conn, tls_context=object())
            self.assertFalse(result["ok"])
            self.assertEqual(phase, result["failure_phase"])
            self.assertEqual(reason, result["reason"])
            self.assertTrue(conn.closed)
            self.assertNotIn("secret", repr(result))

    def test_summary_preserves_failed_stage_denominator_without_arbitrary_fields(self):
        base = dict(kind="probe", version_code=33, network="switching", mode="tun", protocol="anytls")
        rows = [dict(base, ok=False, failure_phase="tls", reason="timeout"),
                dict(base, ok=False, failure_phase="dns", reason="dns"),
                dict(base, ok=False, failure_phase="private-node", reason="private-host"),
                dict(base, ok=False, reason="io"),
                dict(base, ok=True, failure_phase="tls", reason="tls")]
        result, = summarize_rows(rows)
        self.assertEqual(4, result["failed"])
        self.assertEqual(4, sum(result["failure_phase_counts"].values()))
        self.assertEqual(4, sum(result["failure_reason_counts"].values()))
        self.assertEqual(1, result["failure_phase_counts"]["dns"])
        self.assertEqual(1, result["failure_phase_counts"]["tls"])
        self.assertEqual(2, result["failure_phase_counts"]["unknown"])
        self.assertEqual(1, result["failure_reason_counts"]["timeout"])
        self.assertEqual(1, result["failure_reason_counts"]["unknown"])
        self.assertNotIn("private", repr(result))

    def switching_fixture(self):
        identity = dict(kind="probe", version_code=9, network="switching", mode="tun", protocol="vless",
                        run_id="0123456789abcdef", cohort="abcdef0123456789", timeout_s=5, interval_s=2)
        def sample(number, start, end, ok, size=1024*1024, complete=True):
            return dict(identity, sample=number, ok=ok,
                        started_at_utc=f"2026-01-01T00:00:{start:02d}.000Z",
                        at_utc=f"2026-01-01T00:00:{end:02d}.000Z",
                        elapsed_ms=(end-start)*1000, elapsed_from_run_ms=end*1000,
                        requested_bytes=size, full_size=ok and complete, bytes=size if ok and complete else 0)
        rows = [sample(1, 2, 3, True),
                sample(2, 5, 8, True),  # spans the manual marker
                sample(3, 10, 15, False),
                sample(4, 17, 18, True),
                sample(5, 20, 25, False),
                sample(6, 27, 28, True),
                sample(7, 30, 31, True)]
        def footer(samples):
            good = sum(row["ok"] for row in samples)
            return dict(identity, kind="probe_run", attempted=len(samples), succeeded=good,
                        failed=len(samples)-good, planned_samples=len(samples), not_attempted=0,
                        full_size_succeeded=sum(row["full_size"] for row in samples),
                        budget_bytes=20*1024*1024, bytes=sum(row["bytes"] for row in samples))
        return rows, footer

    def test_switch_recovery_requires_two_consecutive_post_marker_full_transfers(self):
        rows, footer = self.switching_fixture()
        value = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06Z")
        self.assertEqual("confirmed", value["status"])
        self.assertEqual(1, value["baseline_full_size"])
        self.assertEqual(1, value["spanning_samples"])
        self.assertEqual(5, value["post_marker_samples"])
        self.assertEqual(2, value["post_marker_failed"])
        self.assertEqual(12000, value["first_full_success_after_marker_ms"])
        self.assertEqual(25000, value["confirmed_after_marker_ms"])

    def test_switch_recovery_never_credits_smaller_or_short_sample_or_missing_baseline(self):
        rows, footer = self.switching_fixture()
        rows[-1].update(requested_bytes=65536, bytes=65536)
        result = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06Z")
        self.assertEqual("not_confirmed", result["status"])
        self.assertIsNone(result["confirmed_after_marker_ms"])
        self.assertEqual(1, result["post_marker_short_or_capped"])
        before_all = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:00Z")
        self.assertEqual("baseline_not_established", before_all["status"])
        self.assertIsNone(before_all["first_full_success_after_marker_ms"])
        self.assertIsNone(before_all["confirmed_after_marker_ms"])
        after_all = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:50Z")
        self.assertEqual("no_post_marker_samples", after_all["status"])
        self.assertIsNone(after_all["observed_post_marker_until_ms"])

    def test_switch_recovery_rejects_incomplete_conflicting_runs_and_clock_jump(self):
        rows, footer = self.switching_fixture()
        marker = "2026-01-01T00:00:06Z"
        for malformed in (
                rows, rows[:-1] + [footer(rows)],
                rows + [dict(footer(rows), interval_s="private")],
                rows + [dict(footer(rows), failed=99)],
                rows[:-1] + [dict(rows[-1], sample=6), footer(rows)],
                rows[:-1] + [dict(rows[-1], elapsed_from_run_ms=999999), footer(rows)]):
            with self.assertRaises(ValueError):
                recovery_result(malformed, marker)
        with self.assertRaises(ValueError):
            recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06")

    def test_short_but_complete_response_measures_availability_not_speed(self):
        conn = FakeConnection(FakeResponse(length=131072))
        result = probe_once(("example.invalid", 443, "/test"), 1048576, 3,
                            lambda *args, **kwargs: conn)
        self.assertTrue(result["ok"])
        self.assertTrue(result["response_complete"])
        self.assertFalse(result["full_size"])
        self.assertIsNone(result["throughput_mbps"])

    def test_compressed_or_wrong_range_payload_is_not_a_valid_sample(self):
        for response, reason in (
                (FakeResponse(headers={"Content-Encoding": "gzip"}), "encoding"),
                (FakeResponse(status=206, headers={"Content-Range": "bytes 1000-100999/*"}), "range"),
                (FakeResponse(status=206, headers={"Content-Range": "bytes 0-99999/90000"}), "range"),
                (FakeResponse(status=206, headers={"Content-Range": "bytes 0-200000/*"}), "range")):
            result = probe_once(("example.invalid", 443, "/test"), 100000, 3,
                                lambda *args, **kwargs: FakeConnection(response))
            self.assertFalse(result["ok"])
            self.assertEqual(reason, result["reason"])
            self.assertEqual(0, response.read)
            self.assertIsNone(result["throughput_mbps"])
        valid = FakeResponse(status=206, headers={"Content-Range": "bytes 0-99999/200000"})
        result = probe_once(("example.invalid", 443, "/test"), 100000, 3,
                            lambda *args, **kwargs: FakeConnection(valid))
        self.assertTrue(result["full_size"])

    def test_headers_and_body_share_one_request_deadline(self):
        response = FakeResponse(length=131072)
        # Start 0, headers 1.5, before body read 1.9, then first chunk at
        # 2.1 (timeout=2); its bytes count against budget, never as speed.
        with patch("network_acceptance.time.monotonic", side_effect=[0, 1.5, 1.9, 2.1, 2.2]):
            result = probe_once(("example.invalid", 443, "/test"), 131072, 2,
                                lambda *args, **kwargs: FakeConnection(response), tls_context=object())
        self.assertFalse(result["ok"])
        self.assertEqual("timeout", result["reason"])
        self.assertEqual(65536, result["bytes"])
        self.assertIsNone(result["throughput_mbps"])

    def test_short_content_length_response_is_never_a_successful_speed_sample(self):
        class ShortSocket:
            def makefile(self, *args, **kwargs):
                return io.BytesIO(b"HTTP/1.1 200 OK\r\nContent-Length: 1048576\r\n\r\n" + b"x" * 131072)
        response = http.client.HTTPResponse(ShortSocket())
        response.begin()
        result = probe_once(("example.invalid", 443, "/test"), 1048576, 3,
                            lambda *args, **kwargs: FakeConnection(response))
        self.assertEqual("truncated", result["reason"])
        self.assertFalse(result["ok"])
        self.assertFalse(result["response_complete"])
        self.assertIsNone(result["throughput_mbps"])
        self.assertEqual(131072, result["bytes"])

    def test_budget_cap_is_not_a_truncated_download(self):
        conn = FakeConnection(FakeResponse())
        result = probe_once(("example.invalid", 443, "/"), 65536, 1, lambda *a, **k: conn)
        self.assertTrue(result["ok"])
        self.assertFalse(result["response_complete"])

    def test_separate_protocol_network_summary_with_legacy_samples(self):
        base = dict(kind="probe", version_code=200021, mode="tun", ok=True)
        rows = [dict(base, network=net, protocol=proto)
                for net in ("wifi", "4g", "5g") for proto in ("hy2", "vless", "anytls")]
        rows.extend([dict(base, network="wifi"), dict(base, network="4g", protocol="private")])
        summaries = list(summarize_rows(rows))
        self.assertEqual(10, len(summaries))
        self.assertTrue(all(s["samples"] == 1 for s in summaries))
        self.assertEqual({"unknown", "hy2", "vless", "anytls"}, {s["protocol"] for s in summaries})

    def test_redirect_is_not_followed_or_read(self):
        conn = FakeConnection(FakeResponse(302))
        with patch("network_acceptance.ssl.create_default_context", return_value=object()):
            result = probe_once(("example.invalid", 443, "/test"), 1024, 5,
                                lambda *args, **kwargs: conn)
        self.assertFalse(result["ok"])
        self.assertEqual("redirect", result["reason"])
        self.assertEqual(0, conn.response.read)
        self.assertTrue(conn.closed)

    def test_explicit_opt_in_and_total_body_budget_are_enforced(self):
        args = SimpleNamespace(confirm_owned_endpoint=False, endpoint="https://example.invalid/test",
                               budget_mib=1, sample_mib=1, samples=10, timeout=2, interval=1,
                               version_code=1, network="4g", mode="tun")
        with patch("network_acceptance.probe_once") as transport:
            with self.assertRaises(SystemExit):
                run_probe(args)
            transport.assert_not_called()
        args.confirm_owned_endpoint = True
        args.protocol = "hy2"
        result = dict(ok=True, reason="ok", status=200, headers_ms=1, elapsed_ms=2,
                      bytes=1024*1024, requested_bytes=1024*1024, full_size=True,
                      response_complete=True, throughput_mbps=1)
        with patch("network_acceptance.probe_once", return_value=result) as transport, patch("network_acceptance.output") as out:
            run_probe(args)
            self.assertEqual(1, transport.call_count)
            self.assertEqual(1024*1024, transport.call_args.args[1])
            self.assertEqual("user_observed", out.call_args.args[0]["network_source"])
            self.assertEqual("hy2", out.call_args.args[0]["protocol"])
            self.assertEqual(2, out.call_count)
            sample = out.call_args_list[0].args[0]
            self.assertIn("started_at_utc", sample)
            self.assertIn("at_utc", sample)
            self.assertLessEqual(sample["started_at_utc"], sample["at_utc"])
            self.assertEqual("probe_run", out.call_args.args[0]["kind"])
            self.assertEqual(9, out.call_args.args[0]["not_attempted"])
            self.assertEqual(0, out.call_args.args[0]["failed"])
            self.assertEqual(1, out.call_args.args[0]["full_size_succeeded"])
            self.assertNotIn("example.invalid", repr(out.call_args_list))
        with patch("network_acceptance.socket.getaddrinfo") as resolve:
            with self.assertRaises(SystemExit):
                run_udp(SimpleNamespace(confirm_owned_endpoint=False))
            resolve.assert_not_called()

    def test_partial_budget_and_failed_attempt_are_not_conflated(self):
        mib = 1024 * 1024
        args = SimpleNamespace(confirm_owned_endpoint=True, endpoint="https://example.invalid/test",
                               budget_mib=1, sample_mib=1, samples=3, timeout=2, interval=1,
                               version_code=1, network="4g", mode="tun", protocol="hy2",
                               cohort="0123456789abcdef")
        outcomes = [dict(ok=False, bytes=mib//2, requested_bytes=mib, full_size=False),
                    dict(ok=True, bytes=mib//2, requested_bytes=mib//2, full_size=True)]
        with patch("network_acceptance.probe_once", side_effect=outcomes) as transport, \
                patch("network_acceptance.time.sleep"), patch("network_acceptance.output") as out:
            run_probe(args)
        calls = transport.call_args_list
        self.assertEqual(mib, calls[0].args[1])
        self.assertEqual(mib//2, calls[1].args[1])
        self.assertIs(calls[0].kwargs["tls_context"], calls[1].kwargs["tls_context"])
        summary = out.call_args.args[0]
        self.assertEqual((2, 1, 1, mib), (summary["attempted"], summary["failed"],
                                          summary["not_attempted"], summary["bytes"]))

    def test_udp_echo_rejects_wrong_nonce_and_has_no_fake_rtt_on_timeout(self):
        class Socket:
            def __init__(self, responses):
                self.responses = iter(responses)
            def settimeout(self, timeout):
                pass
            def send(self, token):
                self.sent = token
            def recv(self, size):
                result = next(self.responses)
                if isinstance(result, Exception):
                    raise result
                return result
        token = b"x" * 32
        good = Socket([b"wrong", token])
        measured = udp_echo_once(good, 1, lambda n: token)
        self.assertTrue(measured["ok"])
        self.assertEqual(token, good.sent)
        failed = udp_echo_once(Socket([b"wrong", TimeoutError()]), 1, lambda n: token)
        self.assertFalse(failed["ok"])
        self.assertIsNone(failed["udp_echo_rtt_ms"])

    def test_read_only_snapshot_parsers_export_only_numeric_fields(self):
        fields = ["S"] + ["0"] * 49
        fields[11], fields[12], fields[19] = "13", "21", "43"
        self.assertEqual({"cpu_user_ticks": 13, "cpu_system_ticks": 21, "process_start_ticks": 43},
                         cpu_stat("123 (private name)) " + " ".join(fields)))
        self.assertEqual({}, cpu_stat("permission denied"))
        self.assertEqual({"pss_kib": 180, "rss_kib": 300},
                         meminfo("TOTAL PSS: 180 TOTAL RSS: 300\nprivate text"))
        self.assertEqual({"battery_level_pct": 77, "charge_counter_uah": 1200, "temperature_deci_c": 299},
                         battery_info("level: 77\nCharge counter: 1200\ntemperature: 299\nprivate data"))
        self.assertEqual({"total_frames": 100, "janky_frames": 3},
                         frame_info("Total frames rendered: 100\nJanky frames: 3 (3%)"))

    def test_summary_keeps_failure_denominator_and_ignores_nonfinite_values(self):
        base = dict(kind="probe", version_code=200015, network="5g", mode="tun")
        rows = [dict(base, ok=True, headers_ms=10, elapsed_ms=100, throughput_mbps=4),
                dict(base, ok=True, headers_ms=30, elapsed_ms=200, throughput_mbps=float("nan")),
                dict(base, ok=False, headers_ms=None, elapsed_ms=500, throughput_mbps=9),
                dict(base, ok=True, network="private address")]
        result, = summarize_rows(rows)
        self.assertEqual(3, result["samples"])
        self.assertEqual(1, result["failed"])
        self.assertEqual(1, result["throughput_samples"])
        self.assertEqual(20, result["headers_median_ms"])
        self.assertEqual(30, result["headers_p95_ms"])
        self.assertEqual(200, result["request_p95_ms"])
        self.assertNotIn("private address", repr(result))
        self.assertEqual(500, result["attempt_p95_ms"])
        self.assertEqual("uncontrolled", result["comparison_basis"])

    def test_summary_keeps_cohort_cap_timeout_and_interval_separate(self):
        base = dict(kind="probe", version_code=2, network="5g", mode="tun", protocol="hy2",
                    requested_bytes=100000, cohort="abcdef0123456789", timeout_s=3,
                    interval_s=2, ok=True, full_size=True, bytes=100000, elapsed_ms=100,
                    throughput_mbps=10)
        rows = [base, dict(base, requested_bytes=200000, bytes=200000),
                dict(base, cohort="1123456789abcdef"), dict(base, timeout_s=10),
                dict(base, interval_s=3), dict(base, cohort="secret-url")]
        summaries = list(summarize_rows(rows))
        self.assertEqual(6, len(summaries))
        self.assertTrue(all(s["samples"] == 1 for s in summaries))
        self.assertEqual(5, sum(s["comparison_basis"] == "user_labeled" for s in summaries))
        self.assertNotIn("secret-url", repr(summaries))

    def test_summary_coverage_rejects_success_only_truncated_measurement(self):
        base = dict(kind="probe", version_code=2, network="wifi", mode="tun", protocol="anytls",
                    requested_bytes=1024*1024, cohort="abcdef0123456789", timeout_s=3,
                    interval_s=2, run_id="12345678abcdef00")
        full = dict(base, sample=1, ok=True, elapsed_ms=1000, bytes=1024*1024,
                    full_size=True, throughput_mbps=8.3)
        failed = dict(base, sample=2, ok=False, elapsed_ms=3000, bytes=0, full_size=False)
        footer = dict(base, kind="probe_run", planned_samples=2, attempted=2,
                      succeeded=1, failed=1, full_size_succeeded=1, not_attempted=0,
                      budget_bytes=2*1024*1024, bytes=1024*1024)
        complete, = summarize_rows([full, failed, footer, dict(full), dict(footer)])
        self.assertEqual("complete", complete["coverage_status"])
        self.assertTrue(complete["comparison_eligible"])
        self.assertEqual(50, complete["observed_success_pct"])
        self.assertEqual(50, complete["observed_full_size_success_pct"])
        partial, = summarize_rows([full, footer])
        self.assertEqual("incomplete", partial["coverage_status"])
        self.assertFalse(partial["comparison_eligible"])
        self.assertEqual(100, partial["observed_success_pct"])  # observed subset, not complete run
        self.assertEqual(1, partial["incomplete_runs"])
        missing_footer, = summarize_rows([full, failed])
        self.assertEqual("incomplete", missing_footer["coverage_status"])
        self.assertFalse(missing_footer["comparison_eligible"])
        with self.assertRaises(ValueError):
            list(summarize_rows([footer]))
        with self.assertRaises(ValueError):
            list(summarize_rows([full, failed, footer, dict(footer, bytes=8)]))

    def test_budget_skipped_run_is_complete_but_short_payload_has_separate_success_rate(self):
        base = dict(kind="probe", version_code=3, network="4g", mode="tun", protocol="hy2",
                    requested_bytes=1024*1024, cohort="abcdef0123456789", timeout_s=3,
                    interval_s=2, run_id="12345678abcdef00")
        failed = dict(base, sample=1, ok=False, bytes=512*1024, full_size=False)
        short = dict(base, sample=2, requested_bytes=512*1024, ok=True, bytes=512*1024,
                     full_size=True)
        footer = dict(base, kind="probe_run", planned_samples=3, attempted=2, succeeded=1,
                      failed=1, full_size_succeeded=1, not_attempted=1,
                      budget_bytes=1024*1024, bytes=1024*1024)
        results = list(summarize_rows([failed, short, footer]))
        self.assertTrue(all(result["comparison_eligible"] for result in results))
        self.assertEqual({0, 100}, {result["observed_full_size_success_pct"] for result in results})
        altered = list(summarize_rows([failed, short, dict(footer, budget_bytes=2*1024*1024)]))
        self.assertTrue(all(result["coverage_status"] == "incomplete" for result in altered))
        short_resource = dict(base, sample=1, ok=True, bytes=128*1024, full_size=False)
        footer = dict(footer, planned_samples=1, attempted=1, not_attempted=0, failed=0,
                      full_size_succeeded=0, bytes=128*1024)
        result, = summarize_rows([short_resource, footer])
        self.assertTrue(result["comparison_eligible"])
        self.assertEqual(100, result["observed_success_pct"])
        self.assertEqual(0, result["observed_full_size_success_pct"])

    def test_matrix_distinguishes_complete_failures_from_missing_or_partial_runs(self):
        def run(number, network="wifi", protocol="hy2", version=1, n=5, mode="tun"):
            identity = dict(version_code=version, network=network, mode=mode, protocol=protocol,
                            cohort="%016x" % (100 + number), timeout_s=5, interval_s=2,
                            run_id="%016x" % number)
            samples = [dict(identity, kind="probe", requested_bytes=1024*1024, sample=i+1,
                            ok=False, bytes=0, full_size=False, elapsed_ms=5000) for i in range(n)]
            return samples + [dict(identity, kind="probe_run", planned_samples=n, attempted=n,
                                   succeeded=0, failed=n, full_size_succeeded=0, not_attempted=0,
                                   budget_bytes=8*1024*1024, bytes=0)]

        rows = []
        for i, network in enumerate(("wifi", "4g", "5g")):
            for j, protocol in enumerate(("hy2", "vless", "anytls")):
                rows.extend(run(i*3+j, network, protocol))
        rows.extend(run(9, version=2)[:-1])
        rows.extend(run(10, "4g", version=2, n=3))
        rows.extend(run(11, "4g", version=2, n=2))
        rows.extend(run(12, "5g", version=2, mode="control"))
        rows.extend(run(13, "switching", version=2))
        results = list(matrix_rows(rows + rows))
        self.assertEqual(18, len(results))
        self.assertTrue(all(r["coverage"] == "recorded" for r in results[:9]))
        self.assertEqual(5, results[0]["groups"][0]["metrics"]["failed"])
        self.assertEqual(0, results[0]["groups"][0]["metrics"]["observed_success_pct"])
        self.assertIsNone(results[0]["groups"][0]["metrics"]["throughput_median_mbps"])
        self.assertEqual("unverified", results[9]["coverage"])
        self.assertIsNone(results[9]["groups"][0]["metrics"])
        self.assertEqual("under_sampled", results[12]["coverage"])
        self.assertEqual(2, len(results[12]["groups"]))
        self.assertEqual("missing", results[15]["coverage"])
        self.assertEqual([], results[15]["groups"])
        with self.assertRaises(ValueError):
            list(matrix_rows(run(14, mode="control")))
        with self.assertRaises(ValueError):
            list(matrix_rows(rows + [dict(rows[0], elapsed_ms=100)]))

    def test_switch_recovery_reports_relapse_after_initial_confirmation(self):
        rows, footer = self.switching_fixture()
        no_followup = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06Z")
        self.assertIsNone(no_followup["stable_through_observed_end"])
        self.assertEqual(0, no_followup["post_confirmation_samples"])
        failed = dict(rows[-1], sample=8, ok=False, full_size=False, bytes=0,
                      started_at_utc="2026-01-01T00:00:33Z", at_utc="2026-01-01T00:00:35Z",
                      elapsed_ms=2000, elapsed_from_run_ms=35000)
        rows.append(failed)
        relapse = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06Z")
        self.assertEqual("confirmed", relapse["status"])
        self.assertEqual(1, relapse["post_confirmation_failed"])
        self.assertFalse(relapse["stable_through_observed_end"])
        rows[-1].update(ok=True, full_size=True, bytes=1024*1024)
        stable = recovery_result(rows + [footer(rows)], "2026-01-01T00:00:06Z")
        self.assertEqual(1, stable["post_confirmation_full_size"])
        self.assertTrue(stable["stable_through_observed_end"])

    def test_summary_goodput_charges_failed_and_short_attempt_durations(self):
        base = dict(kind="probe", version_code=2, network="wifi", mode="tun", protocol="hy2",
                    requested_bytes=1000000, cohort="abcdef0123456789", timeout_s=3,
                    interval_s=2, run_id="12345678abcdef00")
        full = dict(base, sample=1, ok=True, elapsed_ms=1000, bytes=1000000,
                    full_size=True, throughput_mbps=10)
        short = dict(base, sample=2, ok=True, elapsed_ms=500, bytes=100000,
                    full_size=False, throughput_mbps=80)
        failed = dict(base, sample=3, ok=False, elapsed_ms=2500, bytes=500000,
                      full_size=False, throughput_mbps=999)
        summary, = summarize_rows([full, short, failed, dict(full)])
        self.assertEqual(3, summary["samples"])
        self.assertEqual(1, summary["full_size_succeeded"])
        self.assertEqual(1, summary["short_succeeded"])
        self.assertEqual(10, summary["throughput_median_mbps"])
        self.assertEqual(2, summary["full_payload_goodput_mbps"])
        self.assertEqual(1000, summary["request_p95_ms"])
        self.assertEqual(2500, summary["attempt_p95_ms"])
        self.assertEqual(33.33, summary["failure_pct"])
        with self.assertRaises(ValueError):
            list(summarize_rows([full, dict(full, elapsed_ms=1200)]))
        incomplete, = summarize_rows([full, dict(short, elapsed_ms=None), failed])
        self.assertIsNone(incomplete["full_payload_goodput_mbps"])


if __name__ == "__main__":
    unittest.main()
