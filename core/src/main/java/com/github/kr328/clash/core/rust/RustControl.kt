package com.github.kr328.clash.core.rust

import com.github.kr328.clash.core.ActiveTrafficReducer
import com.github.kr328.clash.core.model.*
import kotlinx.serialization.json.*
import java.net.URI
import java.text.SimpleDateFormat
import java.util.Locale
import java.util.concurrent.CancellationException
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors
import java.util.concurrent.ExecutionException
import java.util.concurrent.Semaphore
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger
import java.util.concurrent.atomic.AtomicReference
import java.util.concurrent.locks.ReentrantLock

enum class RustSelectorRestoreResult { Restored, Stale, Unverified }

interface RustControlApi {
    fun invalidate()
    fun invalidateMeasurements()
    fun trafficRanking(
        profileId: String, generation: Long, siteForHost: (String) -> String,
        historyCapture: RustTrafficCaptureRequest? = null,
        verifyApplication: (String, Int?) -> Boolean,
    ): ActiveTrafficRanking
    /** Explicit, ephemeral detail sample; caller holds a ready service scope. */
    fun activeConnectionDetails(
        expected: ConnectionScope, currentScope: () -> ConnectionScope?,
        previous: ActiveConnectionSnapshot?, verifyApplication: (String, Int?) -> Boolean,
        ensureActive: () -> Unit, elapsedNanos: () -> Long,
    ): ConnectionSnapshotResult
    fun queryTunnelState(): TunnelState
    fun setMode(mode: TunnelState.Mode)
    fun queryGroupNames(excludeNotSelectable: Boolean): List<String>
    fun queryGroup(name: String, sort: ProxySort): ProxyGroup
    fun queryProxyGroupSelections(parent: String, names: List<String>): List<String>
    fun querySelectedHomeProxy(group: String): Proxy?
    fun patchSelector(selector: String, name: String): Boolean
    fun restoreSelector(selector: String, name: String): RustSelectorRestoreResult
    fun queryProviders(): List<Provider>
    fun updateProvider(type: Provider.Type, name: String)
    fun healthCheck(name: String)
    fun healthCheckAll()
}

object RustControl : RustControlApi by RustControlClient(RustNodeShareRuntime.shares, active = RustEngineRuntime::controller)

private fun JsonObject.str(key: String): String? =
    (this[key] as? JsonPrimitive)?.takeIf { it.isString }?.content
private fun JsonObject.obj(key: String): JsonObject = this[key] as? JsonObject ?: controlError("invalid_snapshot")
private fun JsonElement.obj(): JsonObject = this as? JsonObject ?: controlError("invalid_snapshot")
private fun JsonObject.members(): List<String>? = when (val list = get("all")) {
    null -> null
    is JsonArray -> {
        if (list.size > 16384) controlError("group_too_large")
        list.map { (it as? JsonPrimitive)?.takeIf { v -> v.isString }?.content ?: controlError("invalid_member") }
    }
    else -> controlError("invalid_group")
}
private fun JsonObject.choice(members: List<String>): String? = str("now")?.takeIf { n ->
    str("type") in setOf("Selector", "URLTest", "Fallback") && n.isNotEmpty() && members.count { it == n } == 1
}
private fun JsonObject.testUrl(): String? = str("testUrl")?.takeIf {
    if (it.length > 2048) return@takeIf false
    try {
        val uri = URI(it)
        uri.scheme in listOf("https", "http") && !uri.host.isNullOrBlank() && uri.userInfo == null && uri.fragment == null && (uri.port == -1 || uri.port in 1..65535)
    } catch (_: java.net.URISyntaxException) { false }
}
private fun Provider.Type.path() = if (this == Provider.Type.Proxy) "proxies" else "rules"
private fun modeOf(value: String?): TunnelState.Mode = when (value?.lowercase(Locale.ROOT)) {
    "rule" -> TunnelState.Mode.Rule
    "global" -> TunnelState.Mode.Global
    "direct" -> TunnelState.Mode.Direct
    else -> controlError("unsupported_mode")
}

/** Blocking methods; invoke from service I/O workers, not Android's main looper. */
internal class RustControlClient(
    private val nodeShares: RustNodeShares? = null,
    private val manualBudgetMillis: Long = 180_000L,
    private val probeNowNanos: () -> Long = System::nanoTime,
    private val active: () -> RustControllerEndpoint?,
) : RustControlApi {
    init { require(manualBudgetMillis in 1L..180_000L) }
    private val http = RustControlHttp(active)
    private fun endpoint() = active() ?: controlError("offline")
    private fun mode(ep: RustControllerEndpoint) = modeOf(http.request(ep, "GET", "/configs").str("mode"))
    override fun queryTunnelState() = TunnelState(mode(endpoint()))
    private inner class TrafficRead(val ep: RustControllerEndpoint = endpoint()) {
        private val expectedGeneration = generation
        private val started = System.nanoTime()
        fun checkIdentity() {
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            if (active() !== ep || generation != expectedGeneration) controlError("engine_changed")
        }

        fun checkpoint() {
            checkIdentity()
            if (System.nanoTime() - started >= TimeUnit.MILLISECONDS.toNanos(1_900)) controlError("timeout")
        }

        fun connectionsDocument(): JsonObject {
            val remaining = 1_900L - TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - started)
            checkpoint()
            val snapshot = http.request(ep, "GET", "/connections", maxBodyBytes = 8 * 1024 * 1024,
                timeoutMillis = remaining, checkpoint = ::checkpoint)
            checkpoint()
            return snapshot
        }

        fun connections(includeIds: Boolean): String =
            RustActiveTraffic.parse(connectionsDocument(), ::checkpoint, includeIds)

        fun nodes(): List<ActiveTrafficRankRow>? = try {
            val data = http.request(ep, "GET", "/statistics", maxBodyBytes = 1024 * 1024,
                timeoutMillis = 500L, checkpoint = ::checkpoint)
            RustActiveTraffic.nodes(data, ::checkpoint)
        } catch (_: RustControlException) {
            checkpoint()
            null // Older controllers still provide sampled node traffic.
        }
    }

    internal fun activeTrafficSnapshot(): String = TrafficRead().connections(includeIds = false)

    override fun trafficRanking(
        profileId: String, generation: Long, siteForHost: (String) -> String,
        historyCapture: RustTrafficCaptureRequest?,
        verifyApplication: (String, Int?) -> Boolean,
    ): ActiveTrafficRanking {
        val read = TrafficRead()
        val nodes = read.nodes()
        var historyDocument: JsonObject? = null
        var receipt: RustTrafficCaptureRequest.Receipt? = null
        val projected = try {
            val document = read.connectionsDocument()
            // Stamp the authenticated response before either projection.
            // Failure of the optional history lease does not hide live rows.
            if (historyCapture != null) {
                receipt = try {
                    historyCapture.receipt(profileId, generation)
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    read.checkpoint()
                    null
                }
            }
            val ranking = RustActiveTraffic.project(document, read::checkpoint, includeIds = true)
            if (receipt != null) historyDocument = document
            ranking
        } catch (e: RustControlException) {
            read.checkpoint()
            if (nodes.isNullOrEmpty()) throw e
            // An oversized or malformed connection list must not hide valid node totals.
            // There is no accepted raw response for persistent history here.
            buildJsonObject {
                put("scope", "active")
                put("complete", false)
                put("entries", JsonArray(emptyList()))
            }
        }
        read.checkpoint()
        val result = ActiveTrafficReducer.reduceDocument(projected, profileId, generation, read.ep.ranking,
            siteForHost, nodes, verifyApplication)
        read.checkpoint()
        val currentDocument = historyDocument
        val currentReceipt = receipt
        if (historyCapture != null && currentDocument != null && currentReceipt != null) {
            try {
                historyCapture.observe(currentDocument, currentReceipt, read::checkpoint)
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                // The existing rank already completed. A malformed strict
                // history projection, stale storage lease, or ancillary
                // timeout must not hide it. Engine/cancellation identity
                // loss remains a failure for both observations.
                read.checkIdentity()
            }
            read.checkIdentity()
        }
        return result
    }

    override fun activeConnectionDetails(
        expected: ConnectionScope, currentScope: () -> ConnectionScope?,
        previous: ActiveConnectionSnapshot?, verifyApplication: (String, Int?) -> Boolean,
        ensureActive: () -> Unit, elapsedNanos: () -> Long,
    ): ConnectionSnapshotResult {
        // The fixed Android FFI creates a tracked Tunnel, never headless.
        // Endpoint identity, actual invalidation serial and service generation
        // are checked throughout the authenticated controller read.
        return RustConnectionDetailsReader(active, { generation }, elapsedNanos).read(
            expected, active() != null, currentScope, previous, verifyApplication, ensureActive,
        )
    }

    override fun setMode(mode: TunnelState.Mode) {
        if (mode == TunnelState.Mode.Script) controlError("unsupported_mode")
        val ep = endpoint()
        nodeShares?.invalidate()
        http.request(ep, "PATCH", "/configs", buildJsonObject { put("mode", mode.name.lowercase(Locale.ROOT)) })
        if (mode(ep) != mode) controlError("mode_not_applied")
    }
    private fun routes(ep: RustControllerEndpoint) = http.request(ep, "GET", "/proxies").obj("proxies")
    override fun queryGroupNames(excludeNotSelectable: Boolean): List<String> {
        val ep = endpoint()
        val m = mode(ep)
        if (m == TunnelState.Mode.Direct) return emptyList()
        val index = routes(ep)
        val global = index["GLOBAL"]?.obj()
        val order = LinkedHashSet<String>()
        if (m == TunnelState.Mode.Global && global?.members() != null) order.add("GLOBAL")
        // GET /proxies is a Rust HashMap: use actual GLOBAL membership then a stable fallback.
        global?.members()?.let { order.addAll(it) }
        order.addAll(index.keys.sorted())
        return order.filter { n ->
            val p = index[n] as? JsonObject
            p != null && p["all"] is JsonArray &&
                p["hidden"] != JsonPrimitive(true) && (n != "GLOBAL" || m == TunnelState.Mode.Global) &&
                (!excludeNotSelectable || p.str("type") == "Selector")
        }
    }

    // One provider catalogue per read, never one request per member. A group lists names, not
    // identity handles. Refuse ambiguous matches instead of controlling the wrong provider.
    private fun memberIndex(ep: RustControllerEndpoint, inline: JsonObject, wanted: Set<String>): Map<String, JsonObject> {
        if (wanted.isEmpty()) return emptyMap()
        val found = HashMap<String, JsonObject>()
        for (name in wanted) inline[name]?.obj()?.let { found[name] = it }
        val providers = http.request(ep, "GET", "/providers/proxies").obj("providers")
        for ((_, item) in providers) for (p in item.obj()["proxies"] as? JsonArray ?: controlError("invalid_provider")) {
            val row = p.obj()
            val n = row.str("name") ?: controlError("invalid_member")
            if (n in wanted && found.put(n, row) != null) controlError("ambiguous_member")
        }
        if (found.size != wanted.size) controlError("membership_changed")
        return found
    }
    private data class Target(val group: String, val url: String, val expected: String)
    private class Reading(
        val delay: Int?, val confirmedFailure: Boolean, val nanos: Long, val provider: String, val type: String,
    )
    private class Batch(val ep: RustControllerEndpoint, val target: Target) {
        val values = ConcurrentHashMap<String, Reading>()
        val canceled = AtomicBoolean(false)
        val timedOut = AtomicBoolean(false)
    }
    private val batches = LinkedHashMap<String, Batch>()
    @Volatile private var generation = 0L
    private val checkLock = ReentrantLock()
    private val probeSlots = Semaphore(6, true)
    private fun validExpected(raw: String): Boolean {
        if (raw.length > 512 || raw.any { it.isISOControl() }) return false
        val text = raw.trim()
        if (text.isEmpty() || text == "*") return true
        fun code(v: String): Int? {
            val s = v.trim().removePrefix("+")
            return s.takeIf { it.isNotEmpty() && it.all { c -> c in '0'..'9' } }
                ?.toIntOrNull()?.takeIf { it in 0..65535 }
        }
        val parts = text.split(',', '/').map { it.trim() }.filter { it.isNotEmpty() }
        return parts.isNotEmpty() && parts.all { p ->
            val dash = p.indexOf('-')
            if (dash < 0) code(p) != null
            else {
                val lo = code(p.substring(0, dash))
                val hi = code(p.substring(dash + 1))
                lo != null && hi != null && lo <= hi
            }
        }
    }

    private fun target(name: String, group: JsonObject): Target? {
        if (group.str("name") != name || group["all"] !is JsonArray) return null
        val expected = when (val value = group["expectedStatus"]) {
            null -> ""
            is JsonPrimitive -> value.takeIf { it.isString && validExpected(it.content) }?.content ?: return null
            else -> return null
        }
        group.testUrl()?.let { return Target(name, it, expected) }
        // Meow selectors omit testUrl. Use the same app-default manual website
        // target as Go, never substitute for an explicitly malformed URL.
        val raw = group["testUrl"]
        if (raw != null && (raw !is JsonPrimitive || !raw.isString || raw.content.isNotEmpty())) return null
        if (group.str("type") != "Selector") return null
        return Target(name, "https://www.gstatic.com/generate_204", expected.ifEmpty { "204" })
    }

    private fun probeLeaf(name: String, item: JsonObject): Boolean {
        if (item.str("name") != name) controlError("invalid_member")
        val type = item.str("type") ?: controlError("invalid_member")
        return when (item["all"]) {
            null -> type !in setOf("Direct", "Reject", "RejectDrop", "Compatible", "Pass", "Dns")
            is JsonArray -> false
            else -> controlError("invalid_group")
        }
    }

    private fun currentBatch(ep: RustControllerEndpoint, name: String, target: Target?) = synchronized(batches) {
        batches[name]?.takeIf { !it.canceled.get() && it.ep === ep && it.target == target }
    }
    private fun row(p: JsonObject, batch: Batch? = null, shareId: String = ""): Proxy {
        val name = p.str("name") ?: controlError("invalid_member")
        val type = p.str("type") ?: controlError("invalid_member")
        val reading = batch?.values?.get(name)?.takeIf {
            "all" !in p && it.type == type && it.provider == p.str("provider-name").orEmpty() &&
                !batch.canceled.get() && batch.ep === active()
        }
        val remaining = reading?.takeIf { it.delay != null || it.confirmedFailure }
            ?.let { (60_000 - TimeUnit.NANOSECONDS.toMillis(System.nanoTime() - it.nanos)).coerceIn(0, 60_000) } ?: 0L
        // Generic Meow history doesn't identify the tested URL; only exact-target receipts qualify.
        return Proxy(name, name, "", type,
            reading?.delay?.takeIf { remaining > 0 } ?: 0xffff, p["all"] is JsonArray,
            routeFreshForMs = remaining, nodeShareId = shareId, routeTestFailed = reading?.confirmedFailure == true && remaining > 0)
    }
    override fun queryGroup(name: String, sort: ProxySort): ProxyGroup {
        val epoch = generation
        val ep = endpoint()
        val routes = routes(ep)
        val group = routes[name]?.obj() ?: controlError("group_missing")
        val members = group.members() ?: controlError("not_group")
        val unique = members.toSet()
        if (unique.size != members.size) controlError("ambiguous_member")
        val items = memberIndex(ep, routes, unique)
        val test = target(name, group)
        val batch = currentBatch(ep, name, test)
        val data = members.map { member ->
            val item = items.getValue(member)
            val shareId = if ("all" !in item && item.str("provider-name") == "" && item.str("name") == member)
                nodeShares?.idFor(ep, name, member, item.str("type").orEmpty()).orEmpty() else ""
            row(item, batch, shareId)
        }
        val result = ProxyGroup(group.str("type") ?: controlError("invalid_group"), when (sort) {
            ProxySort.Default -> data
            ProxySort.Title -> data.sortedBy { it.title }
            ProxySort.Delay -> data.sortedBy { it.delay }
        }, group.choice(members).orEmpty(), test != null && items.any { (member, item) -> probeLeaf(member, item) })
        if (generation != epoch || active() !== ep) controlError("engine_changed")
        return result
    }
    override fun queryProxyGroupSelections(parent: String, names: List<String>): List<String> {
        if (names.isEmpty()) return emptyList()
        val index = routes(endpoint())
        val members = index[parent]?.obj()?.members().orEmpty().groupingBy { it }.eachCount()
        return names.map { n ->
            val child = index[n] as? JsonObject
            if (members[n] == 1 && child != null) child.members()?.let(child::choice).orEmpty() else ""
        }
    }
    override fun querySelectedHomeProxy(group: String): Proxy? {
        val ep = endpoint()
        val mode = mode(ep)
        if (mode == TunnelState.Mode.Direct || (mode == TunnelState.Mode.Global) != (group == "GLOBAL")) return null
        val index = routes(ep)
        var current = index[group]?.obj() ?: return null
        val visited = HashSet<String>()
        var lastBatch: Batch? = null
        repeat(32) {
            val name = current.str("name") ?: return null
            if (!visited.add(name)) return null
            val m = current.members() ?: return if (visited.size > 1 && active() === ep) row(current, lastBatch) else null
            val next = current.choice(m) ?: return null
            lastBatch = currentBatch(ep, name, target(name, current))
            val inline = index[next] as? JsonObject
            // Groups are identified in the route snapshot, but leaves may live in a provider.
            current = if (inline != null && inline["all"] is JsonArray) inline
                else memberIndex(ep, index, setOf(next)).getValue(next)
        }
        return null
    }
    /** Restore startup history, not a fresh manual choice. Missing history
     * may be ignored only with authenticated same-engine evidence. */
    override fun restoreSelector(selector: String, name: String): RustSelectorRestoreResult {
        val ep = endpoint()
        val path = "/proxies/" + controlSegment(selector)
        val group = try { http.request(ep, "GET", path) } catch (e: RustControlException) {
            if (e.status != 404 || active() !== ep) throw e
            val snapshot = routes(ep)
            val global = snapshot["GLOBAL"] as? JsonObject ?: return RustSelectorRestoreResult.Unverified
            val globalMembers = global.members()
            if (global.str("name") != "GLOBAL" || globalMembers == null ||
                globalMembers.distinct().size != globalMembers.size || global.choice(globalMembers) == null ||
                snapshot.containsKey(selector) || active() !== ep)
                return RustSelectorRestoreResult.Unverified
            return RustSelectorRestoreResult.Stale
        }
        if (group.str("name") != selector) return RustSelectorRestoreResult.Unverified
        val members = group.members() ?: return RustSelectorRestoreResult.Unverified
        if (members.distinct().size != members.size || active() !== ep)
            return RustSelectorRestoreResult.Unverified
        val current = group.choice(members) ?: return RustSelectorRestoreResult.Unverified
        if (name !in members) return RustSelectorRestoreResult.Stale
        if (group.str("type") != "Selector") return RustSelectorRestoreResult.Unverified
        if (current == name) return RustSelectorRestoreResult.Restored
        nodeShares?.invalidate()
        http.request(ep, "PUT", path, buildJsonObject { put("name", name) })
        val result = http.request(ep, "GET", path)
        val after = result.members() ?: return RustSelectorRestoreResult.Unverified
        return if (result.str("name") == selector && result.str("type") == "Selector" &&
            after.distinct().size == after.size && result.choice(after) == name && active() === ep)
            RustSelectorRestoreResult.Restored else RustSelectorRestoreResult.Unverified
    }

    override fun patchSelector(selector: String, name: String): Boolean {
        val ep = endpoint()
        val path = "/proxies/" + controlSegment(selector)
        val group = http.request(ep, "GET", path)
        val members = group.members() ?: return false
        if (group.str("type") != "Selector" || members.count { it == name } != 1) return false
        nodeShares?.invalidate()
        http.request(ep, "PUT", path, buildJsonObject { put("name", name) })
        val result = http.request(ep, "GET", path)
        return result.str("type") == "Selector" && result.members()?.let(result::choice) == name
    }
    override fun queryProviders(): List<Provider> {
        val ep = endpoint()
        return Provider.Type.values().flatMap { type ->
            http.request(ep, "GET", "/providers/" + type.path()).obj("providers").map { (name, v) ->
                val p = v.obj()
                if (p.str("name") != name || p.str("type") != type.name) controlError("invalid_provider")
                val vehicle = Provider.VehicleType.values().firstOrNull { it.name.equals(p.str("vehicleType"), true) }
                    ?: controlError("unsupported_provider")
                Provider(name, type, vehicle, isoMillis(p.str("updatedAt")))
            }
        }.sorted()
    }
    override fun invalidate() {
        nodeShares?.invalidate()
        invalidateMeasurements()
    }
    override fun invalidateMeasurements() {
        synchronized(batches) { generation++; batches.values.forEach { it.canceled.set(true) }; batches.clear() }
    }
    override fun updateProvider(type: Provider.Type, name: String) {
        http.request(endpoint(), "PUT", "/providers/" + type.path() + "/" + controlSegment(name))
        invalidate()
    }

    override fun healthCheck(name: String) {
        if (!checkLock.tryLock()) controlError("probe_busy")
        try {
            val epoch = generation
            checkGroup(endpoint(), name, probeNowNanos() + TimeUnit.MILLISECONDS.toNanos(manualBudgetMillis), epoch)
        } finally { checkLock.unlock() }
    }
    override fun healthCheckAll() {
        if (!checkLock.tryLock()) controlError("probe_busy")
        try {
            val epoch = generation
            val ep = endpoint()
            val eligible = routes(ep).filter { (name, row) -> target(name, row.obj()) != null }
            if (eligible.isEmpty()) controlError("no_probe_target")
            if (eligible.size > 128) controlError("too_many_groups")
            val deadline = deadline()
            var firstError: RustControlException? = null
            var attempted = false
            for (name in eligible.keys.sorted()) {
                try {
                    if (checkGroup(ep, name, deadline, epoch, skipWithoutLeaf = true)) attempted = true
                } catch (e: RustControlException) {
                    if (e.code != "no_successful_probe") throw e
                    attempted = true
                    firstError = e
                }
            }
            if (!attempted) controlError("no_probe_target")
            firstError?.let { throw it }
        } finally { checkLock.unlock() }
    }
    private fun deadline() = probeNowNanos() + TimeUnit.MINUTES.toNanos(3)
    private fun checkGroup(ep: RustControllerEndpoint, name: String, deadline: Long, expectedGeneration: Long, skipWithoutLeaf: Boolean = false): Boolean {
        if (generation != expectedGeneration || active() !== ep) controlError("engine_changed")
        if (TimeUnit.NANOSECONDS.toMillis(deadline - probeNowNanos()) <= 0L) controlError("batch_timeout")
        val index = routes(ep)
        val group = index[name]?.obj() ?: controlError("group_missing")
        val target = target(name, group) ?: controlError("no_probe_target")
        val members = group.members() ?: controlError("not_group")
        val unique = members.toSet()
        if (unique.size != members.size || unique.size > 4096) controlError("invalid_group")
        val items = memberIndex(ep, index, unique)
        val nodes = members.mapNotNull { member -> items.getValue(member).takeIf { probeLeaf(member, it) } }
        if (nodes.isEmpty()) {
            if (skipWithoutLeaf) return false
            controlError("no_probe_target")
        }
        val batch = Batch(ep, target)
        synchronized(batches) {
            if (generation != expectedGeneration || active() !== ep) controlError("engine_changed")
            if (batches.values.firstOrNull()?.ep !== ep) batches.clear()
            batches.remove(name)
            if (batches.size >= 32) batches.remove(batches.keys.first())
            batches[name] = batch
        }
        // The upstream group-delay endpoint clears automatic pins and runs up to 16 probes.
        // Use individual URL tests instead; no selector mutation and at most six requests.
        val workers = minOf(6, nodes.size)
        val pool = Executors.newFixedThreadPool(workers)
        val cursor = AtomicInteger()
        val query = "?timeout=5000&url=" + controlEncode(target.url) +
            if (target.expected.isEmpty()) "" else "&expected=" + controlEncode(target.expected)
        var completed = false
        val fatal = AtomicReference<RustControlException?>()
        fun identityCheckpoint() {
            if (batch.canceled.get() || active() !== ep || generation != expectedGeneration) controlError("engine_changed")
        }
        // The controller accepts whole milliseconds. A fraction of a
        // millisecond is not a new admission: rounding it up can mark an
        // unsent leaf as attempted when the local HTTP timer never starts.
        fun remainingMillis(): Long = TimeUnit.NANOSECONDS.toMillis(deadline - probeNowNanos())
            .takeIf { it > 0L } ?: controlError("batch_timeout")
        fun checkpoint() {
            identityCheckpoint()
            // A worker interrupted by time-limit retirement is not evidence
            // that previous receipts or the current endpoint became invalid.
            if (batch.timedOut.get()) controlError("batch_timeout")
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            remainingMillis()
        }
        fun canRetainTimeLimit() = fatal.get() == null && batch.timedOut.get() &&
            !batch.canceled.get() && active() === ep && generation == expectedGeneration
        try {
            val futures = List(workers) { pool.submit {
                try {
                    while (true) {
                        val i = cursor.getAndIncrement()
                        if (i >= nodes.size) break
                        checkpoint()
                        val item = nodes[i]
                        val node = item.str("name") ?: controlError("invalid_member")
                        val type = item.str("type") ?: controlError("invalid_member")
                        val escaped = controlSegment(node)
                        val provider = item.str("provider-name").orEmpty()
                        val path = if (provider.isEmpty()) "/proxies/$escaped/delay" else
                            "/providers/proxies/" + controlSegment(provider) + "/$escaped/healthcheck"
                        if (!probeSlots.tryAcquire(remainingMillis(), TimeUnit.MILLISECONDS)) controlError("batch_timeout")
                        val reading = try {
                            checkpoint()
                            val timeout = minOf(8_000L, remainingMillis())
                            val result = http.request(ep, "GET", path + query, timeoutMillis = timeout, checkpoint = ::checkpoint)
                            val delay = (result["delay"] as? JsonPrimitive)?.takeUnless { it.isString }?.intOrNull
                                ?.takeIf { it in 1 until 65535 } ?: controlError("invalid_delay")
                            Reading(delay, false, System.nanoTime(), provider, type)
                        } catch (e: RustControlException) {
                            identityCheckpoint()
                            // Shared authorization/membership/contract failure must not
                            // be swallowed by another leaf reaching the time limit.
                            if (e.status in setOf(400, 401, 403, 404, 405, 422)) throw e
                            val confirmedFailure = e.status == 503 || e.status == 504
                            val leafUnknown = e.status != 0 || e.code in setOf("timeout", "transport", "invalid_delay",
                                    "invalid_http", "invalid_headers", "invalid_size", "invalid_json",
                                    "truncated", "missing_size", "unexpected_response", "unsupported_encoding")
                            if (!confirmedFailure && !leafUnknown) throw e
                            checkpoint()
                            // Unknown controller receipts are not proof of node failure.
                            Reading(null, confirmedFailure, System.nanoTime(), provider, type)
                        } finally { probeSlots.release() }
                        synchronized(batch) {
                            // Retirement and publication are ordered: a late worker
                            // cannot write a result after the partial batch was fenced.
                            checkpoint()
                            batch.values[node] = reading
                        }
                    }
                } catch (e: RustControlException) {
                    synchronized(batch) {
                        when {
                            e.code == "batch_timeout" -> batch.timedOut.set(true)
                            // RustControlHttp may see shutdownNow's interrupt before
                            // its checkpoint. Do not invalidate a retired partial batch.
                            e.code == "interrupted" && canRetainTimeLimit() -> Unit
                            else -> {
                                fatal.compareAndSet(null, e)
                                batch.canceled.set(true)
                            }
                        }
                    }
                    throw e
                }
            } }
            futures.forEach { it.get() }
            // All receipts were admitted before the limit. A delayed caller
            // resuming after the deadline is not an uncompleted batch.
            identityCheckpoint()
            if (Thread.currentThread().isInterrupted) controlError("interrupted")
            if (batch.values.size != nodes.size) controlError("probe_incomplete")
            completed = true
        } catch (e: ExecutionException) {
            // Reaching the existing hard time limit is not evidence that
            // earlier authenticated measurements were invalid. Stop queued
            // work without manufacturing failures for the unsent leaves.
            if (canRetainTimeLimit()) {
                completed = true
                controlError("batch_timeout")
            }
            throw (fatal.get() ?: e.cause as? RustControlException ?: RustControlException("probe_error"))
        } catch (e: RustControlException) {
            // Defensive coverage for a direct checkpoint after the futures.
            if (e.code == "batch_timeout" && canRetainTimeLimit()) completed = true
            throw e
        } catch (_: InterruptedException) {
            Thread.currentThread().interrupt()
            controlError("probe_interrupted")
        } finally {
            if (!completed) synchronized(batches) {
                batch.canceled.set(true)
                if (batches[name] === batch) batches.remove(name)
            }
            pool.shutdownNow()
        }
        if (batch.values.values.none { it.delay != null }) controlError("no_successful_probe")
        return true
    }
    // Upstream emits RFC3339 UTC and omits unknown timestamps. Support API 21 without java.time.
    private fun isoMillis(s: String?): Long {
        if (s.isNullOrEmpty()) return 0L
        val match = TIMESTAMP.matchEntire(s) ?: controlError("invalid_provider_date")
        val text = match.groupValues[1] + "." + match.groupValues[2].padEnd(3, '0').take(3) +
            match.groupValues[3].replace("Z", "+0000").replace(":", "")
        val format = SimpleDateFormat("yyyy-MM-dd'T'HH:mm:ss.SSSZ", Locale.US).apply { isLenient = false }
        return try { format.parse(text)?.time ?: controlError("invalid_provider_date") }
        catch (_: java.text.ParseException) { controlError("invalid_provider_date") }
    }
    companion object {
        private val TIMESTAMP = Regex("""(\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2})(?:\.(\d{1,9}))?(Z|[+-]\d{2}:\d{2})""")
    }
}
