package com.github.kr328.clash.core.bridge

import okhttp3.OkHttpClient
import okhttp3.Protocol
import java.net.ProtocolException
import java.net.Proxy
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.atomic.AtomicInteger

/** One explicit same-origin HTTP hop. Permit connect-route recovery before a
 * network exchange, but never repeat a subscription request once dispatched. */
internal class ProfileAttemptGuard {
    val sent = AtomicBoolean(false)
    val responseCode = AtomicInteger(0)
}

internal fun profileTransferClientBuilder(): OkHttpClient.Builder = OkHttpClient.Builder()
    .connectTimeout(12, TimeUnit.SECONDS)
    .readTimeout(20, TimeUnit.SECONDS)
    .protocols(listOf(Protocol.HTTP_1_1))
    .proxy(Proxy.NO_PROXY)
    .retryOnConnectionFailure(true)
    .followRedirects(false)
    .followSslRedirects(false)
    .addNetworkInterceptor { chain ->
        val request = chain.request()
        val guard = request.tag(ProfileAttemptGuard::class.java) ?: throw ProtocolException("missing transfer guard")
        if (!guard.sent.compareAndSet(false, true)) throw ProtocolException("repeated transfer")
        chain.proceed(request).also { guard.responseCode.set(it.code) }
    }
