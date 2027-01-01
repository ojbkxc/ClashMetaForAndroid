package com.github.kr328.clash.design.model

/** Keep the service cursor intact while paging through a bounded response on the home card. */
class HomeConnectionSlice(private val size: Int, fromEnd: Boolean) {
    private val step = HomeTrafficRankingDisplay.collapsedRows
    var start = if (fromEnd && size > 0) (size - 1) / step * step else 0
        private set
    val end get() = minOf(start + step, size)
    val hasPrevious get() = start > 0
    val hasNext get() = end < size

    fun move(forward: Boolean): Boolean {
        if (forward && hasNext) start += step
        else if (!forward && hasPrevious) start -= step
        else return false
        return true
    }
}
