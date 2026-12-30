package com.github.kr328.clash

import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.remote.StatusClient
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.launch
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import com.github.kr328.clash.design.NetworkSettingsDesign
import com.github.kr328.clash.service.store.ServiceStore
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select

class NetworkSettingsActivity : BaseActivity<NetworkSettingsDesign>() {
    override suspend fun main() {
        val running = clashRunning
        val tunIpv6 = if (running) withContext(Dispatchers.IO) {
            StatusClient(this@NetworkSettingsActivity).currentStatus()?.tunIpv6
        } else null

        val store = ServiceStore(this)
        val design = NetworkSettingsDesign(
            this,
            store,
            running,
            tunIpv6,
            rust = Clash.isRust,
        )

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ClashStart, Event.ClashStop, Event.ServiceRecreated ->
                            recreate()
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        NetworkSettingsDesign.Request.StartAccessControlList ->
                            startActivity(AccessControlActivity::class.intent)
                        NetworkSettingsDesign.Request.RepairNetwork -> {
                            if (!Clash.isRust || clashRunning || !activityStarted) return@onReceive
                            MaterialAlertDialogBuilder(this@NetworkSettingsActivity)
                                .setTitle(DesignR.string.rust_network_repair)
                                .setMessage(DesignR.string.rust_network_changes)
                                .setNegativeButton(android.R.string.cancel, null)
                                .setPositiveButton(DesignR.string.rust_network_apply) { _, _ ->
                                    launch {
                                        if (!activityStarted || clashRunning) return@launch
                                        val repaired = withContext(Dispatchers.IO) { store.repairRustNetwork() }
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
