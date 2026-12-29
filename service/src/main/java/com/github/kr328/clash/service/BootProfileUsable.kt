package com.github.kr328.clash.service

internal fun bootProfileUsable(configPresent: Boolean, expiryMillis: Long, nowMillis: Long): Boolean =
    configPresent && (expiryMillis == 0L || expiryMillis > nowMillis)
