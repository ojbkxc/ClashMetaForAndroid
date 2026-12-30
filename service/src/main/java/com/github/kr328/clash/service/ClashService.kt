package com.github.kr328.clash.service

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.content.Intent
import android.os.Binder
import android.os.IBinder
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.service.clash.clashRuntime
import com.github.kr328.clash.service.clash.module.*
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.sendClashStopped
import com.github.kr328.clash.service.util.shouldReclaimForMemoryPressure
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select

class ClashService : BaseService() {
    private val self: ClashService
        get() = this

    @Volatile private var reason: String? = null

    private val runtime = clashRuntime(onFinished = ::onRuntimeFinished) {
        try {
            val store = ServiceStore(self)

            val close = install(CloseModule(self))
            val config = install(ConfigurationModule(self))
            val network = install(NetworkObserveModule(self))

            if (store.dynamicNotification)
                install(DynamicNotificationModule(self))
            else
                install(StaticNotificationModule(self))

            install(AppListCacheModule(self))
            install(TimeZoneModule(self))
            install(SuspendModule(self))

            while (isActive) {
                val quit = select<Boolean> {
                    close.onEvent {
                        true
                    }
                    config.onEvent {
                        val stop = config.stopAfterFailure(it)
                        if (stop) reason = it.message
                        stop
                    }
                    network.onEvent {
                        false
                    }
                }

                if (quit) break
            }
        } finally {
            // Withdraw readiness before module/native cleanup begins.
            StatusProvider.quiesce(self)
        }
    }

    private fun onRuntimeFinished(failure: Exception?) {
        if (!StatusProvider.quiesce(this)) return
        try {
            if (failure != null) {
                reason = reason ?: if (BuildConfig.CORE_ENGINE == "rust") RustVpnStartIssue.runtimeReason(failure.message)
                    else failure.message ?: "Proxy runtime failed"
                D.recordServiceException(D.Source.PROXY, failure)
                Log.e("Create clash runtime failed")
            }
        } finally {
            stopSelf()
        }
    }

    override fun onCreate() {
        super.onCreate()

        if (!StatusProvider.claim(this)) return stopSelf()

        StaticNotificationModule.createNotificationChannel(this)
        StaticNotificationModule.notifyLoadingNotification(this)

        runtime.launch()
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        return START_STICKY
    }

    override fun onBind(intent: Intent?): IBinder {
        return Binder()
    }

    override fun onDestroy() {
        // A losing or stale service instance can be destroyed without
        // stopping the active VPN. Keep the journal and stop broadcast on
        // the same owner-checked release transition.
        StatusProvider.release(this) {
            D.record(D.Source.PROXY, D.Event.SERVICE_STOPPED, if (reason == null) D.Level.INFO else D.Level.WARNING)
            sendClashStopped(reason)
        }

        Log.i("ClashService destroyed: ${reason ?: "successfully"}")

        super.onDestroy()
    }

    override fun onTrimMemory(level: Int) {
        super.onTrimMemory(level)

        if (shouldReclaimForMemoryPressure(level)) runtime.requestGc()
    }
}