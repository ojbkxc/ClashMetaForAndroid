package com.github.kr328.clash.design.model

/** Only the confirmed plan of the currently bound account is a plan. */
object HomeProxyCardTitle {
    private const val separator = " · "

    fun prefix(confirmedPlan: String?): String? {
        fun safeLabel(value: String?): String? = value?.trim()?.takeIf {
            it.isNotBlank() && it.none(Char::isISOControl) &&
                !it.contains("://") && !it.contains('?') &&
                HomeAccountPresentation.emailForDisplay(true, it) == null
        }
        return safeLabel(confirmedPlan)
    }

    fun full(prefix: String?, node: String): String =
        if (prefix.isNullOrBlank() || prefix == node) node else "$prefix$separator$node"

    data class Presentation(val primary: String, val secondary: String?)

    /** Never truncate the node to squeeze a plan into the same line.
     * A confirmed plan that does not fit moves below the selected node, where
     * it can use the full available title width independently of fresh latency.
     */
    fun present(prefix: String?, node: String, width: Float,
                measure: (String) -> Float): Presentation {
        val plan = prefix?.takeUnless { it.isBlank() || it == node }
            ?: return Presentation(node, null)
        val combined = full(plan, node)
        return if (width > 0f && measure(combined) <= width)
            Presentation(combined, null)
        else Presentation(node, plan)
    }
}
