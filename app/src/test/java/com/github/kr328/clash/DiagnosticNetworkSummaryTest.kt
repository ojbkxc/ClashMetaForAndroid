package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.log.DiagnosticNetworkSummary
import org.junit.Assert.*
import org.junit.Test

class DiagnosticNetworkSummaryTest {
    private fun entry(source: D.Source, event: D.Event, detail: Int? = null) =
        D.Entry(1L, source, D.Level.INFO, event, detail)

    @Test fun journalSeparatesPathServiceAndUpdaterTransport() {
        val summary = DiagnosticNetworkSummary(listOf(
            entry(D.Source.NETWORK, D.Event.NETWORK_PATH_CHANGED, 1),
            entry(D.Source.NETWORK, D.Event.NETWORK_PATH_CHANGED, 0),
            entry(D.Source.NETWORK, D.Event.NETWORK_PATH_CHANGED, 123),
            entry(D.Source.NETWORK, D.Event.DNS_CHANGED, 3),
            entry(D.Source.PROXY, D.Event.SERVICE_READY),
            entry(D.Source.TUN, D.Event.SERVICE_FAILED),
            entry(D.Source.UPDATE, D.Event.UPDATE_CHECK_FAILED),
            entry(D.Source.UPDATE, D.Event.UPDATE_TRANSPORT_FAILURE, 4),
            entry(D.Source.UPDATE, D.Event.UPDATE_TRANSPORT_FAILURE, 999),
            entry(D.Source.PROXY, D.Event.UPDATE_TRANSPORT_FAILURE, 1), // invalid source
            entry(D.Source.APP, D.Event.QUEUE_OVERFLOW, 999)
        )).journalLines().joinToString("\n")
        assertTrue(summary.contains("selected_or_restored=1 unavailable=1 unknown=1"))
        assertTrue(summary.contains("DNS_CHANGED: notifications=1 (not resolver failures)"))
        assertTrue(summary.contains("ready_events=1 failed_events=1"))
        assertTrue(summary.contains("transport_timeout=0 dns=0 connect=0 tls=1 io=0 unknown=1 (update API only)"))
        assertTrue(summary.contains("reported_dropped_at_least=999"))
    }

    @Test fun strictProbeRowsAreAggregatedButUnknownAndArbitraryTextIsNotRetained() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val line = "[APP] NETDIAG v1 kind=direct protocol=anytls phase=probe result=timeout count=2 elapsed_ms=300"
        summary.observeCore(line)
        summary.observeCore(line.replace("count=2 elapsed_ms=300", "count=1 elapsed_ms=200"))
        summary.observeCore("[APP] NETDIAG v1 kind=health protocol=all phase=website result=failed count=3 elapsed_ms=40")
        summary.observeCore(line.replace("protocol=anytls", "protocol=fixture-secret"))
        summary.observeCore(line + " node=fixture-private")
        summary.observeCore(line.replace("count=2", "count=9999999999"))
        summary.observeCore("unrelated core text fixture-private")
        val text = summary.coreLines().joinToString("\n")
        assertTrue(text.contains("kind=direct protocol=anytls phase=probe result=timeout records=2 count=3 max_batch_ms=300"))
        assertTrue(text.contains("kind=health protocol=all phase=website result=failed records=1 count=3 max_batch_ms=40"))
        assertTrue(text.contains("Unrecognized structured probe records: 3"))
        assertFalse(text.contains("fixture"))
    }

    @Test fun cumulativeTransportSnapshotsAreNeverSummedOrTreatedAsProbeResults() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val line = "[APP] NETDIAG v1 kind=transport protocol=anytls phase=tcp_setup result=timeout count=10 elapsed_ms=400"
        summary.observeCore(line)
        summary.observeCore(line.replace("count=10 elapsed_ms=400", "count=20 elapsed_ms=300"))
        summary.observeCore(line.replace("count=10 elapsed_ms=400", "count=2 elapsed_ms=200")) // new process
        summary.observeCore(line)
        summary.observeCore(line.replace("count=10", "count=1000000"))
        val text = summary.coreLines().joinToString("\n")
        assertTrue(text.contains("snapshots=4 max_observed_count=20 max_observed_setup_ms=400"))
        assertTrue(text.contains("Probe evidence unavailable: unknown"))
        assertTrue(text.contains("Unrecognized structured probe records: 1"))
        assertFalse(text.contains("count=42"))
    }

    @Test fun newPathCodesUseFixedNetworkTypeAndRecoveryBounds() {
        fun code(name: String, detail: Int? = null) =
            entry(D.Source.NETWORK, D.Event.valueOf(name), detail)
        val summary = DiagnosticNetworkSummary(listOf(
            code("NETWORK_PATH_TYPE", 2),
            code("NETWORK_PATH_LOST"),
            code("NETWORK_PATH_RESTORED", 3),
            code("NETWORK_PATH_RESTORED", 999),
            code("NETWORK_VALIDATION_CHANGED", 21),
            code("NETWORK_BLOCKED_CHANGED", 20),
            code("NETWORK_BLOCKED_CHANGED", 99)
        )).journalLines().joinToString("\n")
        assertTrue(summary.contains("observed_losses=1 observed_restorations=2 max_observed_loss_seconds=>=999 invalid_detail=1"))
        assertTrue(summary.contains("cellular=1"))
        assertTrue(summary.contains("cellular(unvalidated=0,validated=1)"))
        assertTrue(summary.contains("cellular(unblocked=1,blocked=0)"))
    }

    @Test fun dnsMaintenanceDoesNotBecomeSuccessfulProbeEvidence() {
        val summary = DiagnosticNetworkSummary(emptyList())
        summary.observeCore("[APP] NETDIAG v1 kind=dns protocol=all phase=reset result=dispatched count=1 elapsed_ms=4")
        summary.observeCore("[APP] NETDIAG v1 kind=dns protocol=all phase=system_update result=returned count=3 elapsed_ms=2")
        summary.observeCore("[APP] NETDIAG v1 kind=dns protocol=vless phase=reset result=dispatched count=1 elapsed_ms=4")
        val text = summary.coreLines().joinToString("\n")
        assertTrue(text.contains("Probe evidence unavailable: unknown"))
        assertTrue(text.contains("not DNS query or connection success"))
        assertTrue(text.contains("phase=system_update result=returned records=1 count=3 max_observed_ms=2"))
        assertTrue(text.contains("Unrecognized structured probe records: 1"))
    }

    @Test fun tunStageCountsDoNotTreatNativeReturnAsVpnReadiness() {
        val tunStage = D.Event.valueOf("TUN_STAGE")
        val summary = DiagnosticNetworkSummary(listOf(
            entry(D.Source.TUN, tunStage, 8), entry(D.Source.TUN, tunStage, 4),
            entry(D.Source.TUN, tunStage, 12), entry(D.Source.TUN, tunStage, 999),
            entry(D.Source.PROXY, tunStage, 8)
        )).journalLines().joinToString("\n")
        assertTrue(summary.contains("attach_returned=1"))
        assertTrue(summary.contains("establish_null=1"))
        assertTrue(summary.contains("cleanup_exception=1"))
        assertTrue(summary.contains("TUN_STAGES: unknown=1"))
        assertTrue(summary.contains("ready_events=0"))
        assertTrue(summary.contains("attach returned is not profile readiness"))
    }

    @Test fun rustNativeAttachStagesRemainSeparateFromServiceReady() {
        val summary = DiagnosticNetworkSummary(listOf(
            entry(D.Source.TUN, D.Event.TUN_STAGE, 23),
            entry(D.Source.TUN, D.Event.TUN_STAGE, 24),
            entry(D.Source.TUN, D.Event.TUN_STAGE, 26),
            entry(D.Source.TUN, D.Event.TUN_STAGE, 28)
        )).journalLines().joinToString("\n")
        assertTrue(summary.contains("rust_dup_call=1"))
        assertTrue(summary.contains("rust_jni_attach_nonzero=1"))
        assertTrue(summary.contains("rust_jni_attach_zero=0"))
        assertTrue(summary.contains("ready_events=0"))
        assertTrue(summary.contains("TUN_STAGES: unknown=0"))
    }

    @Test fun bufferLossIsCoverageNotAProtocolFailureAndInvalidFieldsAreRejected() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val row = "[APP] NETDIAG v1 kind=buffer protocol=all phase=queue result=dropped count=12 elapsed_ms=0"
        summary.observeCore(row)
        summary.observeCore(row.replace("count=12", "count=3"))
        summary.observeCore(row.replace("protocol=all", "protocol=anytls"))
        summary.observeCore(row.replace("elapsed_ms=0", "elapsed_ms=1"))
        val text = summary.coreLines().joinToString("\n")
        assertTrue(text.contains("drop_markers=2 dropped_reported_sum=15"))
        assertTrue(text.contains("coverage indicator, not network failures"))
        assertTrue(text.contains("Probe evidence unavailable: unknown"))
        assertTrue(text.contains("Transport evidence unavailable: unknown"))
        assertTrue(text.contains("Unrecognized structured probe records: 2"))
    }

    @Test fun latestSnapshotUsesOriginalTimeRatherThanArrivalOrHistoricMax() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val prefix = "[APP] NETDIAG v1 kind=transport protocol=anytls phase=tcp_setup result=refused "
        summary.observeCore(prefix + "count=126 elapsed_ms=20", 2000, "capture-b")
        summary.observeCore(prefix + "count=2 elapsed_ms=7", 1000, "capture-a")
        summary.observeCore(prefix + "count=3 elapsed_ms=6", 3000, "capture-c") // restarted/cleared
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("max_observed_count=126 max_observed_setup_ms=20 latest_epoch_ms=3000 latest_count=3 latest_elapsed_ms=6"))
        summary.observeCore(prefix + "count=4 elapsed_ms=8", 3000, "capture-d")
        assertTrue(summary.coreLines().joinToString("\n").contains("latest_epoch_ms=3000 latest_count=unknown latest_elapsed_ms=unknown"))
    }

    @Test fun exactCrossFileReplayCandidatesPreserveSameFileMultiplicityAndDifferentTimes() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val row = "[APP] NETDIAG v1 kind=direct protocol=vless phase=probe result=ok count=3 elapsed_ms=10"
        summary.observeCore(row, 1000, "capture-a")
        summary.observeCore(row, 1000, "capture-a")
        summary.observeCore(row, 1000, "capture-b")
        summary.observeCore(row, 1001, "capture-b")
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("records=3 count=9 max_batch_ms=10 latest_epoch_ms=1001 latest_count=3"))
        assertTrue(report.contains("exact_cross_file_candidates_excluded=1 tracking_limited=false"))
    }

    @Test fun missingEvidenceIsNotAHealthyNetworkClaim() {
        val summary = DiagnosticNetworkSummary(emptyList())
        assertTrue(summary.journalLines().joinToString("\n").contains("zero does not establish absence"))
        assertTrue(summary.coreLines().joinToString("\n").contains("Probe evidence unavailable: unknown"))
    }

    @Test fun websiteAttemptReceiptsRemainDistinctFromBatchResultsAndStrictlyValidated() {
        val summary = DiagnosticNetworkSummary(emptyList())
        fun row(phase: String, result: String, protocol: String = "vless", count: Int = 1) =
            "[APP] NETDIAG v1 kind=health protocol=$protocol phase=$phase result=$result count=$count elapsed_ms=500"
        summary.observeCore("[APP] NETDIAG v1 kind=direct protocol=vless phase=probe result=ok count=3 elapsed_ms=20")
        summary.observeCore(row("website", "failed", count = 3))
        summary.observeCore(row("website_dial", "certificate"), 1000, "capture-a")
        summary.observeCore(row("website_dial", "certificate"), 1000, "capture-b") // replay
        summary.observeCore(row("website_request", "timeout"), 1001, "capture-a")
        summary.observeCore(row("website_response", "status_mismatch"), 1002, "capture-a")
        summary.observeCore(row("website_response", "ok", "hy2"), 1003, "capture-a")
        summary.observeCore(row("website_dial", "ok")) // not a terminal result
        summary.observeCore(row("website_prepare", "status_mismatch")) // status requires response
        summary.observeCore(row("website_response", "ok", "all")) // no concrete protocol
        summary.observeCore(row("website_request", "timeout", count = 2))
        summary.observeCore(row("website_request", "fixture-secret"))
        summary.observeCore(row("website_dial", "timeout") + " host=fixture-secret")
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("# PROTOCOL vless: direct_retained(ok=3,other=0) website_history_retained(ok=0,other=3) website_attempt_retained(ok=0,other=3) wrapped_static_latest=unknown"))
        assertTrue(report.contains("# PROTOCOL hy2: direct_retained(unknown) website_history_retained(unknown) website_attempt_retained(ok=1,other=0)"))
        assertTrue(report.contains("phase=website_dial result=certificate attempts=1 max_attempt_ms=500"))
        assertTrue(report.contains("phase=website_request result=timeout attempts=1"))
        assertTrue(report.contains("phase=website_response result=status_mismatch attempts=1"))
        assertFalse(report.contains("phase=website_dial result=ok"))
        assertTrue(report.contains("Unrecognized structured probe records: 6"))
        assertTrue(report.contains("exact_cross_file_candidates_excluded=1"))
        assertFalse(report.contains("fixture-secret"))
    }

    @Test fun typedWebsiteFailuresRetainOnlyFixedLabels() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val causes = listOf("dns", "dns_no_address", "dns_timeout", "ip_policy", "quic_reset", "quic_transport", "tls_alert")
        val prefix = "[APP] NETDIAG v1 kind=health protocol=hy2 phase=website_dial result="
        for (cause in causes) summary.observeCore(prefix + cause + " count=1 elapsed_ms=0")
        summary.observeCore(prefix + "dns_secret count=1 elapsed_ms=0")
        val report = summary.coreLines().joinToString("\n")
        for (cause in causes) assertTrue(report.contains("phase=website_dial result=$cause attempts=1"))
        assertFalse(report.contains("dns_secret"))
        assertTrue(report.contains("Unrecognized structured probe records: 1"))
    }

    @Test fun transportStagesAndCertificateCoverageRemainSeparate() {
        val summary = DiagnosticNetworkSummary(emptyList())
        for ((protocol, phases) in mapOf(
            "anytls" to listOf("connect", "tls", "reuse", "reopen"),
            "vless" to listOf("connect", "reality", "stream"),
            "hy2" to listOf("quic_wait", "quic_dial", "hy_open")
        )) for (phase in phases) {
            summary.observeCore("[APP] NETDIAG v1 kind=transport protocol=$protocol phase=$phase result=timeout count=1 elapsed_ms=50")
        }
        summary.observeCore("[APP] NETDIAG v1 kind=transport protocol=hy2 phase=coverage result=skip_verify count=11 elapsed_ms=0")
        summary.observeCore("[APP] NETDIAG v1 kind=transport protocol=vless phase=reality result=reality_auth count=1 elapsed_ms=70")
        summary.observeCore(receipt("health", "website_dial", "reality_auth", "1122334455667788", "1122334455667799"), 1000)
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("protocol=vless phase=reality result=timeout"))
        assertTrue(report.contains("protocol=vless phase=reality result=reality_auth"))
        assertTrue(report.contains("protocol=vless phase=website_dial result=reality_auth attempts=1"))
        assertTrue(report.contains("protocol=anytls phase=reuse result=timeout"))
        assertTrue(report.contains("protocol=hy2 phase=quic_wait result=timeout"))
        assertTrue(report.contains("phase=coverage result=skip_verify observations=1"))
        assertTrue(report.contains("Unrecognized structured probe records: 0"))
    }

    @Test fun wrapperGaugeReportsLatestIncludingZeroRatherThanHistoricalMaximum() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val prefix = "[APP] NETDIAG v1 kind=transport protocol=vless phase=coverage result=wrapped_static "
        summary.observeCore(prefix + "count=5 elapsed_ms=0", 2000, "capture-a")
        summary.observeCore(prefix + "count=8 elapsed_ms=0", 1000, "capture-b")
        summary.observeCore(prefix + "count=0 elapsed_ms=0", 3000, "capture-a")
        summary.observeCore(prefix + "count=9 elapsed_ms=1", 4000, "capture-a") // invalid gauge
        summary.observeCore("[APP] NETDIAG v1 kind=transport protocol=vless phase=tcp_setup result=ok count=7 elapsed_ms=10", 3100)
        summary.observeCore("[APP] NETDIAG v1 kind=transport protocol=vless phase=tcp_setup result=tls_alert count=2 elapsed_ms=15", 3100)
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("wrapped_static_latest=0"))
        assertTrue(report.contains("phase=coverage result=wrapped_static observations=3 latest_epoch_ms=3000 latest_count=0 latest_elapsed_ms=0"))
        assertFalse(report.contains("phase=coverage result=wrapped_static snapshots="))
        assertTrue(report.contains("result=ok snapshots=1 max_observed_count=7"))
        assertTrue(report.contains("result=tls_alert snapshots=1 max_observed_count=2"))
        assertTrue(report.contains("Unrecognized structured probe records: 1"))
        summary.observeCore(prefix + "count=1 elapsed_ms=0", 3000, "capture-b")
        assertTrue(summary.coreLines().joinToString("\n").contains("phase=coverage result=wrapped_static observations=4 latest_epoch_ms=3000 latest_count=unknown"))
    }

    @Test fun initialObservedPathStateIsNotTransitionOrReachabilityClaim() {
        fun code(name: String, detail: Int? = null) = entry(D.Source.NETWORK, D.Event.valueOf(name), detail)
        val report = DiagnosticNetworkSummary(listOf(
            code("NETWORK_OBSERVE_REGISTRATION", 0), code("NETWORK_OBSERVE_REGISTRATION", 1),
            code("NETWORK_PATH_OBSERVED", 0), code("NETWORK_PATH_OBSERVED", 1),
            code("NETWORK_PATH_VALIDATION_STATE", 20), code("NETWORK_PATH_VALIDATION_STATE", 22),
            code("NETWORK_PATH_BLOCKED_STATE", 21), code("NETWORK_PATH_BLOCKED_STATE", 23)
        )).journalLines().joinToString("\n")
        assertTrue(report.contains("registration_failed=1 registered=1 invalid_detail=0"))
        assertTrue(report.contains("absent=1 present=1 invalid_detail=0 (initial absence is not path loss)"))
        assertTrue(report.contains("cellular(unknown=1,unvalidated=0,validated=1)"))
        assertTrue(report.contains("cellular(unknown=0,unblocked=1,blocked=0)"))
        assertTrue(report.contains("wifi(no_observation)"))
        assertTrue(report.contains("observed_losses=0 observed_restorations=0"))
        assertTrue(report.contains("cellular(unvalidated=0,validated=0)")) // transition count unchanged
        assertTrue(report.contains("invalid_detail=1"))
    }

    @Test fun callbackDropsAreSeparateFromNativeBufferDrops() {
        val summary = DiagnosticNetworkSummary(emptyList())
        summary.observeCore("[APP] NETDIAG v1 kind=buffer protocol=all phase=queue result=dropped count=10 elapsed_ms=0")
        summary.observeCore("[APP] NETDIAG v1 kind=buffer protocol=all phase=callback result=dropped count=2 elapsed_ms=0", 1000, "capture-a")
        summary.observeCore("[APP] NETDIAG v1 kind=buffer protocol=all phase=callback result=dropped count=2 elapsed_ms=0", 1000, "capture-b")
        summary.observeCore("[APP] NETDIAG v1 kind=buffer protocol=all phase=callback result=dropped count=3 elapsed_ms=1")
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("NETDIAG_BUFFER: drop_markers=1 dropped_reported_sum=10"))
        assertTrue(report.contains("NETDIAG_CALLBACK: drop_markers=1 dropped_reported_sum=2"))
        assertTrue(report.contains("Unrecognized structured probe records: 1"))
    }

    private fun receipt(kind: String, phase: String, result: String, node: String, batch: String, elapsed: Int = 500) =
        "[APP] NETDIAG v2 kind=$kind protocol=vless phase=$phase result=$result count=1 elapsed_ms=$elapsed node=$node batch=$batch"

    @Test fun nodeStabilitySeparatesLatestScopedWebsiteChecksFromDirectAndReplay() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val node = "1122334455667788"
        fun batch(i: Int) = i.toString(16).padStart(16, '0')
        val timeout = receipt("health", "website_dial", "timeout", node, batch(3))
        summary.observeCore(timeout, 3000, "a")
        summary.observeCore(timeout, 3000, "b")
        summary.observeCore(receipt("health", "website_response", "ok", node, batch(1), 100), 1000)
        summary.observeCore(receipt("health", "website_response", "ok", node, batch(2), 300), 2000)
        summary.observeCore(receipt("direct", "probe", "ok", node, batch(4)), 4000)
        summary.observeCore(receipt("health", "website_request", "canceled", node, batch(5)), 5000)
        summary.observeCore(receipt("health", "website_response", "ok", node, batch(0)), 6000)
        val line = summary.coreLines().single { it.startsWith("# NODE_STABILITY ") }
        assertTrue(line.contains("samples=3 ok=2 success_pct=66 median_ok_ms=200 recent_failures=1"))
    }

    @Test fun nodeStabilityWindowExcludesOlderSuccessesAndAmbiguousTimes() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val node = "1122334455667788"
        for (i in 1..13) {
            val ok = i == 1 || i > 11
            val message = receipt("health", if (ok) "website_response" else "website_dial",
                if (ok) "ok" else "timeout", node, i.toString(16).padStart(16, '0'))
            summary.observeCore(message, i.coerceAtMost(12).toLong())
        }
        val line = summary.coreLines().single { it.startsWith("# NODE_STABILITY ") }
        assertTrue(line.contains("samples=10 ok=0 success_pct=0 median_ok_ms=unknown recent_failures=10"))
    }

    @Test fun perNodeReceiptsSeparateNodeBatchAndDirectFromWebsiteWithoutDoubleCounting() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val a = "0123456789abcdef"
        val b = "1234567890abcdef"
        val batch1 = "1111111111111111"
        val batch2 = "2222222222222222"
        val direct = receipt("direct", "probe", "ok", a, batch1, 20)
        val failed = receipt("health", "website_dial", "dns", a, batch1)
        summary.observeCore("[APP] NETDIAG v1 kind=direct protocol=vless phase=probe result=ok count=1 elapsed_ms=20")
        summary.observeCore(direct, 1000, "capture-a")
        summary.observeCore(direct, 1000, "capture-b") // exact replay
        summary.observeCore(failed, 1001, "capture-a")
        summary.observeCore(failed, 1001, "capture-b") // exact replay
        summary.observeCore(failed.replace("node=$a", "node=$b"), 1001, "capture-b") // distinct node at same time
        summary.observeCore(failed.replace("batch=$batch1", "batch=$batch2"), 1001, "capture-b") // distinct batch
        summary.observeCore(receipt("health", "website_response", "ok", a, batch1), 1002, "capture-a")
        summary.observeCore(receipt("health", "website_request", "tls_alert", a, "0000000000000000"), 1003, "capture-a")
        summary.observeCore("[APP] NETDIAG v1 kind=health protocol=vless phase=website_response result=ok count=1 elapsed_ms=5", 1004)
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("direct_retained(ok=1,other=0) website_history_retained(unknown) website_attempt_retained(ok=2,other=4)"))
        assertTrue(report.contains("phase=website_dial result=dns attempts=3"))
        assertTrue(report.contains("phase=website_request result=tls_alert attempts=1"))
        assertTrue(report.contains("kind=direct protocol=vless node=$a batch=$batch1 attempts=1 ok=1 other=0"))
        assertTrue(report.contains("kind=health protocol=vless node=$a batch=$batch1 attempts=2 ok=1 other=1 latest_epoch_ms=1002 latest_phase=website_response latest_result=ok"))
        assertTrue(report.contains("kind=health protocol=vless node=$a batch=$batch2 attempts=1 ok=0 other=1"))
        assertTrue(report.contains("kind=health protocol=vless node=$b batch=$batch1 attempts=1 ok=0 other=1"))
        assertTrue(report.contains("kind=health protocol=vless node=$a batch=unscoped attempts=1 ok=0 other=1"))
        assertTrue(report.contains("exact_cross_file_candidates_excluded=2"))
        assertTrue(report.contains("tracked_groups=5 omitted_receipts=0 tracking_limited=false"))
        assertTrue(report.contains("Unrecognized structured probe records: 0"))
    }

    @Test fun v2ReceiptRejectsMalformedAndUnscopedDirectRowsWithoutRetainingFields() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val row = receipt("direct", "dns", "error", "1122334455667788", "1111111111111111")
        val invalid = listOf(
            row.replace("1122334455667788", "fixture-secret"),
            row.replace("1122334455667788", "0000000000000000"),
            row.replace("1111111111111111", "0000000000000000"),
            row.replace("1111111111111111", "FFFFFFFFFFFFFFFF"),
            row.replace("count=1", "count=2"),
            row.replace("elapsed_ms=500", "elapsed_ms=1000000"),
            row.replace("phase=dns result=error", "phase=batch result=complete"),
            row.replace("phase=dns result=error", "phase=probe result=error"),
            row.substringBefore(" batch="),
            row + " host=fixture-secret",
            row.replace("protocol=vless", "protocol=all"),
            receipt("health", "website_response", "tls_alert", "1122334455667788", "1111111111111111"),
            receipt("health", "website", "ok", "1122334455667788", "1111111111111111")
        )
        invalid.forEach { summary.observeCore(it) }
        val report = summary.coreLines().joinToString("\n")
        assertTrue(report.contains("Unrecognized structured probe records: ${invalid.size}"))
        assertTrue(report.contains("Per-node evidence unavailable: unknown"))
        assertFalse(report.contains("fixture-secret"))
    }

    @Test fun perNodeLatestUsesOriginalTimestampAndConflictsAreUnknown() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val node = "1122334455667788"
        val batch = "1111111111111111"
        summary.observeCore(receipt("health", "website_dial", "eof", node, batch), 4000)
        summary.observeCore(receipt("health", "website_response", "ok", node, batch), 1000)
        summary.observeCore(receipt("health", "website_request", "timeout", node, batch), null)
        assertTrue(summary.coreLines().joinToString("\n").contains("latest_epoch_ms=4000 latest_phase=website_dial latest_result=eof"))
        summary.observeCore(receipt("health", "website_request", "tls_alert", node, batch), 4000)
        assertTrue(summary.coreLines().joinToString("\n").contains("latest_epoch_ms=4000 latest_phase=unknown latest_result=unknown latest_elapsed_ms=unknown"))
    }

    @Test fun boundedPerNodeSummaryReportsOmissionsButHealthAggregatesRemainComplete() {
        val summary = DiagnosticNetworkSummary(emptyList())
        val batch = "9999999999999999"
        repeat(257) { i ->
            val node = (i + 1).toString(16).padStart(16, '0')
            summary.observeCore(receipt("health", "website_response", "ok", node, batch), i.toLong())
        }
        summary.observeCore(receipt("health", "website_response", "ok", "0000000000000001", batch), 300L)
        val report = summary.coreLines()
        assertEquals(256, report.count { it.startsWith("# NETDIAG_NODE ") })
        assertTrue(report.any { it.contains("tracked_groups=256 omitted_receipts=1 tracking_limited=true") })
        assertTrue(report.any { it.contains("phase=website_response result=ok attempts=258") })
        assertTrue(report.any { it.contains("node=0000000000000001 batch=$batch attempts=2 ok=2 other=0") })
    }

}
