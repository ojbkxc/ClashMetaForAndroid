package com.github.kr328.clash.util

/** Android returns a consent intent when it has not yet granted VPN permission.
 * Only a null result authorizes dispatching the VPN service. A preparation or
 * start failure propagates; there is no alternate service or privilege path. */
internal fun <Consent : Any> dispatchVpnStart(
    prepare: () -> Consent?,
    startVpn: () -> Unit,
): Consent? {
    val permission = prepare()
    if (permission != null) return permission
    startVpn()
    return null
}
