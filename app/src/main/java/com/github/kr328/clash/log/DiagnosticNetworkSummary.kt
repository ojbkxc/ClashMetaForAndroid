package com.github.kr328.clash.log

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.ProfileLoadFailure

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
    private val observedValidations = Array(4) { LongArray(3) }
    private val observedBlocks = Array(4) { LongArray(3) }
    private val observerRegistration = LongArray(3)
    private val selectedPathObservation = LongArray(3)
    private var unclassifiedPathEvents = 0L
    private var dnsChanges = 0L
    private var serviceStarts = 0L
    private var serviceStops = 0L
    private var serviceReady = 0L
    private var serviceFailed = 0L
    private val tunStages = LongArray(tunLabels.size)
    private var profileFailures = 0L
    private var unclassifiedProfileFailures = 0L
    private val profileFailureContexts = linkedMapOf<ProfileLoadFailure, Long>()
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
                D.Event.PROFILE_FAILED -> if (entry.source == D.Source.PROFILE) {
                    profileFailures++
                    val context = ProfileLoadFailure.fromDetail(entry.detail)
                    if (context == null) unclassifiedProfileFailures++
                    else profileFailureContexts[context] = (profileFailureContexts[context] ?: 0L) + 1L
                }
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
            tunStages[entry.detail?.takeIf { it in 1 until tunLabels.size } ?: 0]++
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
            "NETWORK_OBSERVE_REGISTRATION", "NETWORK_PATH_OBSERVED" -> {
                val counts = if (entry.event.name == "NETWORK_OBSERVE_REGISTRATION") observerRegistration else selectedPathObservation
                counts[detail?.takeIf { it in 0..1 } ?: 2]++
                if (detail != 0 && detail != 1) unclassifiedPathEvents++
            }
            "NETWORK_PATH_VALIDATION_STATE", "NETWORK_PATH_BLOCKED_STATE" -> {
                val type = detail?.div(10)
                val state = detail?.rem(10)
                if (type != null && type in 0..3 && state != null && state in 0..2) {
                    val counts = if (entry.event.name == "NETWORK_PATH_VALIDATION_STATE") observedValidations else observedBlocks
                    counts[type][state]++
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

    // IDs are process-local random opaque values emitted only by the native
    // diagnostic hook. Including them in the replay key avoids mistaking equal
    // same-millisecond attempts on different nodes/batches for replay.
    private data class NodeBatchKey(val kind: String, val protocol: String, val node: String, val batch: String)
    private data class NodeReceipt(val key: ProbeKey, val nodeBatch: NodeBatchKey, val elapsed: Int)
    private data class Fingerprint(val key: ProbeKey, val time: Long, val count: Int, val elapsed: Int, val nodeBatch: NodeBatchKey?)
    private class ReplayMultiplicity {
        val occurrences = LinkedHashMap<String, Int>()
        var max = 0
    }
    private val replay = HashMap<Fingerprint, ReplayMultiplicity>()
    private var replayCandidates = 0L
    private var replayTrackingLimited = false

    private fun isReplayCandidate(key: ProbeKey, time: Long?, count: Int, elapsed: Int, capture: String?, nodeBatch: NodeBatchKey? = null): Boolean {
        if (time == null || time < 0 || capture == null) return false
        val fingerprint = Fingerprint(key, time, count, elapsed, nodeBatch)
        val existing = replay[fingerprint]
        if (existing == null && replay.size >= MAX_FINGERPRINTS) {
            replayTrackingLimited = true
            return false
        }
        val occurrence = existing ?: ReplayMultiplicity().also { replay[fingerprint] = it }
        // Keep multiplicity within each capture. There is no unique attempt
        // ID, even when a node/batch is known; same-millisecond exact matches
        // across files can be ambiguous. Retain raw rows and label candidates.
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
    private val websiteAttempts = LinkedHashMap<ProbeKey, Observation>()
    private data class WebsiteSample(val time: Long, val ok: Boolean, val elapsed: Int)
    private class NodeBatchObservation {
        var attempts = 0L
        var ok = 0L
        private var latestTime: Long? = null
        private var latestPhase: String? = null
        private var latestResult: String? = null
        private var latestElapsed: Int? = null

        fun record(key: ProbeKey, time: Long?, elapsed: Int) {
            attempts++
            if (key.result == "ok") ok++
            if (time == null || time < 0) return
            val previous = latestTime
            if (previous == null || time > previous) {
                latestTime = time
                latestPhase = key.phase
                latestResult = key.result
                latestElapsed = elapsed
            } else if (time == previous && (latestPhase != key.phase || latestResult != key.result || latestElapsed != elapsed)) {
                // A conflicting equal-time receipt has no reliable order.
                latestPhase = null
                latestResult = null
                latestElapsed = null
            }
        }

        fun websiteSample(): WebsiteSample? {
            if (attempts != 1L || latestResult == null || latestResult == "canceled") return null
            val time = latestTime ?: return null
            val elapsed = latestElapsed ?: return null
            return WebsiteSample(time, latestResult == "ok", elapsed)
        }

        fun latestText() = "latest_epoch_ms=${latestTime ?: "unknown"} latest_phase=${latestPhase ?: "unknown"} latest_result=${latestResult ?: "unknown"} latest_elapsed_ms=${latestElapsed ?: "unknown"}"
    }
    private val nodeBatches = LinkedHashMap<NodeBatchKey, NodeBatchObservation>()
    private var nodeBatchOmitted = 0L
    private val transport = LinkedHashMap<ProbeKey, Observation>()
    private val transportCoverage = LinkedHashMap<ProbeKey, Observation>()
    private val maintenance = LinkedHashMap<ProbeKey, Observation>()
    private var unknownProbeRecords = 0L
    private var bufferDropMarkers = 0L
    private var bufferDroppedReported = 0L
    private var callbackDropMarkers = 0L
    private var callbackDroppedReported = 0L

    /** Called only on the already-authorized export stream; no new capture or file read. */
    fun observeCore(message: String, time: Long? = null, capture: String? = null) {
        if (!message.startsWith("[APP] NETDIAG ")) return
        if (message.startsWith("[APP] NETDIAG v2 ")) {
            observeNodeReceipt(message, time, capture)
            return
        }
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
                if (phase == "callback") {
                    callbackDropMarkers++
                    callbackDroppedReported += count.toLong()
                } else {
                    bufferDropMarkers++
                    bufferDroppedReported += count.toLong()
                }
            } else unknownProbeRecords++
            return
        }
        if (kind == "dns" && protocol != "all") {
            unknownProbeRecords++
            return
        }
        if (kind == "health" && phase in websiteAttemptResults) {
            // A terminal URLTest receipt describes one attempt, independent of
            // later provider/batch history. They can describe the same work;
            // do not add these counters to batch aggregates or infer node rates.
            if (protocol == "all" || count != 1) {
                unknownProbeRecords++
                return
            }
            if (isReplayCandidate(key, time, count, elapsed, capture)) return
            recordWebsiteAttempt(key, time, elapsed)
            return
        }
        if (kind == "transport" && phase == "coverage") {
            // A live gauge can decrease after profile replacement, unlike a
            // cumulative setup counter. Zero is a measured count, not unknown.
            if (protocol !in transportProtocols || elapsed != 0) {
                unknownProbeRecords++
                return
            }
            if (isReplayCandidate(key, time, count, elapsed, capture)) return
            val observation = transportCoverage.getOrPut(key) { Observation() }
            observation.records++
            observation.latest(time, count, elapsed)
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

    private fun recordWebsiteAttempt(key: ProbeKey, time: Long?, elapsed: Int) {
        val observation = websiteAttempts.getOrPut(key) { Observation() }
        observation.records++
        observation.count++
        observation.maxBatchMs = maxOf(observation.maxBatchMs, elapsed)
        observation.latest(time, 1, elapsed)
    }

    private fun observeNodeReceipt(message: String, time: Long?, capture: String?) {
        val receipt = parseNodeReceipt(message)
        if (receipt == null) {
            unknownProbeRecords++
            return
        }
        val (key, nodeBatch, elapsed) = receipt
        if (isReplayCandidate(key, time, 1, elapsed, capture, nodeBatch)) return

        // v2 health supersedes the v1 terminal receipt, never the batch
        // history. v2 direct adds detail only; its aggregate is still v1.
        if (key.kind == "health") recordWebsiteAttempt(key, time, elapsed)
        val known = nodeBatches[nodeBatch]
        if (known == null && nodeBatches.size >= MAX_NODE_BATCHES) {
            nodeBatchOmitted++
            return
        }
        val observation = known ?: NodeBatchObservation().also { nodeBatches[nodeBatch] = it }
        observation.record(key, time, elapsed)
    }

    // Never score endpoint RTT, unscoped attempts, or repeated receipts in
    // one batch. The window is limited to retained, unambiguous website tests.
    private fun stabilityLines(): List<String> {
        if (nodeBatchOmitted != 0L || replayTrackingLimited) return emptyList()
        val groups = nodeBatches.entries.asSequence()
            .filter { it.key.kind == "health" && it.key.batch != UNSCOPED_ID }
            .groupBy { it.key.protocol to it.key.node }
        return groups.mapNotNull { (identity, rows) ->
            val samples = rows.mapNotNull { it.value.websiteSample() }
                .groupBy { it.time }.values.mapNotNull { it.singleOrNull() }
                .sortedByDescending { it.time }.take(10)
            if (samples.size < 2) return@mapNotNull null
            val delays = samples.filter { it.ok }.map { it.elapsed }.sorted()
            val n = delays.size
            val median = if (n == 0) "unknown" else ((delays[(n - 1) / 2] + delays[n / 2]) / 2).toString()
            val failed = samples.takeWhile { !it.ok }.size
            "# NODE_STABILITY protocol=${identity.first} node=${identity.second} samples=${samples.size} ok=$n success_pct=${100 * n / samples.size} median_ok_ms=$median recent_failures=$failed"
        }.sorted()
    }

    fun journalLines(): List<String> = listOf(
        "# Network diagnostic summary / 网络诊断摘要 (retained event counts; zero does not establish absence of failure)",
        "# NETWORK_PATH: selected_or_restored=${path[1]} unavailable=${path[0]} unknown=${path[2]}",
        "# NETWORK_LINK: observed_losses=$pathLost observed_restorations=$pathRestored max_observed_loss_seconds=${observedRecoverySeconds?.let { if (it == 999) ">=999" else it.toString() } ?: "unknown"} invalid_detail=$unclassifiedPathEvents (not proof of Internet recovery)",
        "# NETWORK_TYPES: unknown=${pathTypes[0]} wifi=${pathTypes[1]} cellular=${pathTypes[2]} ethernet=${pathTypes[3]} (radio subtype not inferred)",
        "# NETWORK_VALIDATION: ${networkStateText(validations, "unvalidated", "validated")}",
        "# NETWORK_BLOCKED: ${networkStateText(blocks, "unblocked", "blocked")}",
        "# NETWORK_OBSERVER: registration_failed=${observerRegistration[0]} registered=${observerRegistration[1]} invalid_detail=${observerRegistration[2]} (registered is not an Internet check)",
        "# NETWORK_PATH_OBSERVED: absent=${selectedPathObservation[0]} present=${selectedPathObservation[1]} invalid_detail=${selectedPathObservation[2]} (initial absence is not path loss)",
        "# NETWORK_SELECTED_VALIDATION: ${observedStateText(observedValidations, "unvalidated", "validated")} (initial and changed state observations, separate from transition events)",
        "# NETWORK_SELECTED_BLOCKED: ${observedStateText(observedBlocks, "unblocked", "blocked")} (initial and changed state observations, not evidence of remote interference)",
        "# DNS_CHANGED: notifications=$dnsChanges (not resolver failures)",
        "# SERVICE: start_requests=$serviceStarts stop_requests=$serviceStops ready_events=$serviceReady failed_events=$serviceFailed",
        "# TUN_STAGES: ${tunLabels.mapIndexed { index, label -> "$label=${tunStages[index]}" }.joinToString(" ")} (attach returned is not profile readiness; cleanup returned is not verified closure)",
        "# PROFILE: failed_events=$profileFailures; SUBSCRIPTION: failed_events=$subscriptionFailures",
        profileFailureContextSummary(),
        "# UPDATE: check_failed_events=$updateFailures transport_timeout=${updateTransport[1]} dns=${updateTransport[2]} connect=${updateTransport[3]} tls=${updateTransport[4]} io=${updateTransport[5]} unknown=${updateTransport[0]} (update API only)",
        "# CORE_CAPTURE: started=$captureStarted stopped=$captureStopped failed=$captureFailed",
        "# JOURNAL_OVERFLOW: markers=$overflow reported_dropped_at_least=$dropped (zero does not guarantee complete history)",
        "# Core structured summaries cover retained records only. No network actions were performed during export."
    )

    private fun profileFailureContextSummary(): String {
        val top = profileFailureContexts.entries.sortedWith(
            compareByDescending<Map.Entry<ProfileLoadFailure, Long>> { it.value }
                .thenBy { it.key.detail }).take(12)
        return "# PROFILE_FAILURE_CONTEXT: unknown=" + unclassifiedProfileFailures +
            " omitted_contexts=" + (profileFailureContexts.size - top.size) +
            " " + top.joinToString("; ") { it.key.diagnosticText + " count=" + it.value } +
            " (retained observed boundaries, not parser lines or remote cause)"
    }

    private fun networkStateText(values: Array<LongArray>, off: String, on: String) =
        listOf("unknown", "wifi", "cellular", "ethernet").mapIndexed { index, name ->
            "$name($off=${values[index][0]},$on=${values[index][1]})"
        }.joinToString(" ")

    private fun observedStateText(values: Array<LongArray>, off: String, on: String) =
        listOf("unknown", "wifi", "cellular", "ethernet").mapIndexed { index, name ->
            val counts = values[index]
            if (counts.all { it == 0L }) "$name(no_observation)"
            else "$name(unknown=${counts[0]},$off=${counts[1]},$on=${counts[2]})"
        }.joinToString(" ")

    // Compact interpretation at the top of the export. Counts from separate
    // categories are never paired as a numerator/denominator or compared on
    // the assumption that they refer to one run, node, or time window.
    private fun protocolOverview(protocol: String): String {
        fun totals(rows: Map<ProbeKey, Observation>, filter: (ProbeKey) -> Boolean, ok: (ProbeKey) -> Boolean): String {
            val data = rows.filterKeys { it.protocol == protocol && filter(it) }
            if (data.isEmpty()) return "unknown"
            val passed = data.filterKeys(ok).values.sumOf { it.count }
            val other = data.filterKeys { !ok(it) }.values.sumOf { it.count }
            return "ok=$passed,other=$other"
        }
        val direct = totals(probes, { it.kind == "direct" && it.phase != "batch" }, { it.result == "ok" })
        val website = totals(probes, { it.kind == "health" && it.phase == "website" && it.result != "sampled" }, { it.result == "ok" })
        val attempts = totals(websiteAttempts, { true }, { it.result == "ok" })
        val coverage = transportCoverage[ProbeKey("transport", protocol, "coverage", "wrapped_static")]?.latestCount
        return "# PROTOCOL $protocol: direct_retained($direct) website_history_retained($website) website_attempt_retained($attempts) wrapped_static_latest=${coverage ?: "unknown"}"
    }

    fun coreLines(): List<String> {
        val lines = mutableListOf(
            "# Core structured probe summary / 节点测速摘要 (retained NETDIAG v1/v2 records only; not total runtime)",
            "# Probe count sums and maximum batch elapsed time are not per-node failure rates or protocol handshake latency. Latest values are per category, not necessarily from the same batch.",
            "# In-memory core records may be lost after process restart unless captured and retained on disk; zero is not an availability claim."
        )
        lines.add("# Protocol overview / 协议速览 (independent retained counts; other includes non-success and unknown; no unique-node rate or paired batch)")
        listOf("anytls", "hy2", "vless", "other").forEach { lines.add(protocolOverview(it)) }
        if (probes.isEmpty()) lines.add("# Probe evidence unavailable: unknown (no recognized structured probe records)")
        probes.entries.sortedWith(compareBy({ it.key.kind }, { it.key.protocol }, { it.key.phase }, { it.key.result }))
            .forEach { (key, value) ->
                lines.add("# NETDIAG kind=${key.kind} protocol=${key.protocol} phase=${key.phase} result=${key.result} records=${value.records} count=${value.count} max_batch_ms=${value.maxBatchMs} ${value.latestText()}")
            }
        lines.add("# Existing website-test terminal receipts / 网站测试终点诊断 (one per observed URLTest; not additional probes; elapsed is whole attempt, not phase duration)")
        if (websiteAttempts.isEmpty()) lines.add("# Website attempt stage unavailable: unknown (no recognized terminal receipt)")
        websiteAttempts.entries.sortedWith(compareBy({ it.key.protocol }, { it.key.phase }, { it.key.result }))
            .forEach { (key, value) ->
                lines.add("# NETDIAG kind=health protocol=${key.protocol} phase=${key.phase} result=${key.result} attempts=${value.count} max_attempt_ms=${value.maxBatchMs} ${value.latestText()}")
            }
        lines.add("# Request failure can include destination TLS or HTTP read/write; status mismatch means a response did not satisfy the configured status condition. Neither establishes remote cause.")
        lines.add("# Per-node terminal receipts / 节点分阶段诊断 (opaque adapter IDs; scoped by node, batch, protocol and test kind, retained attempts only)")
        lines.add("# Direct and website rows are independent. Batch=unscoped means there is no known shared test batch; opaque IDs are not node names or stable across processes. Counts are not unique-node rates.")
        if (nodeBatches.isEmpty()) lines.add("# Per-node evidence unavailable: unknown (no recognized v2 receipt)")
        nodeBatches.entries.sortedWith(compareBy({ it.key.protocol }, { it.key.node }, { it.key.kind }, { it.key.batch }))
            .forEach { (key, value) ->
                val batch = if (key.batch == UNSCOPED_ID) "unscoped" else key.batch
                lines.add("# NETDIAG_NODE kind=${key.kind} protocol=${key.protocol} node=${key.node} batch=$batch attempts=${value.attempts} ok=${value.ok} other=${value.attempts - value.ok} ${value.latestText()}")
            }
        lines.add("# NETDIAG_NODE_COVERAGE: tracked_groups=${nodeBatches.size} omitted_receipts=$nodeBatchOmitted tracking_limited=${nodeBatchOmitted > 0} (bounded grouping; raw retained records still exported)")
        val stability = stabilityLines()
        if (stability.isNotEmpty()) {
            lines.add("# 节点稳定性 / Last 2–10 unambiguous scoped website samples per runtime node. Retained observations may span networks. Recent failures are consecutive in this window only.")
            lines.addAll(stability)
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
        lines.add("# Stage counts overlap the outer setup totals. QUIC dial can return before authentication. skip_verify counts explicit static Hy2 and AnyTLS nodes excluding subscription hints.")
        lines.add("# Transport setup maxima may span different processes; handoff or successful adapter return is not application-level reachability (lazy handshakes may occur later). Values capped at 999999.")
        lines.add("# Static wrapper coverage / 静态连接观察覆盖 (latest live gauge only; not number of available nodes)")
        if (transportCoverage.isEmpty()) lines.add("# Static wrapper coverage unavailable: unknown (no recognized gauge)")
        transportCoverage.entries.sortedBy { it.key.protocol }.forEach { (key, value) ->
            lines.add("# NETDIAG kind=transport protocol=${key.protocol} phase=coverage result=${key.result} observations=${value.records} ${value.latestText()}")
        }
        lines.add("# NETDIAG_REPLAY: exact_cross_file_candidates_excluded=$replayCandidates tracking_limited=$replayTrackingLimited (same original timestamp and fixed fields including opaque IDs when present; not a unique attempt ID; raw records retained)")
        lines.add("# Latest counts use original timestamps, not capture file order; equal-time conflicting values are unknown. Transport latest is not a delta.")
        lines.add("# NETDIAG_BUFFER: drop_markers=$bufferDropMarkers dropped_reported_sum=$bufferDroppedReported (coverage indicator, not network failures; replay may repeat counts)")
        lines.add("# NETDIAG_CALLBACK: drop_markers=$callbackDropMarkers dropped_reported_sum=$callbackDroppedReported (raw capture channel overflow; coverage indicator, not network failures)")
        lines.add("# Native capture replay buffer is bounded; missing or reset records are not evidence of success. Clear-all resets native retained records and transport counters.")
        lines.add("# Unrecognized structured probe records: $unknownProbeRecords (not attributed)")
        lines.add("# Direct probe and website outcomes differ; no structured result alone establishes the remote cause. Unobserved stages remain unknown.")
        return lines
    }

    companion object {
        // The export reader uses exactly the same allowlist as the summary.
        // Invalid new structured rows may contain arbitrary text: never copy
        // those fields into a report or the on-screen diagnostic log.
        internal fun isValidNodeReceipt(message: String) = parseNodeReceipt(message) != null

        private fun parseNodeReceipt(message: String): NodeReceipt? {
            if (message.length > 256) return null
            val match = nodeReceiptFormat.matchEntire(message) ?: return null
            val (kind, protocol, phase, result, elapsedText, node, batch) = match.destructured
            val elapsed = elapsedText.toIntOrNull()?.takeIf { it in 0..999999 } ?: return null
            val allowed = when (kind) {
                // Aggregate batch counters remain v1, not per-node evidence.
                "direct" -> when (phase) {
                    "batch" -> null
                    "probe" -> directNodeProbeResults
                    else -> directResults[phase]
                }
                "health" -> websiteAttemptResults[phase]
                else -> null
            }
            if (protocol !in protocols || protocol == "all" || allowed == null || result !in allowed ||
                node == UNSCOPED_ID || (kind == "direct" && batch == UNSCOPED_ID)) return null
            return NodeReceipt(ProbeKey(kind, protocol, phase, result), NodeBatchKey(kind, protocol, node, batch), elapsed)
        }

        const val MAX_FINGERPRINTS = 16384
        const val MAX_FILES_PER_FINGERPRINT = 16
        const val MAX_NODE_BATCHES = 256
        const val UNSCOPED_ID = "0000000000000000"
        val tunLabels = listOf(
            "unknown", "runtime_entered", "establish_request", "descriptor_returned", "establish_null",
            "establish_security_exception", "establish_exception", "attach_call", "attach_returned",
            "attach_exception", "cleanup_call", "cleanup_returned", "cleanup_exception", "on_revoke",
            "owner_rejected", "loopback_unavailable", "prepare_no_ui", "prepare_exception",
            "permission_result_not_ok", "foreground_request_returned", "foreground_request_exception",
            "runtime_exception", "stop_broadcast",
            "rust_dup_call", "rust_dup_returned", "rust_dup_exception",
            "rust_jni_attach_call", "rust_jni_attach_zero", "rust_jni_attach_nonzero", "rust_jni_attach_exception"
        )
        val serviceSources = setOf(D.Source.PROXY, D.Source.TUN)
        val protocols = setOf("anytls", "hy2", "vless", "other", "all")
        val probeFormat = Regex("""\[APP\] NETDIAG v1 kind=([a-z]+) protocol=([a-z0-9]+) phase=([a-z_]+) result=([a-z_]+) count=([0-9]{1,10}) elapsed_ms=([0-9]{1,10})""")
        val nodeReceiptFormat = Regex("""\[APP\] NETDIAG v2 kind=(direct|health) protocol=(anytls|hy2|vless|other) phase=([a-z_]+) result=([a-z_]+) count=1 elapsed_ms=([0-9]{1,6}) node=([0-9a-f]{16}) batch=([0-9a-f]{16})""")
        val directResults = mapOf(
            "batch" to setOf("complete", "busy", "recent", "unavailable_or_changed", "unknown", "candidates", "eligible", "planned", "attempted", "discarded", "timeout", "canceled"),
            "probe" to setOf("ok", "timeout", "reset", "refused", "unreachable", "canceled", "protection", "unsupported", "error", "no_rtt", "unknown"),
            "dns" to setOf("error", "timeout"),
            "tls" to setOf("error"),
            "tcp" to setOf("error"),
            "quic" to setOf("error")
        )
        private val directNodeProbeResults = requireNotNull(directResults["probe"]) - "error"
        val bufferResults = mapOf("queue" to setOf("dropped"), "callback" to setOf("dropped"))
        val dnsResults = mapOf("system_update" to setOf("returned"), "reset" to setOf("dispatched"))
        val transportProtocols = setOf("anytls", "hy2", "vless")
        val setupResults = setOf("handoff", "reopen_failed", "cancelled", "timeout", "certificate", "tls_alert", "reality_auth", "ok", "dns", "reset", "refused", "unreachable", "closed", "eof", "unknown")
        val transportResults = listOf(
            "tcp_setup", "udp_setup", "quic_wait", "hy_open", "quic_dial",
            "connect", "tls", "reuse", "reopen", "reality", "stream"
        ).associateWith { setupResults } + ("coverage" to setOf("wrapped_static", "skip_verify"))
        val websiteFailureResults = setOf("timeout", "canceled", "certificate", "reset", "refused", "unreachable", "eof", "error", "dns", "dns_timeout", "dns_no_address", "ip_policy", "quic_reset", "quic_transport", "tls_alert", "reality_auth")
        val websiteAttemptResults = mapOf(
            "website_prepare" to websiteFailureResults,
            "website_dial" to websiteFailureResults,
            "website_request" to websiteFailureResults,
            "website_response" to setOf("ok", "status_mismatch", "error")
        )
        val healthResults = mapOf(
            "batch" to setOf("complete", "busy", "recent", "unavailable_or_changed", "unknown", "providers"),
            "website" to setOf("ok", "failed", "unknown", "sampled")
        ) + websiteAttemptResults
    }
}
