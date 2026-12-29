package com.github.kr328.clash.design.model

import java.text.BreakIterator

/** Display-only truncation. The original name is retained for actions and accessibility. */
object RouteCardTitle {
    fun fit(name: String, width: Float, rows: Int, measure: (String) -> Float): String {
        val text = name.replace('\n', ' ').replace('\r', ' ').trimEnd()
        if (text.isEmpty() || width <= 0f) return ""
        if (measure(text) <= width) return text

        // Do not split surrogate pairs or combining characters when choosing a suffix.
        val iterator = BreakIterator.getCharacterInstance()
        iterator.setText(text)
        val boundaries = ArrayList<Int>()
        var end = iterator.first()
        while (end != BreakIterator.DONE) {
            boundaries.add(end)
            end = iterator.next()
        }
        val last = boundaries.lastIndex
        val ellipsis = "…"

        // Fit a prefix or suffix using the actual text paint measurement.
        // Binary search avoids scanning and measuring the entire name on each bind.
        fun most(lo: Int, hi: Int, fits: (Int) -> Boolean): Int {
            var low = lo
            var high = hi
            while (low < high) {
                val mid = low + (high - low + 1) / 2
                if (fits(mid)) low = mid else high = mid - 1
            }
            return low
        }
        fun prefix(count: Int) = text.substring(0, boundaries[count])
        fun suffix(count: Int) = text.substring(boundaries[last - count])

        if (rows > 1) {
            val count = most(0, last) { measure(prefix(it)) <= width }
            if (count > 0) {
                val second = text.substring(boundaries[count])
                if (measure(second) <= width) return prefix(count) + "\n" + second
                if (measure(ellipsis) > width) return prefix(count)
                val tail = most(0, last - count) { measure(ellipsis + suffix(it)) <= width }
                return prefix(count) + "\n" + ellipsis + suffix(tail)
            }
        }
        if (measure(ellipsis) > width) {
            // This can occur only outside supported card widths. Prefer the
            // identifying last character to a clipped, illegible prefix.
            val tail = most(0, last) { measure(suffix(it)) <= width }
            return suffix(tail)
        }
        val remaining = width - measure(ellipsis)
        val lineNumber = text.takeLastWhile(Char::isDigit)
        // Long numbered routes must remain distinguishable, even if a
        // fixed-width card leaves space for only a short leading label.
        val tailBudget = maxOf(remaining * .46f, measure(lineNumber)).coerceAtMost(remaining)
        // Ensure at least one trailing grapheme fits when it can.
        val wantedTail = maxOf(tailBudget, measure(suffix(1))).coerceAtMost(remaining)
        val tail = most(0, last) { measure(suffix(it)) <= wantedTail }
        val head = most(0, last - tail) { measure(prefix(it) + ellipsis + suffix(tail)) <= width }
        return prefix(head) + ellipsis + suffix(tail)
    }
}
