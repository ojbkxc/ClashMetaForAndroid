package com.github.kr328.clash.design.model

/** Bind a user's manual test to the page and runtime scope that originated it. */
data class RouteTestContext(val pageEpoch: Long, val scopeEpoch: Long) {
    fun matches(pageEpoch: Long, scopeEpoch: Long): Boolean =
        this.pageEpoch == pageEpoch && this.scopeEpoch == scopeEpoch
}
