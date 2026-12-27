package com.github.kr328.clash.util

import com.github.kr328.clash.common.log.DiagnosticJournal as D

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
    D.record(D.Source.TUN, D.Event.START_REQUEST)
    return dispatchVpnStart(
        prepare = {
            VpnService.prepare(this).also { permission ->
                if (permission != null) D.record(D.Source.TUN, D.Event.VPN_PERMISSION_REQUIRED)
            }
        },
        startVpn = { startForegroundServiceCompat(TunService::class.intent) },
    )
}

fun Context.stopClashService() {
    D.record(D.Source.PROXY, D.Event.STOP_REQUEST)
    sendBroadcastSelf(Intent(Intents.ACTION_CLASH_REQUEST_STOP))
}