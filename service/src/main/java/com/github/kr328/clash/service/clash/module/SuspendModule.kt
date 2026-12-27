package com.github.kr328.clash.service.clash.module

import android.app.Service
import android.content.Intent
import android.os.PowerManager
import androidx.core.content.getSystemService
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import kotlinx.coroutines.NonCancellable
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.withContext

class SuspendModule(service: Service) : Module<Unit>(service) {
    override suspend fun run() {
        val powerManager = service.getSystemService<PowerManager>()
        val screenToggle = receiveBroadcast(requireSelf = false, capacity = Channel.CONFLATED) {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_SCREEN_OFF)
        }
        var suspended: Boolean? = null

        fun setSuspended(next: Boolean) {
            if (suspended == next) return
            Clash.suspendCore(next)
            suspended = next
            Log.d(if (next) "Clash suspended" else "Clash resumed")
        }

        try {
            setSuspended(powerManager?.isInteractive == false)
            for (event in screenToggle) {
                val next = when (event.action) {
                    Intent.ACTION_SCREEN_ON -> false
                    Intent.ACTION_SCREEN_OFF -> true
                    else -> continue
                }
                // Recheck the platform state; a queued broadcast can predate another toggle.
                setSuspended(powerManager?.isInteractive?.not() ?: next)
            }
        } finally {
            withContext(NonCancellable) {
                setSuspended(false)
            }
        }
    }
}
