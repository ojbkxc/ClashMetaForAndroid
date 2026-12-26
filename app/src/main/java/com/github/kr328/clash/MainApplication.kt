package com.github.kr328.clash

import android.app.Application
import android.content.Context
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.compat.currentProcessName
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.util.sendServiceRecreated
import com.github.kr328.clash.util.clashDir
import com.github.kr328.clash.v2board.ConfigManager
import com.github.kr328.clash.v2board.SyncLog
import java.io.File
import java.io.FileOutputStream

@Suppress("unused")
class MainApplication : Application() {

    override fun attachBaseContext(base: Context?) {
        super.attachBaseContext(base)

        Global.init(this)
    }

    override fun onCreate() {
        super.onCreate()

        ConfigManager.init(
            this,
            BuildConfig.V2BOARD_URL,
            BuildConfig.V2BOARD_DOMAINS,
            BuildConfig.V2BOARD_SYNC_INTERVAL,
            BuildConfig.V2BOARD_APP_NAME,
        )

        // Initialize sync log file
        SyncLog.init(this)

        val processName = currentProcessName

        Log.d("Process $processName started")

        if (processName == packageName) {
            // Extract geo databases off the main thread in the primary process only
            // using atomic temp-file rename to avoid blocking cold start or dual-process races.
            Thread({
                extractGeoFiles()
            }, "geo-extract").apply {
                isDaemon = true
                start()
            }
            Remote.launch()
        } else {
            sendServiceRecreated()
        }
    }

    private fun extractGeoFiles() {
        try {
            clashDir.mkdirs()

            val updateDate = packageManager.getPackageInfo(packageName, 0).lastUpdateTime
            extractAssetAtomically("geoip.metadb", File(clashDir, "geoip.metadb"), updateDate)
            extractAssetAtomically("geosite.dat", File(clashDir, "geosite.dat"), updateDate)
        } catch (e: Exception) {
            Log.w("Failed to extract geo files: ${e.message}", e)
        }
    }

    private fun extractAssetAtomically(assetName: String, target: File, updateDate: Long) {
        if (target.exists() && target.lastModified() >= updateDate && target.length() > 0L) {
            return
        }
        val tmp = File(target.parentFile, "$assetName.tmp.${android.os.Process.myPid()}")
        try {
            assets.open(assetName).use { input ->
                FileOutputStream(tmp).use { output ->
                    input.copyTo(output)
                    output.fd.sync()
                }
            }
            if (!tmp.renameTo(target)) {
                tmp.copyTo(target, overwrite = true)
                tmp.delete()
            }
        } catch (e: Exception) {
            tmp.delete()
            throw e
        }
    }

    fun finalize() {
        Global.destroy()
    }
}
