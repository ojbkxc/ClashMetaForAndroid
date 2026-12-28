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
}
