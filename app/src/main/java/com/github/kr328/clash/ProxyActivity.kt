package com.github.kr328.clash

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import com.github.kr328.clash.common.compat.registerReceiverCompat
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.constants.Permissions
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.model.ProxySort
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.VisibleRouteLoad
import com.github.kr328.clash.design.model.RouteSelectionGate
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.remote.IClashManager
import com.github.kr328.clash.service.remote.IRemoteService
import com.github.kr328.clash.util.parseLocalPurposeRoutes
import com.github.kr328.clash.design.util.showExceptionToast
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.Job
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.channels.Channel

class ProxyActivity : BaseActivity<ProxyDesign>() {
    private companion object {
        // UI cancellation cannot interrupt a health check already dispatched to native code.
        val manualProbeGate = Mutex()
    }

    private suspend fun <T> awaitDispatchedProbe(
        remote: IRemoteService,
        manager: IClashManager,
        block: suspend IClashManager.() -> T,
    ): T = withContext(Dispatchers.IO) {
        // Resolve and pin a service once per explicit gesture. An already
        // dispatched probe is drained; never retry against a replacement service.
        currentCoroutineContext().ensureActive()
        check(Remote.service.remote.isCurrent(remote)) { "node_changed" }
        withContext(NonCancellable) { manager.block() }
    }

    private val physicalNetworkChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == Intents.ACTION_PHYSICAL_NETWORK_CHANGED && intent.`package` == packageName) {
                design?.requests?.trySend(ProxyDesign.Request.RefreshNetwork)
            }
        }
    }

    override fun onStart() {
        super.onStart()
        registerReceiverCompat(physicalNetworkChanged, IntentFilter(Intents.ACTION_PHYSICAL_NETWORK_CHANGED),
            Permissions.RECEIVE_SELF_BROADCASTS)
    }

    override fun onStop() {
        design?.dismissNodeShare()
        unregisterReceiver(physicalNetworkChanged)
        super.onStop()
    }

    override suspend fun main() {
        // No page is usable until its group identity and effective scope are known.
        data class ScopeSnapshot(val names: List<String>, val overrideMode: TunnelState.Mode?,
            val effectiveMode: TunnelState.Mode, val manualGroups: Set<String>)
        suspend fun readScope() = withClash {
            val manual = queryProxyGroupNames(true)
            ScopeSnapshot(if (uiStore.proxyExcludeNotSelectable) manual else queryProxyGroupNames(false),
                queryOverride(Clash.OverrideSlot.Session).mode, queryTunnelState().mode, manual.toSet())
        }
        fun closeUnreadablePage() {
            android.widget.Toast.makeText(this, DesignR.string.route_load_failed,
                android.widget.Toast.LENGTH_LONG).show()
            finish()
        }
        val (names, mode, effectiveMode, manualGroups) = try {
            readScope()
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            closeUnreadablePage()
            return
        }
        val states = List(names.size) { ProxyState("") }
        val groupIndices = names.withIndex().associate { it.value to it.index }
        val unorderedStates = names.indices.map { names[it] to states[it] }.toMap()
        val loadGate = VisibleRouteLoad()
        // At most one expensive Binder read in flight and one latest queued
        // request; cancellation cannot interrupt a transaction already dispatched.
        val loadQueue = Channel<VisibleRouteLoad.Ticket>(Channel.CONFLATED)
        val selectionGate = RouteSelectionGate()
        val selectionQueue = Channel<RouteSelectionGate.Ticket>(Channel.CONFLATED)
        var selectionWriting: RouteSelectionGate.Ticket? = null
        var loadGeneration = 0L
        var filterJob: Job? = null
        var expiryJob: Job? = null
        val selections = IntArray(names.size)

        val design = ProxyDesign(
            this,
            mode,
            effectiveMode,
            names,
            manualGroups,
            uiStore
        )

        setContentDesign(design)

        fun invalidateSelections() {
            selectionGate.invalidate()
            design.showSelectionPending(null)
        }

        var runningTest: ProxyDesign.Request.ManualTest? = null
        var runningTestJob: Job? = null
        fun cancelManualTest() {
            val old = runningTest ?: return
            runningTest = null
            runningTestJob?.cancel()
            runningTestJob = null
            design.finishUrlTest(old.index)
        }

        fun invalidateLoads(clearRows: Boolean = true) {
            cancelManualTest()
            design.dismissNodeShare()
            design.invalidateManualTestContext()
            invalidateSelections()
            loadGeneration++
            loadGate.invalidate()
            expiryJob?.cancel()
            expiryJob = null
            filterJob?.cancel()
            if (clearRows) {
                for (index in names.indices) {
                    states[index].now = ""
                    design.invalidateGroup(index)
                }
            }
        }

        fun scheduleVisible(index: Int = design.visibleGroup, refresh: Boolean = false) {
            if (!activityStarted || !design.canBrowseGroup(index)) return
            val ticket = loadGate.request(index, design.visibleEpoch, refresh) ?: return
            expiryJob?.cancel()
            expiryJob = null
            loadQueue.trySend(ticket)
        }

        fun canPublish(ticket: VisibleRouteLoad.Ticket): Boolean =
            activityStarted && loadGate.isCurrent(ticket) && ticket.pageEpoch == design.visibleEpoch &&
                design.canBrowseGroup(ticket.index)

        launch {
            for (ticket in loadQueue) {
                if (!canPublish(ticket)) {
                    loadGate.complete(ticket)
                    continue
                }
                val index = ticket.index
                val selectionVersions = selections.copyOf()
                val queryStartedAt = android.os.SystemClock.elapsedRealtime()
                try {
                    val (group, readbacks) = withClash {
                        val group = queryProxyGroup(names[index], uiStore.proxySort)
                        val children = group.proxies.asSequence()
                            .filter { it.isGroup && it.name.isNotBlank() && it.name != names[index] }
                            .map { it.name }.distinct().toList()
                        val selected = try {
                            if (children.isEmpty()) emptyList() else queryProxyGroupSelections(names[index], children)
                        } catch (cancelled: CancellationException) {
                            throw cancelled
                        } catch (_: Exception) {
                            // The main node list remains useful; do not invent a child selection.
                            emptyList()
                        }
                        group to children.mapIndexed { i, name -> name to selected.getOrNull(i).orEmpty() }
                    }
                    if (!canPublish(ticket)) continue
                    val state = states[index]
                    if (selectionVersions[index] == selections[index]) state.now = group.now
                    val linkedStates = readbacks.associate { (name, selected) ->
                        val knownIndex = groupIndices[name]
                        val linked = unorderedStates[name] ?: ProxyState("")
                        if (knownIndex == null || selectionVersions[knownIndex] == selections[knownIndex]) {
                            linked.now = selected
                        }
                        name to linked
                    }
                    design.updateGroup(
                        index,
                        group.proxies,
                        group.type == "Selector",
                        state,
                        linkedStates,
                        canPublish = { canPublish(ticket) },
                    )
                    if (canPublish(ticket)) {
                        val ttl = group.proxies.asSequence().flatMap {
                            sequenceOf(it.nodeFreshForMs, it.routeFreshForMs)
                        }.filter { it > 0 }.minOrNull()
                        if (ttl != null) expiryJob = this@ProxyActivity.launch {
                            val elapsed = android.os.SystemClock.elapsedRealtime() - queryStartedAt
                            delay((ttl - elapsed).coerceIn(1L, 900001L))
                            if (canPublish(ticket)) {
                                design.invalidateGroup(index)
                                scheduleVisible(index, refresh = true)
                            }
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Exception) {
                    if (canPublish(ticket)) {
                        design.groupLoadFailed(index)
                        design.showExceptionToast(error)
                    }
                } finally {
                    loadGate.complete(ticket)
                }
            }
        }

        fun showPendingSelection() {
            val ticket = selectionGate.latest
            design.showSelectionPending(ticket?.index, ticket?.pageEpoch ?: design.visibleEpoch, ticket?.name)
        }

        fun inSelectionScope(ticket: RouteSelectionGate.Ticket): Boolean =
            activityStarted && selectionGate.isInScope(ticket, design.visibleEpoch) &&
                design.canBrowseGroup(ticket.index)

        // Binding calls may wait for connection shutdown. Keep them outside the
        // UI event consumer; serialize actual writes and coalesce taps still queued.
        launch {
            for (ticket in selectionQueue) {
                val index = ticket.index
                try {
                    if (selectionGate.latest !== ticket || !inSelectionScope(ticket) ||
                        !design.canSelect(index, ticket.name)) continue
                    if (states[index].now == ticket.name) continue
                    selectionWriting = ticket
                    val accepted = withClash { patchSelector(names[index], ticket.name) }
                    if (!inSelectionScope(ticket)) {
                        // An already dispatched write cannot be undone. If the user is
                        // still viewing this group after a refresh, read actual state.
                        if (accepted && activityStarted && design.canBrowseGroup(index))
                            scheduleVisible(index, refresh = true)
                        continue
                    }
                    if (accepted) {
                        // This is a real confirmed selection even if a newer tap is queued.
                        selections[index]++
                        states[index].now = ticket.name
                        design.requestRedrawVisible()
                    } else if (selectionGate.latest === ticket) {
                        design.showToast(DesignR.string.proxy_selection_stale, ToastDuration.Short)
                        scheduleVisible(index, refresh = true)
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (error: Exception) {
                    if (inSelectionScope(ticket) && selectionGate.latest === ticket) {
                        design.showExceptionToast(error)
                        scheduleVisible(index, refresh = true)
                    }
                } finally {
                    if (selectionWriting === ticket) selectionWriting = null
                    selectionGate.complete(ticket)
                    showPendingSelection()
                }
            }
        }

        suspend fun refreshLocalPurposeRoutes() {
            val session = design.localPurposeSession ?: return
            try {
                val result = withTimeoutOrNull(5000L) {
                    withClash { parseLocalPurposeRoutes(queryLocalPurposeRoutes()) }
                }
                if (design.localPurposeSession != session) return
                if (result != null) design.showLocalPurposeRoutes(result)
                else design.showLocalPurposeFailure()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                if (design.localPurposeSession == session) design.showLocalPurposeFailure()
            }
        }

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStop -> invalidateLoads(clearRows = false)
                        Event.ActivityStart, Event.ProfileLoaded, Event.ServiceRecreated, Event.ClashStart, Event.ClashStop -> {
                            // Broadcast observers detach in onStop; the profile/mode may have changed
                            // while this page was in the background, even if group names are identical.
                            invalidateLoads()
                            val (newNames, confirmed, actual, newManualGroups) = try {
                                readScope()
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                closeUnreadablePage()
                                return@onReceive
                            }

                            if (newNames != names || newManualGroups != manualGroups) {
                                startActivity(ProxyActivity::class.intent)

                                finish()
                            } else {
                                design.modeApplied(confirmed, actual)
                                scheduleVisible()
                                refreshLocalPurposeRoutes()
                            }
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        ProxyDesign.Request.ReLaunch -> {
                            invalidateLoads()
                            startActivity(ProxyActivity::class.intent)

                            finish()
                        }
                        ProxyDesign.Request.ChoosePurpose -> {
                            try {
                                // Read engine-visible names and selector membership, never infer either from labels.
                                val (visible, selectable) = withClash {
                                    val manual = queryProxyGroupNames(true)
                                    (if (uiStore.proxyExcludeNotSelectable) manual else queryProxyGroupNames(false)) to manual
                                }
                                if (visible == names) design.showPurposes(selectable.toSet())
                                else design.requests.trySend(ProxyDesign.Request.ReLaunch)
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (error: Exception) {
                                design.showExceptionToast(error)
                            }
                        }
                        ProxyDesign.Request.RefreshLocalPurposeRoutes -> refreshLocalPurposeRoutes()
                        is ProxyDesign.Request.SaveLocalPurposeRoute -> {
                            if (design.localPurposeSession != it.epoch) return@onReceive
                            if (!it.snapshot.canChange(it.purpose, it.group)) {
                                design.showLocalPurposeFailure()
                                return@onReceive
                            }
                            val outgoing = it
                            // Pin the write to one remote instance. withClash retries
                            // DeadObjectException, which is unsafe for an unknown write.
                            val patched: LocalPurposeRoutes? = try {
                                withTimeoutOrNull(8000L) {
                                    withContext(Dispatchers.IO) {
                                        val remote = Remote.service.remote.get()
                                        check(Remote.service.remote.isCurrent(remote))
                                        parseLocalPurposeRoutes(remote.clash().patchLocalPurposeRoute(
                                            outgoing.snapshot.profileId, outgoing.snapshot.revision,
                                            outgoing.snapshot.generation, outgoing.purpose, outgoing.group))
                                    }
                                }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) { null }
                            if (design.localPurposeSession != outgoing.epoch) return@onReceive

                            // Never replay a write. If its reply was lost, only an exact
                            // persisted receipt from the same profile/generation proves it.
                            val observed = if (patched == null) try {
                                withTimeoutOrNull(3500L) { withClash { parseLocalPurposeRoutes(queryLocalPurposeRoutes()) } }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) { null } else patched
                            if (design.localPurposeSession != outgoing.epoch) return@onReceive
                            if (observed == null) {
                                design.showLocalPurposeFailure()
                                return@onReceive
                            }
                            if (observed.status in setOf(LocalPurposeStatus.Failed, LocalPurposeStatus.Conflict,
                                    LocalPurposeStatus.Unavailable)) {
                                design.showLocalPurposeRoutes(observed)
                                return@onReceive
                            }
                            if (observed.status == LocalPurposeStatus.Invalid &&
                                observed.sameRevision(outgoing.snapshot) && observed.routes == outgoing.snapshot.routes &&
                                observed.customRoutes == outgoing.snapshot.customRoutes &&
                                outgoing.group.isNotEmpty() && outgoing.snapshot.group(outgoing.purpose) == outgoing.group) {
                                // Exact no-op reconfirmation: keep the truthful invalid state.
                                design.showLocalPurposeRoutes(observed)
                                return@onReceive
                            }
                            if (!observed.acknowledges(outgoing.snapshot, outgoing.purpose, outgoing.group)) {
                                // An unchanged receipt after a lost reply is not a CAS
                                // conflict or confirmation; require a verified refresh.
                                if (patched == null && observed.sameRevision(outgoing.snapshot))
                                    design.showLocalPurposeFailure()
                                else design.showLocalPurposeRoutes(observed.copy(status = LocalPurposeStatus.Conflict))
                                return@onReceive
                            }
                            design.showLocalPurposeRoutes(observed)
                            // Persisted is not applied. Actual ProfileLoaded events also
                            // refresh this screen; one bounded read covers early/lost events.
                            if (observed.status == LocalPurposeStatus.Pending) {
                                launch {
                                    delay(900)
                                    if (design.localPurposeSession == outgoing.epoch)
                                        design.requests.trySend(ProxyDesign.Request.RefreshLocalPurposeRoutes)
                                }
                            }
                        }
                        is ProxyDesign.Request.QueryNodeShare -> {
                            val session = it.session
                            if (!activityStarted || !design.isNodeActionCurrent(session)) return@onReceive
                            val target = session.target
                            val ticket = try {
                                withClash { queryNodeShare(names[target.index], target.shareId) }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                "" // Never log or display arbitrary service errors from this path.
                            }
                            if (activityStarted && design.isNodeActionCurrent(session))
                                design.showNodeShareCapability(session, ticket)
                        }
                        is ProxyDesign.Request.ExportNodeShare -> {
                            val session = it.session
                            if (!activityStarted || !design.canExportNodeShare(session)) return@onReceive
                            val target = session.target
                            val ticket = it.ticket
                            val uri = try {
                                withClash { exportNodeShare(names[target.index], target.shareId, ticket) }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                null
                            }
                            if (activityStarted && design.canExportNodeShare(session))
                                design.showNodeShareResult(session, uri)
                        }
                        ProxyDesign.Request.Filter -> {
                            filterJob?.cancel()
                            filterJob = launch { design.filterRoutes() }
                        }
                        ProxyDesign.Request.RefreshNetwork, ProxyDesign.Request.ReloadAll -> {
                            invalidateLoads()
                            scheduleVisible()
                        }
                        is ProxyDesign.Request.Visit -> {
                            if (runningTest?.let { test -> !design.isTestContextCurrent(test) } == true)
                                cancelManualTest()
                            scheduleVisible(it.index)
                        }
                        is ProxyDesign.Request.Reload -> scheduleVisible(it.index, refresh = true)
                        is ProxyDesign.Request.Select -> {
                            val index = it.index
                            if (!activityStarted || it.pageEpoch != design.visibleEpoch ||
                                !design.canSelect(index, it.name)) return@onReceive
                            val confirmed = if (selectionWriting?.index == index) "" else states[index].now
                            val ticket = selectionGate.request(index, it.name, it.pageEpoch, confirmed)
                                ?: return@onReceive
                            showPendingSelection()
                            selectionQueue.trySend(ticket)
                        }
                        is ProxyDesign.Request.ManualTest -> {
                            val test = it
                            val index = test.index
                            if (!activityStarted || !design.isTestContextCurrent(test) || !design.canActOnGroup(index)) {
                                design.finishUrlTest(index)
                                return@onReceive
                            }
                            val routeHealth = test is ProxyDesign.Request.ManualTest.RouteHealth
                            val generation = loadGeneration
                            fun stillCurrent() = generation == loadGeneration &&
                                activityStarted && design.isTestContextCurrent(test)
                            runningTest = test
                            runningTestJob = launch {
                                if (!manualProbeGate.tryLock()) {
                                    if (runningTest === test) {
                                        runningTest = null
                                        runningTestJob = null
                                        design.finishUrlTest(index)
                                        if (stillCurrent()) design.showToast(DesignR.string.node_test_busy, ToastDuration.Short)
                                    }
                                    return@launch
                                }
                                val progress = launch {
                                    while (!routeHealth && isActive) {
                                        delay(1500)
                                        if (stillCurrent() && !loadGate.isPending(index)) {
                                            design.requests.trySend(ProxyDesign.Request.Reload(index))
                                        }
                                    }
                                }
                                suspend fun reportTestError(error: Exception) {
                                    if (!stillCurrent()) return
                                    val hint = when (error.message) {
                                        "node_test_recent" -> DesignR.string.node_test_recent
                                        "node_changed" -> DesignR.string.node_test_changed
                                        "node_batch_busy" -> DesignR.string.node_test_busy
                                        else -> null
                                    }
                                    if (hint != null) design.showToast(hint, ToastDuration.Short) else design.showExceptionToast(error)
                                }
                                try {
                                    if (!stillCurrent()) return@launch
                                    val remote = Remote.service.remote.get()
                                    val manager = withContext(Dispatchers.IO) { remote.clash() }
                                    fun testIsCurrent() = stillCurrent() && Remote.service.remote.isCurrent(remote)
                                    if (!testIsCurrent()) return@launch
                                    // Ordinary browsing may retry dead bindings; a measurement
                                    // must not continue against a replacement service.
                                    suspend fun readTestGroup() = withContext(Dispatchers.IO) {
                                        currentCoroutineContext().ensureActive()
                                        check(Remote.service.remote.isCurrent(remote)) { "node_changed" }
                                        // Planning needs coverage, not an expensive sorted list.
                                        manager.queryProxyGroup(names[index], ProxySort.Default)
                                    }
                                    when (test) {
                                        is ProxyDesign.Request.ManualTest.RouteHealth ->
                                            awaitDispatchedProbe(remote, manager) { healthCheck(names[index]) }
                                        is ProxyDesign.Request.ManualTest.Direct ->
                                            awaitDispatchedProbe(remote, manager) { retestNode(names[index], test.nodeId.orEmpty()) }
                                        is ProxyDesign.Request.ManualTest.Combined -> {
                                            val initial = QuickRouteTestPlan.from(readTestGroup())
                                            if (!testIsCurrent()) return@launch
                                            if (initial.overlap) {
                                                val completed = awaitDispatchedProbe(remote, manager) {
                                                    tryQuickTest(names[index])
                                                }
                                                if (completed || !testIsCurrent()) return@launch
                                            }
                                            if (initial.direct) {
                                                try {
                                                    awaitDispatchedProbe(remote, manager) { retestNode(names[index], "") }
                                                } catch (cancelled: CancellationException) {
                                                    throw cancelled
                                                } catch (error: Exception) {
                                                    if (!QuickRouteTestPlan.canContinueAfterDirectError(error.message))
                                                        throw error
                                                    reportTestError(error)
                                                }
                                            }
                                            if (!testIsCurrent()) return@launch
                                            val plan = if (initial.direct)
                                                QuickRouteTestPlan.from(readTestGroup()) else initial
                                            // Supplement only uncovered outcomes and only if
                                            // the group has an exact test URL (not synthetic GLOBAL).
                                            if (plan.fallback && testIsCurrent())
                                                awaitDispatchedProbe(remote, manager) { healthCheck(names[index]) }
                                        }
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    reportTestError(error)
                                } finally {
                                    manualProbeGate.unlock()
                                    progress.cancel()
                                    if (runningTest === test) {
                                        runningTest = null
                                        runningTestJob = null
                                        design.finishUrlTest(index)
                                        if (isActive && stillCurrent()) design.requests.trySend(ProxyDesign.Request.Reload(index))
                                    }
                                }
                            }
                        }
                        is ProxyDesign.Request.PatchMode -> {
                            cancelManualTest()
                            invalidateSelections()
                            design.invalidateManualTestContext()
                            try {
                                val (confirmed, actual) = withClash {
                                    val slot = Clash.OverrideSlot.Session
                                    val configuration = queryOverride(slot)
                                    configuration.mode = it.mode
                                    patchOverride(slot, configuration)
                                    queryOverride(slot).mode to queryTunnelState().mode
                                }
                                // Applying the session override may finish on a subsequent ProfileLoaded.
                                // Until that readback, don't paint the requested mode as effective.
                                invalidateLoads()
                                design.modeApplied(confirmed, actual)
                                scheduleVisible()
                                design.showModeSwitchTips()
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (error: Exception) {
                                design.showExceptionToast(error)
                            }
                        }
                    }
                }
            }
        }
    }
}