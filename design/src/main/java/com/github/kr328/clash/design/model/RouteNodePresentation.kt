package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.Proxy

/** Subscription vendors sometimes encode informational rows as nodes.
 * Only recognize exact, value-shaped labels for display. Static definitions
 * and manual selectors remain available; explicit automatic groups may omit
 * the same information-only labels when real static nodes are present.
 */
object RouteNodePresentation {
    fun isSubscriptionHint(name: String, isGroup: Boolean): Boolean =
        !isGroup && RouteSubscriptionHint.matches(name)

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
