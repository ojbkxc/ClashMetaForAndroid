package com.github.kr328.clash.remote

import android.content.Context
import android.content.Intent
import com.github.kr328.clash.ApkBrokenActivity
import com.github.kr328.clash.AppCrashedActivity
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.store.AppStore
import com.github.kr328.clash.util.ApplicationObserver
import com.github.kr328.clash.util.verifyApk
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext

object Remote {
    val broadcasts: Broadcasts = Broadcasts(Global.application)
    val service: Service = Service(Global.application) {
        // Do not bring a crash screen to the foreground during the background grace period.
        if (ApplicationObserver.isVisible) {
            ApplicationObserver.createdActivities.forEach { it.finish() }
            Global.application.startActivity(
                AppCrashedActivity::class.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)
            )
        }
    }

    // A rotation or quick task switch need not tear down and recreate the RPC binding.
    private const val BACKGROUND_GRACE_MS = 250L
    private var backgroundCleanup: Job? = null
    private var launched = false

    fun launch() {
        if (launched) return
        launched = true
        ApplicationObserver.attach(Global.application)

        ApplicationObserver.onVisibleChanged { visible ->
            backgroundCleanup?.cancel()
            backgroundCleanup = null
            if (visible) {
                Log.d("App becomes visible")
                broadcasts.register()
                service.bind()
            } else {
                com.github.kr328.clash.ExitIpHomeMemory.clear()
                backgroundCleanup = Global.launch(Dispatchers.Main.immediate) {
                    delay(BACKGROUND_GRACE_MS)
                    Log.d("App becomes invisible")
                    broadcasts.unregister()
                    service.unbind()
                    backgroundCleanup = null
                }
            }
        }

        Global.launch(Dispatchers.IO) {
            verifyApp()
        }
    }

    private suspend fun verifyApp() {
        val context = Global.application
        val store = AppStore(context)
        val updatedAt = getLastUpdated(context)

        if (store.updatedAt != updatedAt) {
            if (!context.verifyApk()) {
                withContext(Dispatchers.Main.immediate) {
                    ApplicationObserver.createdActivities.forEach { it.finish() }
                    context.startActivity(ApkBrokenActivity::class.intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
                }
            } else {
                store.updatedAt = updatedAt
            }
        }
    }

    private fun getLastUpdated(context: Context): Long {
        return context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime
    }
}
