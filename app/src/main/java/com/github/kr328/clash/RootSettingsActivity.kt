package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import com.github.kr328.clash.design.RootSettingsDesign
import com.github.kr328.clash.design.RootSettingsDesign.Feature
import com.github.kr328.clash.design.RootSettingsDesign.Request
import com.github.kr328.clash.design.model.RootCleanupPolicy
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.service.root.RootHelper
import com.github.kr328.clash.service.store.ServiceStore
import com.google.android.material.dialog.MaterialAlertDialogBuilder
import kotlinx.coroutines.CancellationException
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
                    if (it == Event.ActivityStart || it == Event.ClashStart || it == Event.ClashStop || it == Event.ServiceRecreated) {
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
                            D.record(D.Source.ROOT, D.Event.ROOT_REQUEST, if (granted) D.Level.INFO else D.Level.WARNING, if (granted) 1 else 0)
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
                            if (!hasRoot()) {
                                design.showToast(DesignR.string.root_session_lost, ToastDuration.Long)
                            } else if (confirm(DesignR.string.root_clear_confirm) && activityStarted && !isFinishing && !isDestroyed) {
                                val verified = withContext(Dispatchers.IO) {
                                    if (!RootHelper.isRootAvailable()) return@withContext false
                                    srvStore.rootCleanupPending = srvStore.rootCleanupPending + Feature.entries.map { it.name }
                                    if (!RootCleanupPolicy.maySaveSwitch(checkedOperation { RootHelper.clearAllRules() })) return@withContext false
                                    srvStore.rootTransparentProxy = false
                                    srvStore.rootLockBackground = false
                                    srvStore.rootDnsHijack = false
                                    srvStore.rootCleanupPending = srvStore.rootCleanupPending - Feature.entries.map { it.name }.toSet()
                                    true
                                }
                                design.showToast(
                                    if (verified) DesignR.string.root_cleanup_verified else DesignR.string.root_cleanup_unverified,
                                    ToastDuration.Long,
                                )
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
        // Legacy transparent proxy and standalone DNS share rules. Disabling transparent
        // proxy may intentionally clean both, so disclose and confirm before mutating.
        if (!request.enabled && request.feature == Feature.TransparentProxy &&
            (store.rootDnsHijack || Feature.DnsHijack.name in store.rootCleanupPending) &&
            !confirm(DesignR.string.root_transparent_cleanup_dns_confirm)
        ) return
        if (!activityStarted || isFinishing || isDestroyed) return
        if (!hasRoot()) {
            design.showToast(DesignR.string.root_session_lost, ToastDuration.Long)
            return
        }

        val outcome = withContext(Dispatchers.IO) {
            if (request.enabled && request.feature.name in store.rootCleanupPending) return@withContext MutationOutcome.Unverified
            if (!RootHelper.isRootAvailable()) return@withContext MutationOutcome.AuthorizationLost
            // DNS rules from the legacy implementation may belong to transparent proxy.
            // Enabling DNS cannot authorize removing those rules.
            if (request.enabled && request.feature == Feature.DnsHijack &&
                (store.rootTransparentProxy || Feature.TransparentProxy.name in store.rootCleanupPending)
            ) return@withContext MutationOutcome.Refused
            val affected = if (!request.enabled && request.feature == Feature.TransparentProxy)
                setOf(Feature.TransparentProxy.name, Feature.DnsHijack.name)
            else setOf(request.feature.name)
            store.rootCleanupPending = store.rootCleanupPending + affected
            var refused = false
            val operationAccepted = checkedOperation {
                if (request.enabled) {
                    val receipt = when (request.feature) {
                        Feature.TransparentProxy -> RootHelper.applyTransparentProxy()
                        Feature.LockBackground -> RootHelper.applyLockBackground()
                        Feature.DnsHijack -> RootHelper.applyDnsHijack()
                    }
                    refused = !receipt.first && receipt.second == RootHelper.PREFLIGHT_REFUSED
                    receipt.first
                } else {
                    when (request.feature) {
                        Feature.TransparentProxy -> RootHelper.clearTransparentProxyRules()
                        Feature.LockBackground -> RootHelper.clearLockBackgroundRules()
                        Feature.DnsHijack -> RootHelper.clearDnsHijackRules()
                    }
                }
            }
            if (refused) {
                // The helper either made no writes or verified rollback. No new cleanup
                // obligation was created. Saved settings are still unchanged.
                store.rootCleanupPending = store.rootCleanupPending - affected
                return@withContext MutationOutcome.Refused
            }
            if (!RootCleanupPolicy.maySaveSwitch(operationAccepted)) return@withContext MutationOutcome.Unverified
            when (request.feature) {
                Feature.TransparentProxy -> store.rootTransparentProxy = request.enabled
                Feature.LockBackground -> store.rootLockBackground = request.enabled
                Feature.DnsHijack -> store.rootDnsHijack = request.enabled
            }
            if (!request.enabled && request.feature == Feature.TransparentProxy)
                store.rootDnsHijack = false
            store.rootCleanupPending = store.rootCleanupPending - affected
            MutationOutcome.Applied
        }
        val message = when (outcome) {
            MutationOutcome.Unverified -> DesignR.string.root_cleanup_unverified
            MutationOutcome.Refused -> DesignR.string.root_enable_refused
            MutationOutcome.AuthorizationLost -> DesignR.string.root_session_lost
            MutationOutcome.Applied -> if (request.enabled) DesignR.string.root_apply_success else DesignR.string.root_cleanup_verified
        }
        design.showToast(message,
            if (outcome == MutationOutcome.Applied && request.enabled) ToastDuration.Short else ToastDuration.Long)
    }

    private enum class MutationOutcome { Applied, Refused, AuthorizationLost, Unverified }

    private suspend fun checkedOperation(operation: suspend () -> Boolean): Boolean {
        return try {
            operation()
        } catch (e: CancellationException) {
            throw e
        } catch (_: Exception) {
            false
        }
    }

    private suspend fun readState(store: ServiceStore): RootSettingsDesign.State =
        withContext(Dispatchers.IO) {
            RootSettingsDesign.State(
                authorized = RootHelper.isRootAvailable(),
                proxyRunning = clashRunning,
                cleanupPending = Feature.entries.filter { it.name in store.rootCleanupPending }.toSet(),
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
