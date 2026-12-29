package com.github.kr328.clash

/**
 * Session reads and writes must share the V2BoardSession monitor. A verified
 * response must not replace an account that changed while its network request
 * was in flight. The eligibility callback also fences stale activity results.
 */
internal inline fun <State, Value> withExpectedPanelState(
    monitor: Any,
    expected: State,
    read: () -> State,
    eligible: () -> Boolean,
    mutate: () -> Value,
): Value? = synchronized(monitor) {
    if (!eligible() || read() != expected) null else mutate()
}
