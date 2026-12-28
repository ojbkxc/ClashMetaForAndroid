package com.github.kr328.clash.design.model

/** The current profile is a fallback label, not a guessed account plan. */
object HomeProxyCardTitle {
    private const val separator = " · "

    fun prefix(confirmedPlan: String?, profileName: String?): String? {
        fun safeLabel(value: String?): String? = value?.trim()?.takeIf {
            it.isNotBlank() && it.none(Char::isISOControl) &&
                !it.contains("://") && !it.contains('?') &&
                HomeAccountPresentation.emailForDisplay(true, it) == null
        }
        return safeLabel(confirmedPlan) ?: safeLabel(profileName)
    }

    fun full(prefix: String?, node: String): String =
        if (prefix.isNullOrBlank() || prefix == node) node else "$prefix$separator$node"

    /** Keep the node (and its fresh latency) visible before spending width on the prefix. */
    fun fit(prefix: String?, node: String, width: Float,
            measure: (String) -> Float, truncate: (String, Float) -> String): String {
        if (prefix.isNullOrBlank() || prefix == node || width <= 0f) return node
        val full = full(prefix, node)
        if (measure(full) <= width) return full
        val remaining = width - measure(separator + node)
        if (remaining <= 0f) return node
        val shortened = truncate(prefix, remaining)
        if (shortened.isBlank() || shortened == "…") return node
        val combined = full(shortened, node)
        return if (measure(combined) <= width) combined else node
    }
}
