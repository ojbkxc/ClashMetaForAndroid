package com.github.kr328.clash

/**
 * The transport is never called without a confirmed path, or published after
 * that path's identity changes. Equality must include the platform's path
 * generation and the current engine/profile/route.
 */
internal suspend fun <Scope : Any> observeExitIp(
    snapshot: suspend () -> Scope?,
    fetch: suspend (Scope) -> ExitIpResult?,
): ExitIpResult? {
    val before = snapshot() ?: return null
    val result = fetch(before) ?: return null
    return result.takeIf { snapshot() == before }
}
