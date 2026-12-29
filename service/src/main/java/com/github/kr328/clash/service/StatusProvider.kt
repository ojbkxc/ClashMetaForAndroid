package com.github.kr328.clash.service

import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Bundle
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.core.Clash

class StatusProvider : ContentProvider() {
    override fun call(method: String, arg: String?, extras: Bundle?): Bundle? {
        return when (method) {
            METHOD_CURRENT_PROFILE -> {
                readiness.readySnapshot()?.let { snapshot ->
                    val (owner, name, tunIpv6) = snapshot
                    Bundle().apply {
                        putString("name", name)
                        putLong(KEY_READY_GENERATION, snapshot.generation)
                        // Profile readiness for TunService follows successful VPN establish
                        // and native attachment; an ordinary ClashService never owns a TUN.
                        when (owner) {
                            is TunService -> {
                                putBoolean(KEY_TUN, true)
                                tunIpv6?.let { putBoolean(KEY_TUN_IPV6, it) }
                            }
                            is ClashService -> putBoolean(KEY_TUN, false)
                            else -> Unit
                        }
                    }
                }
            }
            METHOD_CLEAR_NETWORK_DIAGNOSTICS -> Bundle().apply {
                // This provider is private to the app. Clearing diagnostics
                // must not start a VPN or change any connection settings.
                putBoolean(KEY_CLEARED, runCatching { Clash.clearNetworkDiagnostics() }.isSuccess)
            }
            else -> super.call(method, arg, extras)
        }
    }

    override fun insert(uri: Uri, values: ContentValues?): Uri? {
        throw IllegalArgumentException("Stub!")
    }

    override fun query(
        uri: Uri,
        projection: Array<out String>?,
        selection: String?,
        selectionArgs: Array<out String>?,
        sortOrder: String?
    ): Cursor? {
        throw IllegalArgumentException("Stub!")
    }

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<out String>?
    ): Int {
        throw IllegalArgumentException("Stub!")
    }

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<out String>?): Int {
        throw IllegalArgumentException("Stub!")
    }

    override fun getType(uri: Uri): String? {
        throw IllegalArgumentException("Stub!")
    }

    override fun onCreate(): Boolean {
        return true
    }

    companion object {
        const val METHOD_CURRENT_PROFILE = "currentProfile"
        const val KEY_TUN = "tun"
        const val KEY_TUN_IPV6 = "tunIpv6"
        const val KEY_READY_GENERATION = "readyGeneration"
        const val METHOD_CLEAR_NETWORK_DIAGNOSTICS = "clearNetworkDiagnostics"
        const val KEY_CLEARED = "cleared"

        private const val CLASH_SERVICE_RUNNING_FILE = "service_running.lock"

        private val readiness = ServiceReadiness()

        internal fun claim(owner: Any): Boolean =
            readiness.begin(owner) { shouldStartClashOnBoot = false }

        internal fun tunAttached(owner: TunService, ipv6: Boolean) =
            readiness.tunAttached(owner, ipv6)

        internal fun profileLoaded(owner: Any, name: String, notify: (first: Boolean) -> Unit) =
            readiness.loaded(owner, name) { first ->
                // A mere startup claim does not prove VPN readiness. Restore
                // only a previously successful, not explicitly stopped session.
                if (owner is TunService) shouldStartClashOnBoot = true
                notify(first)
            }

        internal fun profileInvalidated(owner: Any) =
            readiness.invalidateProfile(owner) { shouldStartClashOnBoot = false }

        internal fun quiesce(owner: Any, clearRestartPreference: Boolean = false) =
            readiness.quiesce(owner) {
                if (clearRestartPreference) shouldStartClashOnBoot = false
            }

        internal fun release(
            owner: Any,
            clearRestartPreference: Boolean = true,
            notify: () -> Unit,
        ): Boolean = readiness.end(owner) {
            if (clearRestartPreference) shouldStartClashOnBoot = false
            notify()
        }

        var shouldStartClashOnBoot: Boolean
            get() = Global.application.filesDir.resolve(CLASH_SERVICE_RUNNING_FILE).exists()
            set(value) {
                Global.application.filesDir.resolve(CLASH_SERVICE_RUNNING_FILE).apply {
                    if (value)
                        createNewFile()
                    else
                        delete()
                }
            }
        // Read from the :background process, including startup/teardown owners.
        val hasServiceOwner: Boolean get() = readiness.hasOwner()
        internal fun readyGeneration(): Long? = readiness.readySnapshot()?.generation
        val currentProfile: String? get() = readiness.currentProfile()
    }
}