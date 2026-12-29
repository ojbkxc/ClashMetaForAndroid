package com.github.kr328.clash

import com.github.kr328.clash.v2board.AccountProfileBinding

internal object SubscriptionPolicy {
    // A pending row overlays the saved URL/name. It is not proof of what is installed.
    // Prefer a saved exact match over a draft when there is no account binding.
    fun <T> matchProfile(items: List<T>, binding: AccountProfileBinding?, url: String,
        id: (T) -> String, source: (T) -> String, pending: (T) -> Boolean
    ): T? {
        if (binding != null) items.firstOrNull {
            id(it) == binding.uuid && (pending(it) || binding.matches(id(it), source(it)))
        }?.let { return it }
        val matches = items.filter { source(it) == url }
        return matches.firstOrNull { !pending(it) } ?: matches.firstOrNull()
    }

    // Manual import never has an account binding; preserve its behavior.
    fun <T> matchManualProfile(items: List<T>, url: String,
        source: (T) -> String, pending: (T) -> Boolean
    ): T? {
        val matches = items.filter { source(it).trim() == url }
        return matches.firstOrNull { !pending(it) } ?: matches.firstOrNull()
    }

    fun availableName(base: String, used: Set<String>): String {
        if (base !in used) return base
        var index = 1
        while ("$base-$index" in used) index++
        return "$base-$index"
    }

    fun usedBytes(upload: Long, download: Long): Long {
        val up = upload.coerceAtLeast(0)
        return up + download.coerceIn(0, Long.MAX_VALUE - up)
    }

    fun progress(used: Long, total: Long): Int =
        if (total <= 0L) 0 else (used.toDouble() / total * 1000).toInt().coerceIn(0, 1000)
}
