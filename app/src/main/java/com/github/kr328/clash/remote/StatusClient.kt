package com.github.kr328.clash.remote

import android.content.Context
import android.net.Uri
import com.github.kr328.clash.common.constants.Authorities
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.service.StatusProvider

class StatusClient(private val context: Context) {
    private val uri: Uri
        get() {
            return Uri.Builder()
                .scheme("content")
                .authority(Authorities.STATUS_PROVIDER)
                .build()
        }

    data class ReadyStatus(val name: String, val tun: Boolean?, val tunIpv6: Boolean? = null, val generation: Long? = null)

    fun currentProfile(): String? = currentStatus()?.name

    fun clearNetworkDiagnostics(): Boolean = runCatching {
        context.contentResolver.call(uri, StatusProvider.METHOD_CLEAR_NETWORK_DIAGNOSTICS, null, null)
            ?.getBoolean(StatusProvider.KEY_CLEARED, false) == true
    }.getOrDefault(false)

    fun currentStatus(): ReadyStatus? {
        return try {
            val result = context.contentResolver.call(
                uri,
                StatusProvider.METHOD_CURRENT_PROFILE,
                null,
                null
            )

            result?.getString("name")?.let { name ->
                val tun = result.takeIf { it.containsKey(StatusProvider.KEY_TUN) }
                    ?.getBoolean(StatusProvider.KEY_TUN)
                ReadyStatus(name, tun, result.takeIf { tun == true && it.containsKey(StatusProvider.KEY_TUN_IPV6) }
                    ?.getBoolean(StatusProvider.KEY_TUN_IPV6),
                    result.getLong(StatusProvider.KEY_READY_GENERATION, 0L).takeIf { it > 0L })
            }
        } catch (e: Exception) {
            Log.w("Query current profile: $e", e)

            null
        }
    }
}