package com.github.kr328.clash

import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.ProxyDesign
import com.github.kr328.clash.design.model.ProxyState
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.design.util.showExceptionToast
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withPermit

class ProxyActivity : BaseActivity<ProxyDesign>() {
    override suspend fun main() {
        val mode = withClash { queryOverride(Clash.OverrideSlot.Session).mode }
        val names = withClash { queryProxyGroupNames(uiStore.proxyExcludeNotSelectable) }
        val states = List(names.size) { ProxyState("?") }
        val unorderedStates = names.indices.map { names[it] to states[it] }.toMap()
        val reloadLock = Semaphore(10)
        var filterJob: Job? = null
        val loads = arrayOfNulls<Job>(names.size)
        val selections = IntArray(names.size)

        val design = ProxyDesign(
            this,
            mode,
            names,
            uiStore
        )

        setContentDesign(design)

        design.requests.send(ProxyDesign.Request.ReloadAll)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ProfileLoaded -> {
                            val newNames = withClash {
                                queryProxyGroupNames(uiStore.proxyExcludeNotSelectable)
                            }

                            if (newNames != names) {
                                startActivity(ProxyActivity::class.intent)

                                finish()
                            } else {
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
                        ProxyDesign.Request.Filter -> {
                            filterJob?.cancel()
                            filterJob = launch { design.filterRoutes() }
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
                            if (states[index].now != name) {
                                try {
                                    val accepted = withClash { patchSelector(names[index], name) }
                                    if (accepted) {
                                        selections[index]++
                                        states[index].now = name
                                        design.requestRedrawVisible()
                                    } else {
                                        design.requests.trySend(ProxyDesign.Request.Reload(index))
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    design.showExceptionToast(error)
                                }
                            }
                        }
                        is ProxyDesign.Request.UrlTest -> {
                            val index = it.index
                            launch {
                                try {
                                    withClash { healthCheck(names[index]) }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    design.showExceptionToast(error)
                                } finally {
                                    if (isActive) {
                                        design.finishUrlTest(index)
                                        design.requests.trySend(ProxyDesign.Request.Reload(index))
                                    }
                                }
                            }
                        }
                        is ProxyDesign.Request.PatchMode -> {
                            design.showModeSwitchTips()

                            withClash {
                                val o = queryOverride(Clash.OverrideSlot.Session)

                                o.mode = it.mode

                                patchOverride(Clash.OverrideSlot.Session, o)
                            }
                        }
                    }
                }
            }
        }
    }
}