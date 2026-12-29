package com.github.kr328.clash.service.clash.module

import android.app.Service
import android.content.Intent
import android.content.pm.PackageInfo
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import java.util.concurrent.TimeUnit

class AppListCacheModule(service: Service) : Module<Unit>(service) {
    companion object {
        // A live, nonpersistent projection of the *same* package cache used by
        // the Go Android resolver. Shared-user labels are not package identity.
        @Volatile private var rankingPackages: Map<String, Int> = emptyMap()
        internal fun rankableUid(name: String): Int? = rankingPackages[name]
    }

    private fun PackageInfo.uniqueUidName(): String =
        if (sharedUserId?.isNotBlank() == true) sharedUserId!! else packageName

    private fun reload() {
        rankingPackages = emptyMap()
        val groups = service.packageManager.getInstalledPackages(0)
            .filter { it.applicationInfo != null }
            .groupBy { it.uniqueUidName() }
        val packages = groups.map { (_, v) ->
                val info = v[0]

                if (v.size == 1) {
                    // Force use package name if only one app in a single sharedUid group
                    // Example: firefox

                    info.applicationInfo!!.uid to info.packageName
                } else {
                    info.applicationInfo!!.uid to info.uniqueUidName()
                }
            }

        Clash.notifyInstalledAppsChanged(packages)
        rankingPackages = groups.values.mapNotNull { group ->
            val info = group.singleOrNull()?.takeIf { it.sharedUserId.isNullOrBlank() }
                ?: return@mapNotNull null
            info.packageName to info.applicationInfo!!.uid
        }.toMap()

        Log.d("Installed ${packages.size} packages cached")
    }

    override suspend fun run() {
        val packageChanged = receiveBroadcast(false, Channel.CONFLATED) {
            addAction(Intent.ACTION_PACKAGE_ADDED)
            addAction(Intent.ACTION_PACKAGE_REMOVED)
            addDataScheme("package")
        }

        try {
            while (true) {
                reload()

                packageChanged.receive()
                // Do not attribute a label from the old package list while
                // the existing resolver cache waits for its debounce.
                rankingPackages = emptyMap()
                delay(TimeUnit.SECONDS.toMillis(10))
            }
        } finally {
            rankingPackages = emptyMap()
        }
    }
}