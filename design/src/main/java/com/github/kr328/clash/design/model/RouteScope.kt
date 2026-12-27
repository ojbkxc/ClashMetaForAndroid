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
}
