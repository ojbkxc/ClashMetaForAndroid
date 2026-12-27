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
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.design.model.VisibleRouteLoad
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.design.util.showExceptionToast
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.delay
import kotlinx.coroutines.Job
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.channels.Channel

class ProxyActivity : BaseActivity<ProxyDesign>() {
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
        unregisterReceiver(physicalNetworkChanged)
        super.onStop()
    }

    override suspend fun main() {
        // No page is usable until its group identity and effective scope are known.
        suspend fun readScope() = withClash {
            Triple(queryProxyGroupNames(uiStore.proxyExcludeNotSelectable),
                queryOverride(Clash.OverrideSlot.Session).mode, queryTunnelState().mode)
        }
        fun closeUnreadablePage() {
            android.widget.Toast.makeText(this, DesignR.string.route_load_failed,
                android.widget.Toast.LENGTH_LONG).show()
            finish()
        }
        val (names, mode, effectiveMode) = try {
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
        var filterJob: Job? = null
        var expiryJob: Job? = null
        val selections = IntArray(names.size)

        val design = ProxyDesign(
            this,
            mode,
            effectiveMode,
            names,
            uiStore
        )

        setContentDesign(design)

        fun invalidateLoads(clearRows: Boolean = true) {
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
                        val ttl = group.proxies.asSequence().map { it.nodeFreshForMs }
                            .filter { it > 0 }.minOrNull()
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

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStop -> invalidateLoads(clearRows = false)
                        Event.ActivityStart, Event.ProfileLoaded, Event.ServiceRecreated, Event.ClashStart, Event.ClashStop -> {
                            // Broadcast observers detach in onStop; the profile/mode may have changed
                            // while this page was in the background, even if group names are identical.
                            invalidateLoads()
                            val (newNames, confirmed, actual) = try {
                                readScope()
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                closeUnreadablePage()
                                return@onReceive
                            }

                            if (newNames != names) {
                                startActivity(ProxyActivity::class.intent)

                                finish()
                            } else {
                                design.modeApplied(confirmed, actual)
                                scheduleVisible()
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
                        ProxyDesign.Request.Filter -> {
                            filterJob?.cancel()
                            filterJob = launch { design.filterRoutes() }
                        }
                        ProxyDesign.Request.RefreshNetwork, ProxyDesign.Request.ReloadAll -> {
                            invalidateLoads()
                            scheduleVisible()
                        }
                        is ProxyDesign.Request.Visit -> scheduleVisible(it.index)
                        is ProxyDesign.Request.Reload -> scheduleVisible(it.index, refresh = true)
                        is ProxyDesign.Request.Select -> {
                            val index = it.index
                            val name = it.name
                            if (!design.canSelect(index, name)) return@onReceive
                            if (states[index].now != name) {
                                try {
                                    val accepted = withClash { patchSelector(names[index], name) }
                                    if (accepted) {
                                        selections[index]++
                                        states[index].now = name
                                        design.requestRedrawVisible()
                                    } else {
                                        design.showToast(DesignR.string.proxy_selection_stale, ToastDuration.Short)
                                        design.requests.trySend(ProxyDesign.Request.Reload(index))
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    design.showExceptionToast(error)
                                }
                            }
                        }
                        is ProxyDesign.Request.ManualTest -> {
                            val test = it
                            val index = test.index
                            if (!design.canActOnGroup(index)) {
                                design.finishUrlTest(index)
                                return@onReceive
                            }
                            val routeHealth = test is ProxyDesign.Request.ManualTest.RouteHealth
                            launch {
                                val progress = launch {
                                    while (!routeHealth && isActive) {
                                        delay(1500)
                                        if (activityStarted && design.visibleGroup == index && !loadGate.isPending(index)) {
                                            design.requests.trySend(ProxyDesign.Request.Reload(index))
                                        }
                                    }
                                }
                                try {
                                    withClash {
                                        when (test) {
                                            is ProxyDesign.Request.ManualTest.RouteHealth -> healthCheck(names[index])
                                            is ProxyDesign.Request.ManualTest.Direct -> retestNode(names[index], test.nodeId.orEmpty())
                                        }
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    val hint = when (error.message) {
                                        "node_test_recent" -> DesignR.string.node_test_recent
                                        "node_changed" -> DesignR.string.node_test_changed
                                        "node_batch_busy" -> DesignR.string.node_test_busy
                                        else -> null
                                    }
                                    if (hint != null) design.showToast(hint, ToastDuration.Short) else design.showExceptionToast(error)
                                } finally {
                                    progress.cancel()
                                    if (isActive) {
                                        design.finishUrlTest(index)
                                        design.requests.trySend(ProxyDesign.Request.Reload(index))
                                    }
                                }
                            }
                        }
                        is ProxyDesign.Request.PatchMode -> {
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