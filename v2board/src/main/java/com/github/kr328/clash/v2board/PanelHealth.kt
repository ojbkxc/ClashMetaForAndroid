package com.github.kr328.clash.v2board

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.async
import kotlinx.coroutines.coroutineScope
import okhttp3.Call
import okhttp3.Request
import okhttp3.Response

/**
 * Probe only the bounded, configured pairs supplied by the caller. Prefer a
 * healthy earlier candidate, not the fastest response; once its eligibility is
 * known, later candidates must not prolong login or keep their HTTP calls alive.
 * The API result is shared only within this anonymous health check, never across
 * runs or authenticated requests.
 */
internal suspend fun findHealthyPanel(
    candidates: List<Pair<String, String>>,
    factory: Call.Factory,
    readApi: (Response) -> Boolean,
): String? = coroutineScope {
    suspend fun healthy(url: String, accept: String, read: (Response) -> Boolean): Boolean = try {
        val request = Request.Builder().url(url).header("Accept", accept).build()
        executePanelHttp(factory, request) { it.isSuccessful && read(it) }
    } catch (cancelled: CancellationException) {
        throw cancelled
    } catch (_: Exception) {
        false
    }

    val apis = candidates.map { it.second }.distinct().associateWith { api ->
        async {
            healthy("$api/api/v1/guest/comm/config", "application/json", readApi)
        }
    }
    val checks = candidates.map { (origin, api) ->
        async {
            if (!apis.getValue(api).await()) return@async null
            // Split-origin panels must also expose a reachable login page.
            if (origin != api) {
                if (!healthy("$origin/", "text/html") { response ->
                        response.header("Content-Type").orEmpty().lowercase(java.util.Locale.ROOT).contains("text/html")
                    }) return@async null
            }
            origin
        }
    }
    try {
        for (check in checks) {
            check.await()?.let { return@coroutineScope it }
        }
        null
    } finally {
        checks.forEach { it.cancel() }
        apis.values.forEach { it.cancel() }
    }
}
