package com.github.kr328.clash.service.clash.module

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.withTimeoutOrNull

/** Startup grace only. Empty or superseded DNS is not readiness; absence or
 * timeout does not reject configurations with independent DNS resolvers. */
internal class InitialSystemDnsGate<K : Any>(
    private val isCurrent: (NetworkSelection.Choice<K>) -> Boolean,
) {
    private data class Publication<K : Any>(
        val choice: NetworkSelection.Choice<K>? = null,
        val closed: Boolean = false,
    )

    private val state = MutableStateFlow(Publication<K>())

    fun published(choice: NetworkSelection.Choice<K>) {
        if (!state.value.closed) state.value = Publication(choice.takeIf { it.dns.isNotEmpty() })
    }

    fun unavailable() { state.value = Publication(closed = true) }

    suspend fun await(timeoutMillis: Long = 3000L): Boolean = withTimeoutOrNull(timeoutMillis) {
        val publication = state.first { it.closed || it.choice?.let(isCurrent) == true }
        !publication.closed && publication.choice?.let(isCurrent) == true
    } ?: false
}
