package com.github.kr328.clash.service

import java.io.File

internal fun isFreshInstall(first: Long, updated: Long) = first > 0 && first == updated

/** File creation is atomic across processes. Unavailable storage fails closed. */
internal class FirstConnectionMarker(private val marker: File, private val fresh: () -> Boolean) {
    fun available(): Boolean = runCatching { fresh() && !marker.exists() }.getOrDefault(false)
    fun claim(): Boolean = available() && runCatching { marker.createNewFile() }.getOrDefault(false)
    fun suppress() { runCatching { marker.createNewFile() } }
}
