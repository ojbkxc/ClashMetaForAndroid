package com.github.kr328.clash.core.rust

/** Invoked under the runtime monitor before a native owner exists.
 * A known-empty observer is authoritative. A cold import observation
 * is temporary and must not become the cached startup DNS. */
internal fun <T> withRustValidationSystemDns(
    cached: List<String>, observerOwned: Boolean,
    coldSystemDns: (() -> List<String>)?,
    install: (List<String>) -> Unit, validate: () -> T,
): T {
    val selected = if (!observerOwned && coldSystemDns != null) coldSystemDns().toList() else cached
    try {
        install(selected)
        return validate()
    } finally {
        if (selected != cached) install(cached)
    }
}
