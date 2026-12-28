package com.github.kr328.clash.log

import com.github.kr328.clash.common.log.DiagnosticJournal as D

/**
 * Summarizes retained records, not the entire runtime or the reason a remote
 * network is unavailable. Never retains core messages or arbitrary fields.
 */
internal class DiagnosticNetworkSummary(journal: List<D.Entry>) {
    private val path = LongArray(3)
    private val pathTypes = LongArray(4)
    private var pathLost = 0L
    private var pathRestored = 0L
    private var observedRecoverySeconds: Int? = null
    private val validations = Array(4) { LongArray(2) }
    private val blocks = Array(4) { LongArray(2) }
    private var unclassifiedPathEvents = 0L
    private var dnsChanges = 0L
    private var serviceStarts = 0L
    private var serviceStops = 0L
    private var serviceReady = 0L
    private var serviceFailed = 0L
    private val tunStages = LongArray(23)
    private var profileFailures = 0L
    private var subscriptionFailures = 0L
    private var updateFailures = 0L
    private val updateTransport = LongArray(6)
    private var captureStarted = 0L
    private var captureStopped = 0L
    private var captureFailed = 0L
    private var overflow = 0L
    private var dropped = 0L

    init {
        journal.forEach { entry ->
            when (entry.event) {
                D.Event.NETWORK_PATH_CHANGED -> if (entry.source == D.Source.NETWORK) {
                    val index = when (entry.detail) { 0 -> 0; 1 -> 1; else -> 2 }
                    path[index]++
                }
                D.Event.DNS_CHANGED -> if (entry.source == D.Source.NETWORK) dnsChanges++
                D.Event.START_REQUEST -> if (entry.source in serviceSources) serviceStarts++
                D.Event.STOP_REQUEST -> if (entry.source in serviceSources) serviceStops++
                D.Event.SERVICE_READY -> if (entry.source in serviceSources) serviceReady++
                D.Event.SERVICE_FAILED -> if (entry.source in serviceSources) serviceFailed++
                D.Event.PROFILE_FAILED -> if (entry.source == D.Source.PROFILE) profileFailures++
                D.Event.SUBSCRIPTION_FAILED -> if (entry.source == D.Source.SUBSCRIPTION) subscriptionFailures++
                D.Event.UPDATE_CHECK_FAILED -> if (entry.source == D.Source.UPDATE) updateFailures++
                D.Event.UPDATE_TRANSPORT_FAILURE -> if (entry.source == D.Source.UPDATE) {
                    updateTransport[entry.detail?.takeIf { it in 1..5 } ?: 0]++
                }
                D.Event.CAPTURE_STARTED -> if (entry.source == D.Source.CORE) captureStarted++
                D.Event.CAPTURE_STOPPED -> if (entry.source == D.Source.CORE) captureStopped++
                D.Event.CAPTURE_FAILED -> if (entry.source == D.Source.CORE) captureFailed++
                D.Event.QUEUE_OVERFLOW -> if (entry.source == D.Source.APP) {
                    overflow++
                    dropped += entry.detail?.takeIf { it in 1..999 } ?: 0
                }
                else -> observeExtension(entry)
            }
            Unit
        }
    }

    // These fixed names are additive journal codes; unknown future codes
    // remain unclassified rather than being assigned a transport category.
    private fun observeExtension(entry: D.Entry) {
        if (entry.source == D.Source.TUN && entry.event.name == "TUN_STAGE") {
            tunStages[entry.detail?.takeIf { it in 1..22 } ?: 0]++
            return
        }
        if (entry.source != D.Source.NETWORK) return
        val detail = entry.detail
        when (entry.event.name) {
            "NETWORK_PATH_TYPE" -> {
                if (detail != null && detail in 0..3) pathTypes[detail]++ else unclassifiedPathEvents++
            }
            "NETWORK_PATH_LOST" -> pathLost++
            "NETWORK_PATH_RESTORED" -> {
                pathRestored++
                if (detail != null && detail in 0..999) {
                    observedRecoverySeconds = maxOf(observedRecoverySeconds ?: 0, detail)
                } else unclassifiedPathEvents++
            }
            "NETWORK_VALIDATION_CHANGED", "NETWORK_BLOCKED_CHANGED" -> {
                val type = detail?.div(10)
                val state = detail?.rem(10)
                if (type != null && type in 0..3 && state != null && state in 0..1) {
                    val counts = if (entry.event.name == "NETWORK_VALIDATION_CHANGED") validations else blocks
                    counts[type][state]++
                } else unclassifiedPathEvents++
            }
        }
    }

    private data class ProbeKey(val kind: String, val protocol: String, val phase: String, val result: String)
    private class Observation(var records: Long = 0, var count: Long = 0, var maxBatchMs: Int = 0) {
        var latestTime: Long? = null
        var latestCount: Int? = null
        var latestElapsed: Int? = null

        fun latest(time: Long?, value: Int, elapsed: Int) {
            if (time == null || time < 0) return
            val previous = latestTime
            if (previous == null || time > previous) {
                latestTime = time
                latestCount = value
                latestElapsed = elapsed
            } else if (time == previous && (latestCount != value || latestElapsed != elapsed)) {
                // Simultaneous conflicting snapshots have no reliable order.
                latestCount = null
                latestElapsed = null
            }
        }

        fun latestText() = "latest_epoch_ms=${latestTime ?: "unknown"} latest_count=${latestCount ?: "unknown"} latest_elapsed_ms=${latestElapsed ?: "unknown"}"
    }

    private data class Fingerprint(val key: ProbeKey, val time: Long, val count: Int, val elapsed: Int)
    private class ReplayMultiplicity {
        val occurrences = LinkedHashMap<String, Int>()
        var max = 0
    }
    private val replay = HashMap<Fingerprint, ReplayMultiplicity>()
    private var replayCandidates = 0L
    private var replayTrackingLimited = false

    private fun isReplayCandidate(key: ProbeKey, time: Long?, count: Int, elapsed: Int, capture: String?): Boolean {
        if (time == null || time < 0 || capture == null) return false
        val fingerprint = Fingerprint(key, time, count, elapsed)
        val existing = replay[fingerprint]
        if (existing == null && replay.size >= MAX_FINGERPRINTS) {
            replayTrackingLimited = true
            return false
        }
        val occurrence = existing ?: ReplayMultiplicity().also { replay[fingerprint] = it }
        // Keep multiplicity within each capture. With no stable batch ID,
        // identical same-millisecond records across files can be ambiguous;
        // retain raw rows and explicitly label these exact-match candidates.
        if (capture !in occurrence.occurrences && occurrence.occurrences.size >= MAX_FILES_PER_FINGERPRINT) {
            replayTrackingLimited = true
            return false
        }
        val times = (occurrence.occurrences[capture] ?: 0) + 1
        occurrence.occurrences[capture] = times
        if (times <= occurrence.max) {
            replayCandidates++
            return true
        }
        occurrence.max = times
        return false
    }
    private val probes = LinkedHashMap<ProbeKey, Observation>()
    private val transport = LinkedHashMap<ProbeKey, Observation>()
    private val maintenance = LinkedHashMap<ProbeKey, Observation>()
    private var unknownProbeRecords = 0L
    private var bufferDropMarkers = 0L
    private var bufferDroppedReported = 0L

    /** Called only on the already-authorized export stream; no new capture or file read. */
    fun observeCore(message: String, time: Long? = null, capture: String? = null) {
        if (!message.startsWith("[APP] NETDIAG ")) return
        val match = if (message.length <= 256) probeFormat.matchEntire(message) else null
        val parsed = match?.destructured
        if (parsed == null) {
            unknownProbeRecords++
            return
        }
        val (kind, protocol, phase, result, countText, elapsedText) = parsed
        val count = countText.toIntOrNull()?.takeIf { it in 0..999999 }
        val elapsed = elapsedText.toIntOrNull()?.takeIf { it in 0..999999 }
        val allowed = when (kind) {
            "direct" -> directResults[phase]
            "health" -> healthResults[phase]
            "transport" -> transportResults[phase]
            "dns" -> dnsResults[phase]
            "buffer" -> bufferResults[phase]
            else -> null
        }
        if (count == null || elapsed == null || protocol !in protocols || allowed == null || result !in allowed) {
            unknownProbeRecords++
            return
        }
        val key = ProbeKey(kind, protocol, phase, result)
        if (kind == "buffer") {
            if (protocol == "all" && elapsed == 0 && count > 0) {
                if (isReplayCandidate(key, time, count, elapsed, capture)) return
                bufferDropMarkers++
                bufferDroppedReported += count.toLong()
            } else unknownProbeRecords++
            return
        }
        if (kind == "dns" && protocol != "all") {
            unknownProbeRecords++
            return
        }
        if (kind == "transport") {
            if (protocol !in transportProtocols || count > 999999 || elapsed > 999999) {
                unknownProbeRecords++
                return
            }
            // Transport rows are process-lifetime snapshots, not deltas.
            // A capture may replay a row or combine runs from different process
            // generations; maximum observed value is safe, summation isn't.
            if (isReplayCandidate(key, time, count, elapsed, capture)) return
            val observation = transport.getOrPut(key) { Observation() }
            observation.records++
            observation.count = maxOf(observation.count, count.toLong())
            observation.maxBatchMs = maxOf(observation.maxBatchMs, elapsed)
            observation.latest(time, count, elapsed)
        } else {
            if (isReplayCandidate(key, time, count, elapsed, capture)) return
            val target = if (kind == "dns") maintenance else probes
            val observation = target.getOrPut(key) { Observation() }
            observation.records++
            observation.count += count.toLong()
            observation.maxBatchMs = maxOf(observation.maxBatchMs, elapsed)
            observation.latest(time, count, elapsed)
        }
    }

    fun journalLines(): List<String> = listOf(
        "# Network diagnostic summary / 网络诊断摘要 (retained event counts; zero does not establish absence of failure)",
        "# NETWORK_PATH: selected_or_restored=${path[1]} unavailable=${path[0]} unknown=${path[2]}",
        "# NETWORK_LINK: observed_losses=$pathLost observed_restorations=$pathRestored max_observed_loss_seconds=${observedRecoverySeconds?.let { if (it == 999) ">=999" else it.toString() } ?: "unknown"} invalid_detail=$unclassifiedPathEvents (not proof of Internet recovery)",
        "# NETWORK_TYPES: unknown=${pathTypes[0]} wifi=${pathTypes[1]} cellular=${pathTypes[2]} ethernet=${pathTypes[3]} (radio subtype not inferred)",
        "# NETWORK_VALIDATION: ${networkStateText(validations, "unvalidated", "validated")}",
        "# NETWORK_BLOCKED: ${networkStateText(blocks, "unblocked", "blocked")}",
        "# DNS_CHANGED: notifications=$dnsChanges (not resolver failures)",
        "# SERVICE: start_requests=$serviceStarts stop_requests=$serviceStops ready_events=$serviceReady failed_events=$serviceFailed",
        "# TUN_STAGES: ${tunLabels.mapIndexed { index, label -> "$label=${tunStages[index]}" }.joinToString(" ")} (attach returned is not profile readiness; cleanup returned is not verified closure)",
        "# PROFILE: failed_events=$profileFailures; SUBSCRIPTION: failed_events=$subscriptionFailures",
        "# UPDATE: check_failed_events=$updateFailures transport_timeout=${updateTransport[1]} dns=${updateTransport[2]} connect=${updateTransport[3]} tls=${updateTransport[4]} io=${updateTransport[5]} unknown=${updateTransport[0]} (update API only)",
        "# CORE_CAPTURE: started=$captureStarted stopped=$captureStopped failed=$captureFailed",
        "# JOURNAL_OVERFLOW: markers=$overflow reported_dropped_at_least=$dropped (zero does not guarantee complete history)",
        "# Core structured summaries cover retained records only. No network actions were performed during export."
    )

    private fun networkStateText(values: Array<LongArray>, off: String, on: String) =
        listOf("unknown", "wifi", "cellular", "ethernet").mapIndexed { index, name ->
            "$name($off=${values[index][0]},$on=${values[index][1]})"
        }.joinToString(" ")

    fun coreLines(): List<String> {
        val lines = mutableListOf(
            "# Core structured probe summary / 节点测速摘要 (retained NETDIAG v1 records only; not total runtime)",
            "# Probe count sums and maximum batch elapsed time are not per-node failure rates or protocol handshake latency. Latest values are per category, not necessarily from the same batch.",
            "# In-memory core records may be lost after process restart unless captured and retained on disk; zero is not an availability claim."
        )
        if (probes.isEmpty()) lines.add("# Probe evidence unavailable: unknown (no recognized structured probe records)")
        probes.entries.sortedWith(compareBy({ it.key.kind }, { it.key.protocol }, { it.key.phase }, { it.key.result }))
            .forEach { (key, value) ->
                lines.add("# NETDIAG kind=${key.kind} protocol=${key.protocol} phase=${key.phase} result=${key.result} records=${value.records} count=${value.count} max_batch_ms=${value.maxBatchMs} ${value.latestText()}")
            }
        lines.add("# Core structured maintenance operations / 网络维护摘要 (not DNS query or connection success)")
        if (maintenance.isEmpty()) lines.add("# Maintenance evidence unavailable: unknown (no recognized structured record)")
        maintenance.entries.sortedWith(compareBy({ it.key.kind }, { it.key.phase }, { it.key.result }))
            .forEach { (key, value) ->
                lines.add("# NETDIAG kind=${key.kind} protocol=${key.protocol} phase=${key.phase} result=${key.result} records=${value.records} count=${value.count} max_observed_ms=${value.maxBatchMs} ${value.latestText()}")
            }
        lines.add("# Core structured transport snapshots / 连接诊断摘要 (cumulative counters since process start or clear; not summed)")
        if (transport.isEmpty()) lines.add("# Transport evidence unavailable: unknown (no recognized structured snapshot)")
        transport.entries.sortedWith(compareBy({ it.key.protocol }, { it.key.phase }, { it.key.result }))
            .forEach { (key, value) ->
                lines.add("# NETDIAG kind=transport protocol=${key.protocol} phase=${key.phase} result=${key.result} snapshots=${value.records} max_observed_count=${value.count} max_observed_setup_ms=${value.maxBatchMs} ${value.latestText()}")
            }
        lines.add("# Transport setup maxima may span different processes; handoff is not application-level reachability. Values capped at 999999.")
        lines.add("# NETDIAG_REPLAY: exact_cross_file_candidates_excluded=$replayCandidates tracking_limited=$replayTrackingLimited (same original timestamp and fixed fields; not a unique batch ID; raw records retained)")
        lines.add("# Latest counts use original timestamps, not capture file order; equal-time conflicting values are unknown. Transport latest is not a delta.")
        lines.add("# NETDIAG_BUFFER: drop_markers=$bufferDropMarkers dropped_reported_sum=$bufferDroppedReported (coverage indicator, not network failures; replay may repeat counts)")
        lines.add("# Native capture replay buffer is bounded; missing or reset records are not evidence of success. Clear-all resets native retained records and transport counters.")
        lines.add("# Unrecognized structured probe records: $unknownProbeRecords (not attributed)")
        lines.add("# Direct probe and website outcomes differ; no structured result alone establishes the remote cause. Unobserved stages remain unknown.")
        return lines
    }

    private companion object {
        const val MAX_FINGERPRINTS = 16384
        const val MAX_FILES_PER_FINGERPRINT = 16
        val tunLabels = listOf(
            "unknown", "runtime_entered", "establish_request", "descriptor_returned", "establish_null",
            "establish_security_exception", "establish_exception", "attach_call", "attach_returned",
            "attach_exception", "cleanup_call", "cleanup_returned", "cleanup_exception", "on_revoke",
            "owner_rejected", "loopback_unavailable", "prepare_no_ui", "prepare_exception",
            "permission_result_not_ok", "foreground_request_returned", "foreground_request_exception",
            "runtime_exception", "stop_broadcast"
        )
        val serviceSources = setOf(D.Source.PROXY, D.Source.TUN)
        val protocols = setOf("anytls", "hy2", "vless", "other", "all")
        val probeFormat = Regex("""\[APP\] NETDIAG v1 kind=([a-z]+) protocol=([a-z0-9]+) phase=([a-z_]+) result=([a-z_]+) count=([0-9]{1,10}) elapsed_ms=([0-9]{1,10})""")
        val directResults = mapOf(
            "batch" to setOf("complete", "busy", "recent", "unavailable_or_changed", "unknown", "candidates", "eligible", "planned", "attempted", "discarded", "timeout", "canceled"),
            "probe" to setOf("ok", "timeout", "reset", "refused", "unreachable", "canceled", "protection", "unsupported", "error", "no_rtt", "unknown"),
            "dns" to setOf("error", "timeout"),
            "tls" to setOf("error"),
            "tcp" to setOf("error"),
            "quic" to setOf("error")
        )
        val bufferResults = mapOf("queue" to setOf("dropped"))
        val dnsResults = mapOf("system_update" to setOf("returned"), "reset" to setOf("dispatched"))
        val transportProtocols = setOf("anytls", "hy2", "vless")
        val setupResults = setOf("handoff", "reopen_failed", "cancelled", "timeout", "certificate", "dns", "reset", "refused", "unreachable", "closed", "eof", "unknown")
        val transportResults = mapOf("tcp_setup" to setupResults, "udp_setup" to setupResults)
        val healthResults = mapOf(
            "batch" to setOf("complete", "busy", "recent", "unavailable_or_changed", "unknown", "providers"),
            "website" to setOf("ok", "failed", "unknown", "sampled")
        )
    }
}
