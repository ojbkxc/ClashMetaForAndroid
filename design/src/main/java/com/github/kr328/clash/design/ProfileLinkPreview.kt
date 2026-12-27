package com.github.kr328.clash.design

import java.net.URI

/** Never surface credentials, path or query from a subscription in its summary row. */
object ProfileLinkPreview {
    @JvmStatic
    fun host(source: String?): String? = try {
        source?.let { URI(it.trim()).host }?.takeIf { it.isNotBlank() }
    } catch (_: Exception) {
        null
    }
}
