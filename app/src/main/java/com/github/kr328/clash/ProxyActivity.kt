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
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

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
        val states = List(names.size) { ProxyState("?") }
        val unorderedStates = names.indices.map { names[it] to states[it] }.toMap()
        val reloadLock = Semaphore(10)
        var filterJob: Job? = null
        var expiryJob: Job? = null
        val loads = arrayOfNulls<Job>(names.size)
        val selections = IntArray(names.size)

        val design = ProxyDesign(
            this,
            mode,
            effectiveMode,
            names,
            uiStore
        )

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStop -> expiryJob?.cancel()
                        Event.ActivityStart, Event.ProfileLoaded, Event.ServiceRecreated, Event.ClashStart, Event.ClashStop -> {
                            // Broadcast observers detach in onStop; the profile/mode may have changed
                            // while this page was in the background, even if group names are identical.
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
                                expiryJob?.cancel()
                                for (index in names.indices) {
                                    loads[index]?.cancel()
                                    design.invalidateGroup(index)
                                }
                                design.modeApplied(confirmed, actual)
                                design.requests.trySend(ProxyDesign.Request.ReloadAll)
                            }
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        ProxyDesign.Request.ReLaunch -> {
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
                        ProxyDesign.Request.RefreshNetwork -> {
                            expiryJob?.cancel()
                            for (index in names.indices) {
                                loads[index]?.cancel()
                                design.invalidateGroup(index)
                            }
                            if (names.isNotEmpty()) design.requests.trySend(ProxyDesign.Request.Reload(design.visibleGroup))
                        }
                        ProxyDesign.Request.ReloadAll -> {
                            val current = names.indexOf(uiStore.proxyLastGroup)
                            if (current >= 0) design.requests.trySend(ProxyDesign.Request.Reload(current))
                            names.indices.forEach { idx ->
                                if (idx != current) design.requests.trySend(ProxyDesign.Request.Reload(idx))
                            }
                        }
                        is ProxyDesign.Request.Reload -> {
                            val index = it.index
                            loads[index]?.cancel()
                            loads[index] = launch {
                                val selection = selections[index]
                                try {
                                    val group = reloadLock.withPermit {
                                        withClash { queryProxyGroup(names[index], uiStore.proxySort) }
                                    }
                                    if (index == design.visibleGroup && activityStarted) {
                                        expiryJob?.cancel()
                                        val ttl = group.proxies.asSequence().map { it.nodeFreshForMs }
                                            .filter { it > 0 }.minOrNull()
                                        if (ttl != null) expiryJob = this@ProxyActivity.launch {
                                            delay(ttl.coerceIn(1000L, 900001L))
                                            if (activityStarted && design.visibleGroup == index) {
                                                design.invalidateGroup(index)
                                                design.requests.trySend(ProxyDesign.Request.Reload(index))
                                            }
                                        }
                                    }
                                    val state = states[index]
                                    if (selection == selections[index]) state.now = group.now
                                    design.updateGroup(
                                        index,
                                        group.proxies,
                                        group.type == "Selector",
                                        state,
                                        unorderedStates
                                    )
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    design.groupLoadFailed(index)
                                    design.showExceptionToast(error)
                                }
                            }
                        }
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
                                        if (activityStarted && design.visibleGroup == index && loads[index]?.isActive != true) {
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
                                design.modeApplied(confirmed, actual)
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