package com.github.kr328.clash.remote

import android.app.Application
import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.os.IBinder
import android.os.SystemClock
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.service.RemoteService
import com.github.kr328.clash.service.remote.IRemoteService
import com.github.kr328.clash.service.remote.unwrap
import com.github.kr328.clash.util.unbindServiceSilent
import java.util.concurrent.TimeUnit

class Service(private val context: Application, val crashed: () -> Unit) {
    val remote = Resource<IRemoteService>()
    private var bound = false
    private var lastCrashedAt: Long? = null

    private val connection = object : ServiceConnection {
        override fun onServiceConnected(name: ComponentName?, service: IBinder) {
            if (bound) remote.set(service.unwrap(IRemoteService::class))
        }

        override fun onServiceDisconnected(name: ComponentName?) {
            if (!bound) return
            remote.set(null)

            val now = SystemClock.elapsedRealtime()
            val lastCrashed = lastCrashedAt
            if (lastCrashed != null && now - lastCrashed < TOGGLE_CRASHED_INTERVAL) {
                unbind()
                crashed()
            } else {
                lastCrashedAt = now
            }
            Log.w("RemoteService killed or crashed")
        }
    }

    fun bind() {
        if (bound) return
        bound = try {
            context.bindService(RemoteService::class.intent, connection, Context.BIND_AUTO_CREATE)
        } catch (e: Exception) {
            Log.w("Unable to bind RemoteService", e)
            false
        }
        if (!bound) crashed()
    }

    fun unbind() {
        if (bound) {
            bound = false
            context.unbindServiceSilent(connection)
        }
        lastCrashedAt = null
        remote.set(null)
    }

    companion object {
        private val TOGGLE_CRASHED_INTERVAL = TimeUnit.SECONDS.toMillis(10)
    }
}
