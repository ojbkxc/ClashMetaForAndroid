package com.github.kr328.clash.v2board

/** A subscription response may establish an unknown account, but it cannot
 * change the identity of a session which already knows its verified email. */
internal object PanelAccountBinding {
    fun accepts(knownEmail: String, responseEmail: String?): Boolean =
        responseEmail.isNullOrBlank() || knownEmail.isBlank() ||
            knownEmail.trim().equals(responseEmail.trim(), ignoreCase = true)
}
