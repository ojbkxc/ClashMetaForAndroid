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
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.model.AppInfo
import com.github.kr328.clash.design.util.toAppInfo
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.model.AccessControlMode
import com.github.kr328.clash.util.startClashService
import com.github.kr328.clash.util.stopClashService
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

class AccessControlActivity : BaseActivity<AccessControlDesign>() {
    override suspend fun main() {
        val service = ServiceStore(this)

        val (initial, mode) = withContext(Dispatchers.IO) {
            service.accessControlPackages.toSet() to service.accessControlMode
        }

        val selected = initial.toMutableSet()
        defer {
            val edited = selected.toSet()
            val changed = withContext(Dispatchers.IO) {
                val latest = service.accessControlPackages
                val merged = AccessControlSelection.merge(initial, edited, latest)
                if (merged == latest) return@withContext false
                service.accessControlPackages = merged
                true
            }
            if (changed && clashRunning && uiStore.enableVpn && service.accessControlMode != AccessControlMode.AcceptAll) {
                // Broadcast status is updated on the UI thread. A missing stop acknowledgement
                // must not trap Back forever or start a second VPN over the first.
                stopClashService()
                val stopped = withTimeoutOrNull(5_000L) {
                    while (clashRunning) delay(100)
                    true
                } == true
                val restarted = if (stopped && activityStarted && !isDestroyed) {
                    try {
                        startClashService() == null // Non-null means fresh VPN consent is required.
                    } catch (_: IllegalStateException) {
                        false
                    } catch (_: SecurityException) {
                        false
                    }
                } else false
                if (!restarted && activityStarted) {
                    Toast.makeText(this@AccessControlActivity, DesignR.string.acl_reconnect_needed, Toast.LENGTH_LONG).show()
                }
            }
        }

        val design = AccessControlDesign(this, uiStore, selected, mode)

        setContentDesign(design)

        design.requests.send(AccessControlDesign.Request.ReloadApps)

        while (isActive) {
            select<Unit> {
                events.onReceive {

                }
                design.requests.onReceive {
                    when (it) {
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