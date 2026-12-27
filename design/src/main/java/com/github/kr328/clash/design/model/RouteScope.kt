package com.github.kr328.clash.design.model

/** Visibility and navigation only; this does not change any routing policy. */
enum class RouteScope {
    Rule, Global, Direct, Script;

    fun allows(group: String?): Boolean = group != null && when (this) {
        Global -> group == "GLOBAL"
        Direct -> false
        Rule, Script -> true
    }

    fun initialPage(groups: List<String>, lastRuleGroup: String): Int = when (this) {
        Direct -> -1
        Global -> groups.indexOf("GLOBAL")
        Rule, Script -> groups.indexOf(lastRuleGroup).takeIf { it >= 0 } ?: if (groups.isEmpty()) -1 else 0
    }

    /** The common case is a single real manual selector; automatic groups are node cards. */
    fun ruleNavigationChoices(groups: List<String>, manual: Set<String>, current: Int): List<Int> {
        val selectable = groups.indices.filter { groups[it] in manual && groups[it] != "GLOBAL" }
        if (selectable.isEmpty()) return groups.indices.toList()
        return (selectable + listOf(current).filter { it in groups.indices && groups[it] != "GLOBAL" }).distinct().sorted()
    }

    fun preferredRulePage(groups: List<String>, manual: Set<String>, saved: String): Int {
        val savedIndex = groups.indexOf(saved)
        if (savedIndex >= 0 && saved in manual && saved != "GLOBAL") return savedIndex
        return groups.indexOfFirst { it in manual && it != "GLOBAL" }.takeIf { it >= 0 }
            ?: initialPage(groups, saved)
    }

    fun pageAfterTransition(previous: RouteScope, groups: List<String>, current: Int, lastRuleGroup: String): Int {
        if (this == Direct) return -1
        if (this == Global || (this == Rule && previous != Rule) || current !in groups.indices)
            return initialPage(groups, lastRuleGroup)
        return current
    }
}
