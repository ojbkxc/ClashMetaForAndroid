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
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class ClashService : BaseService() {
    private val self: ClashService
        get() = this

    private var reason: String? = null

    private val runtime = clashRuntime {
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

        try {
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
        } catch (cancelled: CancellationException) {
            // Normal stop/owner teardown is not a runtime failure.
            throw cancelled
        } catch (e: Exception) {
            D.recordServiceException(D.Source.PROXY, e)
            Log.e("Create clash runtime: ${e.message}", e)

            reason = e.message
        } finally {
            withContext(NonCancellable) {
                StatusProvider.quiesce(self)
                stopSelf()
            }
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