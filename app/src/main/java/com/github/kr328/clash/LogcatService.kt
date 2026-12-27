package com.github.kr328.clash

import android.app.PendingIntent
import android.app.Service
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.content.ServiceConnection
import android.os.Binder
import android.os.IBinder
import android.os.IInterface
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import com.github.kr328.clash.common.compat.getColorCompat
import com.github.kr328.clash.common.compat.pendingIntentFlags
import com.github.kr328.clash.common.compat.startForegroundCompat
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.log.LogcatCache
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.log.LogcatWriter
import com.github.kr328.clash.service.RemoteService
import com.github.kr328.clash.service.remote.ILogObserver
import com.github.kr328.clash.service.remote.IRemoteService
import com.github.kr328.clash.service.remote.unwrap
import com.github.kr328.clash.util.logsDir
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import java.util.*

class LogcatService : Service(), CoroutineScope by CoroutineScope(Dispatchers.Default), IInterface {
    private val cache = LogcatCache()
    private var remoteBound = false
    @Volatile var captureEnded: Boolean = false
        private set

    private val connection = object : ServiceConnection {
        override fun onServiceDisconnected(name: ComponentName?) {
            captureEnded = true
            stopSelf()
        }

        override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
            if (service == null) { captureEnded = true; stopSelf() }
            else startObserver(service)
        }
    }

    override fun onCreate() {
        super.onCreate()

        running = true

        createNotificationChannel()

        showNotification()

        remoteBound = bindService(RemoteService::class.intent, connection, Context.BIND_AUTO_CREATE)
        if (!remoteBound) { captureEnded = true; stopSelf() }
    }

    override fun onDestroy() {
        cancel()

        if (remoteBound) runCatching { unbindService(connection) }

        stopForeground(true)

        running = false

        super.onDestroy()
    }

    override fun onBind(intent: Intent?): IBinder {
        return this.asBinder()
    }

    override fun asBinder(): IBinder {
        return object : Binder() {
            override fun queryLocalInterface(descriptor: String): IInterface {
                return this@LogcatService
            }
        }
    }

    suspend fun snapshot(since: Long): LogcatCache.Snapshot? {
        return cache.snapshot(since)
    }

    private fun startObserver(binder: IBinder) {
        if (!binder.isBinderAlive) {
            captureEnded = true
            return stopSelf()
        }

        launch(Dispatchers.IO) {
            val service = try {
                binder.unwrap(IRemoteService::class).clash()
            } catch (e: Exception) {
                captureEnded = true
                stopSelf()
                return@launch
            }
            val channel = Channel<LogMessage>(CACHE_CAPACITY)
            val dropped = java.util.concurrent.atomic.AtomicInteger(0)

            try {
                logsDir.mkdirs()

                LogcatWriter(this@LogcatService).use {
                    val observer = object : ILogObserver {
                        override fun newItem(log: LogMessage) {
                            if (!channel.trySend(log).isSuccess) dropped.incrementAndGet()
                        }
                    }

                    service.setLogObserver(observer)

                    while (isActive) {
                        val raw = channel.receive()
                        val lost = dropped.getAndSet(0)
                        if (lost > 0) {
                            val note = LogMessage(level = LogMessage.Level.Warning, message = "Log buffer overflow: $lost messages dropped", time = raw.time)
                            it.appendMessage(note)
                            cache.append(note)
                        }
                        val msg = raw.copy(message = LogPrivacy.redact(raw.message))
                        it.appendMessage(msg)
                        cache.append(msg)
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                Log.e("Log capture failed")
            } finally {
                captureEnded = true
                withContext(NonCancellable) {
                    if (binder.isBinderAlive) {
                        runCatching { service.setLogObserver(null) }
                    }

                    stopSelf()
                }
            }
        }
    }

    private fun createNotificationChannel() {
        NotificationManagerCompat.from(this)
            .createNotificationChannel(
                NotificationChannelCompat.Builder(
                    CHANNEL_ID,
                    NotificationManagerCompat.IMPORTANCE_DEFAULT
                ).setName(getString(com.github.kr328.clash.design.R.string.clash_logcat)).build()
            )
    }

    private fun showNotification() {
        val notification = NotificationCompat
            .Builder(this, CHANNEL_ID)
            .setSmallIcon(com.github.kr328.clash.service.R.drawable.ic_logo_service)
            .setColor(getColorCompat(com.github.kr328.clash.design.R.color.color_clash_light))
            .setContentTitle(getString(com.github.kr328.clash.design.R.string.clash_logcat))
            .setContentText(getString(com.github.kr328.clash.design.R.string.running))
            .setContentIntent(
                PendingIntent.getActivity(
                    this,
                    R.id.nf_logcat_status,
                    LogcatActivity::class.intent
                        .setFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_SINGLE_TOP or Intent.FLAG_ACTIVITY_CLEAR_TOP),
                    pendingIntentFlags(PendingIntent.FLAG_UPDATE_CURRENT)
                )
            )
            .build()

        startForegroundCompat(R.id.nf_logcat_status, notification)
    }

    companion object {
        private const val CHANNEL_ID = "clash_logcat_channel"
        private const val CACHE_CAPACITY = 128

        @Volatile var running: Boolean = false
    }
}