package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.Proxy

/** Subscription vendors sometimes encode informational rows as nodes.
 * Only recognize exact, value-shaped labels for display. Static definitions
 * and manual selectors remain available; explicit automatic groups may omit
 * the same information-only labels when real static nodes are present.
 */
object RouteNodePresentation {
    private val traffic = Regex(
        """^(?:剩[余餘]流量|[剩餘余]用流量|remaining (?:traffic|data))\s*[:：]\s*\d+(?:[.,]\d+)?\s*(?:[KMGTPE]i?B|B)$""",
        RegexOption.IGNORE_CASE
    )
    private val reset = Regex(
        """^(?:距离下次重置剩[余餘]|距離下次重置剩[余餘]|下次重置|days until reset)\s*[:：]\s*\d+\s*(?:天|日|days?)$""",
        RegexOption.IGNORE_CASE
    )
    private val expiry = Regex(
        """^(?:套餐到期|订阅到期|訂閱到期|subscription expires|expires on)\s*[:：]\s*\d{4}[-/]\d{1,2}[-/]\d{1,2}$""",
        RegexOption.IGNORE_CASE
    )

    private val patterns = listOf(traffic, reset, expiry)

    fun isSubscriptionHint(name: String, isGroup: Boolean): Boolean =
        !isGroup && patterns.any { it.matches(name.trim()) }

    // Match native batchProbeMembers. A group or local action does not make
    // a hints-only list safe to skip. This never changes the selectable list.
    fun measurementRows(rows: List<Proxy>): Sequence<Proxy> {
        val nodes = rows.asSequence().filter { RouteLatencyLabel.isRemote(it.isGroup, it.type) }
        return if (nodes.any { !isSubscriptionHint(it.name, false) })
            nodes.filterNot { isSubscriptionHint(it.name, false) }
        else nodes
    }

    data class Result<T>(val visible: List<T>, val hintCount: Int, val collapsible: Boolean)

    fun <T> arrange(matches: List<T>, showHints: Boolean, searching: Boolean,
        isHint: (T) -> Boolean, selected: (T) -> Boolean): Result<T> {
        val (hints, ordinary) = matches.partition { isHint(it) && !selected(it) }
        val collapsible = hints.isNotEmpty() && ordinary.isNotEmpty() && !searching
        // Search, a hints-only group, and an actually selected hint are never hidden.
        return Result(if (searching || !collapsible) matches else if (showHints) ordinary + hints else ordinary,
            hints.size, collapsible)
    }
}
