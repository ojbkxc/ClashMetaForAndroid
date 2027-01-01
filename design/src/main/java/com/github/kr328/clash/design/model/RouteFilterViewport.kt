package com.github.kr328.clash.design.model

/** Only a changed, committed search/region filter resets the list viewport.
 * Measurement, selection and same-filter refreshes must preserve scrolling. */
class RouteFilterViewport {
    private var previous: Pair<String, String>? = null

    fun committed(region: String, query: String): Boolean {
        val current = region to query
        val old = previous
        previous = current
        return old != null && old != current
    }
}
