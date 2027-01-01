package com.github.kr328.clash.service

import android.content.Context
import java.io.File

/** Legacy installation-wide marker retained for existing callers and data.
 * Cold foreground auto-start is now process-scoped in the app's StartupConnectionClaim.
 * This marker does not authorize VPN consent or automatic startup. */
object RustFirstConnection {
    private fun marker(context: Context) = FirstConnectionMarker(
        File(context.filesDir, "rust-first-connection.attempted")
    ) {
        if (BuildConfig.CORE_ENGINE != "rust") false else runCatching {
            @Suppress("DEPRECATION")
            val info = context.packageManager.getPackageInfo(context.packageName, 0)
            isFreshInstall(info.firstInstallTime, info.lastUpdateTime)
        }.getOrDefault(false)
    }
    fun available(context: Context): Boolean = marker(context).available()
    fun claim(context: Context): Boolean = marker(context).claim()
    fun suppress(context: Context) {
        if (BuildConfig.CORE_ENGINE == "rust") marker(context).suppress()
    }
}
