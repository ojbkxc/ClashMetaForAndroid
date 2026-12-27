package com.github.kr328.clash

/** Fixed codes only; no URL, IP, certificate or exception text in diagnostics. */
internal object MetadataTransportFailure {
    fun code(error: Throwable): Int? = when (error) {
        is java.net.SocketTimeoutException -> 1
        is java.net.UnknownHostException -> 2
        is java.net.ConnectException -> 3
        is javax.net.ssl.SSLException -> 4
        is java.io.IOException -> 5
        else -> null
    }

    fun skipSameOrigin(responseSeen: Boolean, error: Throwable): Boolean =
        !responseSeen && code(error) != null
}
