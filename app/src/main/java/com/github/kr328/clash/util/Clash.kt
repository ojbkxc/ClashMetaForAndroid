package com.github.kr328.clash.util

import com.github.kr328.clash.common.log.DiagnosticJournal as D

import android.content.Context
import android.content.Intent
import android.net.VpnService
import com.github.kr328.clash.common.compat.startForegroundServiceCompat
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.service.ClashService
import com.github.kr328.clash.service.TunService
import com.github.kr328.clash.service.util.sendBroadcastSelf

fun Context.startClashService(startTun: Boolean = UiStore(this).enableVpn): Intent? {
    D.record(if (startTun) D.Source.TUN else D.Source.PROXY, D.Event.START_REQUEST)

    if (startTun) {
        val vpnRequest = VpnService.prepare(this)
        if (vpnRequest != null) {
            D.record(D.Source.TUN, D.Event.VPN_PERMISSION_REQUIRED)
            return vpnRequest
        }

        startForegroundServiceCompat(TunService::class.intent)
    } else {
        startForegroundServiceCompat(ClashService::class.intent)
    }

    return null
}

fun Context.stopClashService() {
    D.record(D.Source.PROXY, D.Event.STOP_REQUEST)
    sendBroadcastSelf(Intent(Intents.ACTION_CLASH_REQUEST_STOP))
}