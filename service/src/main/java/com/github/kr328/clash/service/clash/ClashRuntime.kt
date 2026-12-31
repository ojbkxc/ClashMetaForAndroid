package com.github.kr328.clash.service.clash

import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.service.cleanupPreservingRustPrimary
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.clash.module.Module
import kotlinx.coroutines.*
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

private val globalLock = Mutex()

interface ClashRuntimeScope {
    fun <E, T : Module<E>> install(module: T): T
}

interface ClashRuntime {
    fun launch()
    fun requestGc()
}

fun CoroutineScope.clashRuntime(
    onFinished: (Exception?) -> Unit,
    block: suspend ClashRuntimeScope.() -> Unit
): ClashRuntime {
    return object : ClashRuntime {
        override fun launch() {
            launchOwnedRuntime(Dispatchers.IO, onFinished) {
                globalLock.withLock {
                    Log.d("ClashRuntime: initialize")

                    var primary: Throwable? = null
                    try {
                        Clash.reset()
                        Clash.clearOverride(Clash.OverrideSlot.Session)

                        // Modules belong to this runtime, not merely to its caller. Their
                        // finalizers (network observation, DNS, TUN) must finish before
                        // reset or a successor service can acquire the global lock.
                        coroutineScope {
                            val jobs = mutableListOf<Job>()
                            val scope = object : ClashRuntimeScope {
                                override fun <E, T : Module<E>> install(module: T): T {
                                    jobs += launch { module.execute() }
                                    return module
                                }
                            }
                            try {
                                scope.block()
                            } finally {
                                stopRuntimeModules(jobs)
                            }
                        }
                    } catch (e: Throwable) {
                        primary = e
                        throw e
                    } finally {
                        withContext(NonCancellable) {
                            cleanupPreservingRustPrimary(
                                primary, Clash.isRust,
                                { D.record(D.Source.TUN, D.Event.SERVICE_FAILED, D.Level.ERROR) },
                            ) {
                                Clash.reset()
                                Clash.clearOverride(Clash.OverrideSlot.Session)
                            }

                            Log.d("ClashRuntime: destroyed")
                        }
                    }
                }
            }
        }

        override fun requestGc() {
            Clash.forceGc()
        }
    }
}
/** Await all child finalizers even when the runtime itself was cancelled. */
internal suspend fun stopRuntimeModules(jobs: List<Job>) = withContext(NonCancellable) {
    jobs.forEach { it.cancel() }
    jobs.joinAll()
}
