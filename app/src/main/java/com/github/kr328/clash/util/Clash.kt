package com.github.kr328.clash.util

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.TunDiagnosticStage as TS
import com.github.kr328.clash.common.log.traceTunOperation

import android.content.Context
import android.content.Intent
import android.net.VpnService
import com.github.kr328.clash.common.compat.startForegroundServiceCompat
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.service.TunService
import com.github.kr328.clash.service.util.sendBroadcastSelf

/** All ordinary starts use the system VPN. An old saved enable_vpn value is
 * deliberately ignored; it must neither bypass Android consent nor start a local core. */
fun Context.startClashService(): Intent? {
    com.github.kr328.clash.service.RustFirstConnection.suppress(this)
    D.record(D.Source.TUN, D.Event.START_REQUEST)
    return dispatchVpnStart(
        prepare = {
            val permission = try {
                VpnService.prepare(this)
            } catch (error: Exception) {
                TS.PREPARE_EXCEPTION.record()
                throw error
            }
            if (permission != null) D.record(D.Source.TUN, D.Event.VPN_PERMISSION_REQUIRED)
            else TS.PREPARE_NO_UI.record()
            permission
        },
        startVpn = {
            traceTunOperation(null, TS.FOREGROUND_REQUEST_RETURNED, TS.FOREGROUND_REQUEST_EXCEPTION) {
                startForegroundServiceCompat(TunService::class.intent)
            }
        },
    )
}

fun Context.stopClashService() {
    com.github.kr328.clash.service.RustFirstConnection.suppress(this)
    D.record(D.Source.PROXY, D.Event.STOP_REQUEST)
    // Also clear a previous-session restore request when no service owns the
    // stop receiver yet (e.g. the user stops a pending startup).
    com.github.kr328.clash.service.StatusProvider.shouldStartClashOnBoot = false
    sendBroadcastSelf(Intent(Intents.ACTION_CLASH_REQUEST_STOP))
}