package com.github.kr328.clash

import android.Manifest.permission.INTERNET
import android.content.ClipData
import android.content.ClipboardManager
import android.content.pm.ApplicationInfo
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.widget.Toast
import androidx.core.content.getSystemService
import com.github.kr328.clash.design.AccessControlDesign
import com.github.kr328.clash.design.dialog.withModelProgressBar
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.model.AppInfo
import com.github.kr328.clash.design.util.toAppInfo
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.util.startClashService
import com.github.kr328.clash.util.stopClashService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

class AccessControlActivity : BaseActivity<AccessControlDesign>() {
    private var saving = false
    override fun finish() {
        if (!saving) super.finish()
    }

    override suspend fun main() {
        val service = ServiceStore(this)

        val (initial, mode) = withContext(Dispatchers.IO) {
            service.accessControlPackages.toSet() to service.accessControlMode
        }

        val selected = initial.toMutableSet()
        val design = AccessControlDesign(this, uiStore, selected, mode)

        setContentDesign(design)

        var closing = false
        suspend fun saveAndReconnect() {
            if (closing || !activityStarted || isFinishing || isDestroyed) return
            val chosen = design.mode
            val edited = selected.toSet()
            val needsReconnect = withContext(Dispatchers.IO + kotlinx.coroutines.NonCancellable) {
                val previousMode = service.accessControlMode
                val latest = service.accessControlPackages
                val merged = AccessControlSelection.merge(initial, edited, latest)
                if (previousMode == chosen && merged == latest) return@withContext false
                check(service.saveAppRouting(chosen, merged)) { "App routing could not be saved" }
                check(service.accessControlMode == chosen && service.accessControlPackages == merged) {
                    "App routing could not be verified"
                }
                AccessControlSelection.needsReconnect(previousMode, chosen, latest, merged)
            }
            // Persistence is verified. A service failure only requires manual reconnect.
            val feedback = try {
                when {
                    !needsReconnect -> DesignR.string.app_vpn_scope_confirmed
                    !clashRunning -> DesignR.string.app_vpn_scope_saved
                    else -> {
                        stopClashService()
                        val stopped = withTimeoutOrNull(5_000L) {
                            while (clashRunning) delay(100)
                            true
                        } == true
                        if (stopped && activityStarted && !isFinishing && !isDestroyed &&
                            startClashService() == null
                        ) DesignR.string.app_vpn_scope_restart_requested
                        else DesignR.string.acl_reconnect_needed
                    }
                }
            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                throw cancelled
            } catch (_: RuntimeException) {
                DesignR.string.acl_reconnect_needed
            }
            if (activityStarted && !isFinishing && !isDestroyed) {
                val duration = if (feedback == DesignR.string.acl_reconnect_needed) Toast.LENGTH_LONG else Toast.LENGTH_SHORT
                Toast.makeText(this, feedback, duration).show()
            }
            closing = true
        }

        design.requests.send(AccessControlDesign.Request.ReloadApps)

        while (isActive) {
            select<Unit> {
                events.onReceive {

                }
                design.requests.onReceive {
                    when (it) {
                        AccessControlDesign.Request.Apply -> {
                            if (closing || saving) return@onReceive
                            saving = true
                            try {
                                withModelProgressBar {
                                    configure {
                                        isIndeterminate = true
                                        text = getString(DesignR.string.app_vpn_scope_apply)
                                    }
                                    saveAndReconnect()
                                }
                            } catch (cancelled: kotlinx.coroutines.CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                design.showToast(DesignR.string.app_vpn_scope_save_failed, ToastDuration.Long)
                            } finally {
                                saving = false
                            }
                            if (closing) finish()
                        }
                        AccessControlDesign.Request.ReloadApps -> {
                            design.patchApps(loadApps(selected.toSet()))
                        }

                        AccessControlDesign.Request.SelectAll,
                        AccessControlDesign.Request.SelectNone,
                        AccessControlDesign.Request.SelectInvert -> {
                            val action = when (it) {
                                AccessControlDesign.Request.SelectAll -> AccessControlSelection.Edit.All
                                AccessControlDesign.Request.SelectNone -> AccessControlSelection.Edit.None
                                else -> AccessControlSelection.Edit.Invert
                            }
                            AccessControlSelection.edit(selected, design.apps.map(AppInfo::packageName).toSet(), action)
                            design.rebindAll()
                        }

                        AccessControlDesign.Request.Import -> {
                            val data = getSystemService<ClipboardManager>()?.primaryClip
                            val text = data?.takeIf { clip -> clip.itemCount > 0 }?.getItemAt(0)?.text
                            if (AccessControlSelection.importText(selected, design.apps.map(AppInfo::packageName).toSet(), text)) {
                                design.rebindAll()
                            } else {
                                design.showToast(DesignR.string.acl_import_no_match, ToastDuration.Short)
                            }
                        }

                        AccessControlDesign.Request.Export -> {
                            val clipboard = getSystemService<ClipboardManager>()

                            val data = ClipData.newPlainText(
                                "packages",
                                selected.joinToString("\n")
                            )

                            clipboard?.setPrimaryClip(data)
                        }
                    }
                }
            }
        }
    }

    private suspend fun loadApps(selected: Set<String>): List<AppInfo> =
        withContext(Dispatchers.IO) {
            val reverse = uiStore.accessControlReverse
            val sort = uiStore.accessControlSort
            val systemApp = uiStore.accessControlSystemApp

            val base = compareByDescending<AppInfo> { it.packageName in selected }
            val comparator = if (reverse) base.thenDescending(sort) else base.then(sort)

            val pm = packageManager
            val packages = pm.getInstalledPackages(PackageManager.GET_PERMISSIONS)

            packages.asSequence()
                .filter {
                    it.packageName != packageName
                }
                .filter {
                    it.applicationInfo != null
                }
                .filter {
                    it.requestedPermissions?.contains(INTERNET) == true || it.applicationInfo!!.uid < android.os.Process.FIRST_APPLICATION_UID
                }
                .filter {
                    systemApp || !it.isSystemApp
                }
                .map {
                    it.toAppInfo(pm)
                }
                .sortedWith(comparator)
                .toList()
        }

    private val PackageInfo.isSystemApp: Boolean
        get() {
            return applicationInfo?.flags?.and(ApplicationInfo.FLAG_SYSTEM) != 0
        }
}