package com.github.kr328.clash

internal object SubscriptionPolicy {
    // A name alone cannot establish ownership. Prefer a known binding, then the exact source.
    fun <T> match(items: List<T>, boundId: String, url: String, id: (T) -> String, source: (T) -> String): T? {
        if (boundId.isNotBlank()) items.firstOrNull { id(it) == boundId }?.let { return it }
        return items.firstOrNull { source(it).trim() == url }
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
