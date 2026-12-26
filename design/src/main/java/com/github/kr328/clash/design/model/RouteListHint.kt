package com.github.kr328.clash.design.model

/** Negative counts mean not yet loaded/applied, never "no matches". */
enum class RouteListHint {
    Loading, Failed, EmptyGroup, NoMatches, None;

    companion object {
        fun from(total: Int, visible: Int, failed: Boolean, filtering: Boolean): RouteListHint = when {
            // Preserve usable rows on a refresh failure. The caller also reports the error.
            failed && visible <= 0 -> Failed
            total < 0 || visible < 0 -> Loading
            total == 0 -> EmptyGroup
            visible == 0 && filtering -> NoMatches
            // A filter was just cleared but its new list has yet to arrive.
            visible == 0 -> Loading
            else -> None
        }
    }
}
