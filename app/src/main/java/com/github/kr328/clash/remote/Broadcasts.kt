package com.github.kr328.clash.remote

import android.app.Application
import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import com.github.kr328.clash.common.compat.registerReceiverCompat
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.constants.Permissions
import com.github.kr328.clash.common.log.Log
import java.util.UUID

class Broadcasts(private val context: Application) {
    interface Observer {
        fun onServiceRecreated()
        fun onStarted()
        fun onStopped(cause: String?)
        fun onProfileChanged()
        fun onProfileUpdateCompleted(uuid: UUID?)
        fun onProfileUpdateFailed(uuid: UUID?, reason: String?)
        fun onProfileLoaded()
    }

    var clashRunning: Boolean = false
        private set

    private var registered = false
    private val receivers = mutableSetOf<Observer>()
    private val broadcastReceiver = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (!registered || intent == null || intent.`package` != this@Broadcasts.context.packageName)
                return

            val observers = receivers.toList()
            when (intent.action) {
                Intents.ACTION_SERVICE_RECREATED -> {
                    clashRunning = false

                    observers.forEach {
                        it.onServiceRecreated()
                    }
                }
                Intents.ACTION_CLASH_STARTED -> {
                    clashRunning = true

                    observers.forEach {
                        it.onStarted()
                    }
                }
                Intents.ACTION_CLASH_STOPPED -> {
                    clashRunning = false
                    val cause = intent.getStringExtra(Intents.EXTRA_STOP_REASON)

                    observers.forEach { it.onStopped(cause) }
                }
                Intents.ACTION_PROFILE_CHANGED ->
                    observers.forEach { it.onProfileChanged() }
                Intents.ACTION_PROFILE_UPDATE_COMPLETED -> {
                    val uuid = intent.profileUuid()
                    observers.forEach { it.onProfileUpdateCompleted(uuid) }
                }
                Intents.ACTION_PROFILE_UPDATE_FAILED -> {
                    val uuid = intent.profileUuid()
                    val cause = intent.getStringExtra(Intents.EXTRA_FAIL_REASON)
                    observers.forEach { it.onProfileUpdateFailed(uuid, cause) }
                }
                Intents.ACTION_PROFILE_LOADED -> {
                    observers.forEach {
                        it.onProfileLoaded()
                    }
                }
            }
        }
    }

    fun addObserver(observer: Observer) {
        receivers.add(observer)
    }

    fun removeObserver(observer: Observer) {
        receivers.remove(observer)
    }

    fun register() {
        if (registered)
            return

        try {
            context.registerReceiverCompat(broadcastReceiver, IntentFilter().apply {
                addAction(Intents.ACTION_SERVICE_RECREATED)
                addAction(Intents.ACTION_CLASH_STARTED)
                addAction(Intents.ACTION_CLASH_STOPPED)
                addAction(Intents.ACTION_PROFILE_CHANGED)
                addAction(Intents.ACTION_PROFILE_UPDATE_COMPLETED)
                addAction(Intents.ACTION_PROFILE_UPDATE_FAILED)
                addAction(Intents.ACTION_PROFILE_LOADED)
            }, Permissions.RECEIVE_SELF_BROADCASTS)

            // Mark the receiver installed before taking a fresh status snapshot.
            registered = true
            clashRunning = StatusClient(context).currentProfile() != null
        } catch (e: Exception) {
            Log.w("Register global receiver: $e", e)
        }
    }

    fun unregister() {
        if (!registered)
            return

        try {
            context.unregisterReceiver(broadcastReceiver)
            registered = false
        } catch (_: IllegalArgumentException) {
            // The platform no longer has the receiver registered.
            registered = false
        } catch (e: Exception) {
            Log.w("Unregister global receiver: $e", e)
        }
        clashRunning = false
    }

    private fun Intent.profileUuid(): UUID? = getStringExtra(Intents.EXTRA_UUID)?.let {
        try {
            UUID.fromString(it)
        } catch (_: IllegalArgumentException) {
            null
        }
    }
}
