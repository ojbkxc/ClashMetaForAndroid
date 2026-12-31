package com.github.kr328.clash

/** Ephemeral identity of the route observed by one explicitly requested lookup. */
internal data class ExitIpHomeScope(
    val engine: String, val profile: String, val mode: String, val node: String?,
    val session: Long, val network: Long,
) {
    fun matches(other: ExitIpHomeScope): Boolean =
        node?.isNotBlank() == true && mode in setOf("Rule", "Global") &&
            session > 0L && this == other
}
