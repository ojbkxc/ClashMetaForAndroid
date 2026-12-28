package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D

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
import com.github.kr328.clash.log.CoreLogPrivacy
import com.github.kr328.clash.log.LogcatWriter
import com.github.kr328.clash.log.LogFlushWindow
import com.github.kr328.clash.service.RemoteService
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.service.remote.ILogObserver
import com.github.kr328.clash.service.remote.IRemoteService
import com.github.kr328.clash.service.remote.unwrap
import com.github.kr328.clash.util.logsDir
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.selects.onTimeout
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import java.util.*

class LogcatService : Service(), CoroutineScope by CoroutineScope(Dispatchers.Default), IInterface {
    private val cache = LogcatCache()
    private var remoteBound = false
    private var observerJob: Job? = null
    @Volatile var captureActive: Boolean = false
        private set
    @Volatile var captureEnded: Boolean = false
        private set

    private val connection = object : ServiceConnection {
        override fun onServiceDisconnected(name: ComponentName?) {
            captureEnded = true
            captureActive = false
            observerJob?.cancel()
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

        // Page binding alone never starts a foreground service or a persistent
        // capture. Android destroys it when the final bound viewer leaves.
        remoteBound = bindService(RemoteService::class.intent, connection, Context.BIND_AUTO_CREATE)
        if (!remoteBound) { captureEnded = true; stopSelf() }
    }

    // Compatibility for an explicitly started capture. The new page binds only
    // and never calls stopService, so it does not terminate another started owner.
    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        createNotificationChannel()
        showNotification()
        return START_NOT_STICKY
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

    @OptIn(ExperimentalCoroutinesApi::class)
    private fun startObserver(binder: IBinder) {
        if (!binder.isBinderAlive) {
            captureEnded = true
            return stopSelf()
        }

        if (observerJob?.isActive == true || captureEnded) return
        activeObservers.incrementAndGet()
        observerJob = launch(Dispatchers.IO) {
            // Wait until a previous instance has detached before installing
            // another observer, so its async finally cannot clear the new one.
            captureLock.withLock {
                if (StatusClient(this@LogcatService).currentStatus() == null) {
                    captureEnded = true
                    stopSelf()
                    return@launch
                }
                val service = try {
                    binder.unwrap(IRemoteService::class).clash()
                } catch (e: Exception) {
                    captureEnded = true
                    stopSelf()
                    return@launch
                }
                val channel = Channel<LogMessage>(CACHE_CAPACITY)
                val dropped = java.util.concurrent.atomic.AtomicInteger(0)
                var attached = false

                try {
                    logsDir.mkdirs()

                    LogcatWriter(this@LogcatService).use {
                        val observer = object : ILogObserver {
                            override fun newItem(log: LogMessage) {
                                if (!channel.trySend(log).isSuccess) dropped.incrementAndGet()
                            }
                        }

                        service.setLogObserver(observer)
                        attached = true
                        captureActive = true
                        D.record(D.Source.CORE, D.Event.CAPTURE_STARTED)

                        val flushWindow = LogFlushWindow()
                        suspend fun append(msg: LogMessage) {
                            it.appendMessage(msg)
                            cache.append(msg)
                            val now = android.os.SystemClock.elapsedRealtime()
                            flushWindow.appended(now)
                            if (flushWindow.due(now)) {
                                it.flush()
                                flushWindow.flushed()
                            }
                        }
                        suspend fun record(raw: LogMessage) {
                            val lost = dropped.getAndSet(0)
                            if (lost > 0) append(LogMessage(level = LogMessage.Level.Warning,
                                message = "Log buffer overflow: $lost messages dropped", time = raw.time))
                            // Bound CPU work on pathological lines without outputting a partial credential.
                            val safe = if (raw.message.length > 16_384) "[Oversized log message omitted]"
                                else CoreLogPrivacy.redact(raw.message)
                            append(raw.copy(message = safe))
                        }
                        try {
                            while (isActive) {
                                val raw = if (!flushWindow.pending) channel.receive()
                                else select<LogMessage?> {
                                    channel.onReceive { it }
                                    onTimeout(flushWindow.remaining(android.os.SystemClock.elapsedRealtime())) { null }
                                }
                                if (raw == null) {
                                    it.flush()
                                    flushWindow.flushed()
                                    continue
                                }
                                record(raw)
                                if (flushWindow.due(android.os.SystemClock.elapsedRealtime())) {
                                    it.flush()
                                    flushWindow.flushed()
                                }
                            }
                        } finally {
                            // Close the input before draining: callbacks after stop
                            // cannot grow the queue. The final .use close flushes file bytes.
                            channel.close()
                            withContext(NonCancellable) {
                                while (true) {
                                    val pending = channel.tryReceive().getOrNull() ?: break
                                    record(pending)
                                }
                                val lost = dropped.getAndSet(0)
                                if (lost > 0) append(LogMessage(level = LogMessage.Level.Warning,
                                    message = "Log buffer overflow: $lost messages dropped", time = Date()))
                                it.flush()
                            }
                        }
                    }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    D.record(D.Source.CORE, D.Event.CAPTURE_FAILED, D.Level.WARNING)
                    Log.e("Log capture failed")
                } finally {
                    captureActive = false
                    captureEnded = true
                    D.record(D.Source.CORE, D.Event.CAPTURE_STOPPED)
                    withContext(NonCancellable) {
                        if (attached && binder.isBinderAlive) {
                            runCatching { service.setLogObserver(null) }
                        }

                        stopSelf()
                    }
                }
            }
        }.also { it.invokeOnCompletion { activeObservers.decrementAndGet() } }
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
        private val captureLock = Mutex()
        private val activeObservers = java.util.concurrent.atomic.AtomicInteger()
        val busy: Boolean get() = running || activeObservers.get() > 0
        private const val CHANNEL_ID = "clash_logcat_channel"
        private const val CACHE_CAPACITY = 128

        @Volatile var running: Boolean = false
    }
}