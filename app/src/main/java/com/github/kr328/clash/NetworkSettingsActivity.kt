package com.github.kr328.clash

import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.NetworkSettingsDesign
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.service.store.ServiceStore
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class NetworkSettingsActivity : BaseActivity<NetworkSettingsDesign>() {
    override suspend fun main() {
        val running = clashRunning
        val tunIpv6 = if (running) withContext(Dispatchers.IO) {
            StatusClient(this@NetworkSettingsActivity).currentStatus()?.tunIpv6
        } else null

        val store = ServiceStore(this)
        suspend fun savedMode(): AccessControlMode? = withContext(Dispatchers.IO) {
            try {
                store.accessControlMode
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: RuntimeException) {
                null
            }
        }
        val design = NetworkSettingsDesign(
            this,
            store,
            running,
            tunIpv6,
            rust = Clash.isRust,
            savedAppMode = savedMode(),
        )

        setContentDesign(design)

        var refreshScope = false
        var repairing = false
        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStop -> refreshScope = true
                        Event.ActivityStart -> if (refreshScope) {
                            refreshScope = false
                            design.showAppScope(savedMode())
                        }
                        Event.ClashStart, Event.ClashStop, Event.ServiceRecreated ->
                            recreate()
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    if (!activityStarted || isFinishing || isDestroyed || repairing) return@onReceive
                    when (it) {
                        NetworkSettingsDesign.Request.StartAccessControlList ->
                            startActivity(AccessControlActivity::class.intent)
                        NetworkSettingsDesign.Request.RepairNetwork -> {
                            if (!Clash.isRust || clashRunning) return@onReceive
                            MaterialAlertDialogBuilder(this@NetworkSettingsActivity)
                                .setTitle(DesignR.string.rust_network_repair)
                                .setMessage(DesignR.string.rust_network_changes)
                                .setNegativeButton(android.R.string.cancel, null)
                                .setPositiveButton(DesignR.string.rust_network_apply) { _, _ ->
                                    launch {
                                        if (!activityStarted || clashRunning) return@launch
                                        if (isFinishing || isDestroyed || repairing) return@launch
                                        repairing = true
                                        val repaired = try {
                                            withContext(Dispatchers.IO) {
                                                verifyRustNetworkRepair(
                                                    write = { store.repairRustNetwork() },
                                                    needsRepair = { store.needsRustNetworkRepair },
                                                )
                                            }
                                        } finally {
                                            repairing = false
                                        }
                                        if (isFinishing || isDestroyed) return@launch
                                        if (repaired) recreate()
                                        else design.showToast(DesignR.string.rust_network_failed, ToastDuration.Long)
                                    }
                                }.show()
                        }
                    }
                }
            }
        }
    }
}

internal fun verifyRustNetworkRepair(write: () -> Boolean, needsRepair: () -> Boolean): Boolean =
    try {
        write() && !needsRepair()
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: RuntimeException) {
        false
    }
