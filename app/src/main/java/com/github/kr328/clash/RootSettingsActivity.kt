package com.github.kr328.clash

import com.github.kr328.clash.design.RootSettingsDesign
import com.github.kr328.clash.design.RootSettingsDesign.Feature
import com.github.kr328.clash.design.RootSettingsDesign.Request
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.root.RootHelper
import com.github.kr328.clash.service.store.ServiceStore
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withContext
import kotlin.coroutines.resume
import com.github.kr328.clash.design.R as DesignR

class RootSettingsActivity : BaseActivity<RootSettingsDesign>() {
    override suspend fun main() {
        val srvStore = ServiceStore(this)
        RootHelper.initAppUid(applicationInfo.uid)
        // Viewing this page can only reuse an existing live session. It never requests one.
        val design = RootSettingsDesign(this, readState(srvStore))
        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    if (it == Event.ActivityStart || it == Event.ClashStart || it == Event.ClashStop) {
                        design.refreshState(readState(srvStore))
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        Request.RequestRoot -> {
                            if (!activityStarted || isFinishing || isDestroyed) {
                                design.updateState(readState(srvStore))
                                return@onReceive
                            }
                            design.showToast(DesignR.string.root_requesting, ToastDuration.Short)
                            withContext(Dispatchers.IO) { RootHelper.requestRoot() }
                            val state = readState(srvStore)
                            design.updateState(state)
                            val granted = state.authorized
                            design.showToast(
                                if (granted) DesignR.string.root_session_granted else DesignR.string.root_session_not_granted,
                                if (granted) ToastDuration.Short else ToastDuration.Long,
                            )
                        }
                        is Request.SetFeature -> {
                            setFeature(design, srvStore, it)
                            design.updateState(readState(srvStore))
                        }
                        Request.ClearAllRules -> {
                            if (hasRoot() && confirm(DesignR.string.root_clear_confirm)) {
                                val cleanupRequested = withContext(Dispatchers.IO) {
                                    if (!RootHelper.isRootAvailable()) return@withContext false
                                    RootHelper.clearAllRules()
                                    if (!RootHelper.isRootAvailable()) return@withContext false
                                    srvStore.rootTransparentProxy = false
                                    srvStore.rootLockBackground = false
                                    srvStore.rootDnsHijack = false
                                    true
                                }
                                if (cleanupRequested) {
                                    design.showToast(DesignR.string.root_cleanup_requested, ToastDuration.Long)
                                } else {
                                    design.showToast(DesignR.string.root_session_lost, ToastDuration.Long)
                                }
                            }
                            design.updateState(readState(srvStore))
                        }
                    }
                }
            }
        }
    }

    private suspend fun setFeature(design: RootSettingsDesign, store: ServiceStore, request: Request.SetFeature) {
        if (!activityStarted || isFinishing || isDestroyed) return
        if (!hasRoot()) {
            design.showToast(DesignR.string.root_session_lost, ToastDuration.Long)
            return
        }
        if (request.enabled && !confirm(DesignR.string.root_warning_message)) return
        if (!hasRoot()) {
            design.showToast(DesignR.string.root_session_lost, ToastDuration.Long)
            return
        }

        val success = withContext(Dispatchers.IO) {
            val operationAccepted = if (request.enabled) {
                when (request.feature) {
                    Feature.TransparentProxy -> RootHelper.applyTransparentProxy().first
                    Feature.LockBackground -> RootHelper.applyLockBackground().first
                    Feature.DnsHijack -> RootHelper.applyDnsHijack().first
                }
            } else {
                when (request.feature) {
                    Feature.TransparentProxy -> RootHelper.clearTransparentProxyRules()
                    Feature.LockBackground -> RootHelper.clearLockBackgroundRules()
                    Feature.DnsHijack -> RootHelper.clearDnsHijackRules()
                }
                // Cleanup commands are best-effort; a lost session never changes saved intent.
                RootHelper.isRootAvailable()
            }
            if (!operationAccepted || !RootHelper.isRootAvailable()) return@withContext false
            when (request.feature) {
                Feature.TransparentProxy -> store.rootTransparentProxy = request.enabled
                Feature.LockBackground -> store.rootLockBackground = request.enabled
                Feature.DnsHijack -> store.rootDnsHijack = request.enabled
            }
            true
        }
        val authorized = hasRoot()
        if (!success) {
            design.showToast(
                if (!authorized) DesignR.string.root_session_lost else DesignR.string.root_feature_unavailable,
                ToastDuration.Long,
            )
            return
        }
        design.showToast(
            if (request.enabled) DesignR.string.root_apply_success else DesignR.string.root_cleanup_requested,
            if (request.enabled) ToastDuration.Short else ToastDuration.Long,
        )
    }

    private suspend fun readState(store: ServiceStore): RootSettingsDesign.State =
        withContext(Dispatchers.IO) {
            RootSettingsDesign.State(
                authorized = RootHelper.isRootAvailable(),
                enabled = buildSet {
                    if (store.rootTransparentProxy) add(Feature.TransparentProxy)
                    if (store.rootLockBackground) add(Feature.LockBackground)
                    if (store.rootDnsHijack) add(Feature.DnsHijack)
                },
            )
        }

    private suspend fun hasRoot(): Boolean =
        withContext(Dispatchers.IO) { RootHelper.isRootAvailable() }

    private suspend fun confirm(message: Int): Boolean {
        if (!activityStarted || isFinishing || isDestroyed) return false
        return suspendCancellableCoroutine { cont ->
            val dialog = MaterialAlertDialogBuilder(this)
                .setTitle(DesignR.string.root_warning_title)
                .setMessage(message)
                .setPositiveButton(DesignR.string.btn_ok) { _, _ -> if (cont.isActive) cont.resume(true) }
                .setNegativeButton(DesignR.string.btn_cancel) { _, _ -> if (cont.isActive) cont.resume(false) }
                .create()
            dialog.setOnDismissListener {
                if (cont.isActive) cont.resume(false)
            }
            cont.invokeOnCancellation { runOnUiThread { dialog.dismiss() } }
            dialog.show()
        }
    }
}
