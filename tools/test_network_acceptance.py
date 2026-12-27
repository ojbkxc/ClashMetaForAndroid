"""Offline tests: fake transport and sanitized parsers; zero external traffic."""
import http.client
import io
import unittest
from types import SimpleNamespace
from unittest.mock import patch
from network_acceptance import endpoint_parts, probe_once, udp_echo_once, run_probe, run_udp, cpu_stat, meminfo, battery_info, frame_info, summarize_rows


class FakeResponse:
    def __init__(self, status=200):
        self.status = status
        self.length = 100_000
        self.read = 0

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
                      bytes=1024*1024, response_complete=True, throughput_mbps=1)
        with patch("network_acceptance.probe_once", return_value=result) as transport, patch("network_acceptance.output") as out:
            run_probe(args)
            self.assertEqual(1, transport.call_count)
            self.assertEqual(1024*1024, transport.call_args.args[1])
            self.assertEqual("user_observed", out.call_args.args[0]["network_source"])
            self.assertEqual("hy2", out.call_args.args[0]["protocol"])
            self.assertNotIn("example.invalid", repr(out.call_args))
        with patch("network_acceptance.socket.getaddrinfo") as resolve:
            with self.assertRaises(SystemExit):
                run_udp(SimpleNamespace(confirm_owned_endpoint=False))
            resolve.assert_not_called()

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


if __name__ == "__main__":
    unittest.main()
