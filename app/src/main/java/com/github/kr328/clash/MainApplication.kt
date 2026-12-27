package com.github.kr328.clash

import android.app.Application
import android.content.Context
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.compat.currentProcessName
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.util.sendServiceRecreated
import com.github.kr328.clash.v2board.ConfigManager
import com.github.kr328.clash.v2board.SyncLog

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
            BuildConfig.V2BOARD_API_MAP,
        )

        // Initialize sync log file
        SyncLog.init(this)

        val processName = currentProcessName

        Log.d("Process $processName started")

        if (processName == packageName) {
            Remote.launch()
        } else {
            sendServiceRecreated()
        }
    }

    fun finalize() {
        Global.destroy()
    }
}
