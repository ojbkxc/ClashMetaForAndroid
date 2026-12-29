package com.github.kr328.clash.design.model

/** Pure presentation rule; visibility, labels and click behavior stay with the caller. */
object CompactActionGeometry {
    /** Inputs use the same unit (measured pixels for Android). Never shrink an action
     * below the caller's provided width merely to fit a horizontal strip. */
    fun fits(available: Int, actionWidths: List<Int>, gap: Int): Boolean {
        require(available >= 0 && gap >= 0 && actionWidths.all { it >= 0 })
        val required = actionWidths.sumOf(Int::toLong) + gap.toLong() * (actionWidths.size - 1).coerceAtLeast(0)
        return required <= available.toLong()
    }
}
