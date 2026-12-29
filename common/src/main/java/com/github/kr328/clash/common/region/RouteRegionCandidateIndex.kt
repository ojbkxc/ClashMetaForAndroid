package com.github.kr328.clash.common.region

import java.util.ArrayDeque
import java.util.BitSet

/** Candidate superset only. Original RouteRegionFilter remains authoritative. */
internal class RouteRegionCandidateIndex(private val matchers: List<Pair<String, RouteRegionFilter>>) {
    private class Node {
        val next = HashMap<Char, Int>()
        var fail = 0
        var outputs: BitSet? = null
        fun mark(region: Int) {
            (outputs ?: BitSet().also { outputs = it }).set(region)
        }
        fun merge(other: BitSet?) {
            if (other != null) (outputs ?: BitSet().also { outputs = it }).or(other)
        }
    }

    private val nodes = arrayListOf(Node())
    private val always = BitSet(matchers.size)

    private fun fold(c: Char): Char = c.uppercaseChar().lowercaseChar()

    private fun needsExactFallback(term: String): Boolean {
        var i = 0
        while (i < term.length) {
            val cp = term.codePointAt(i)
            if (cp > 0xffff && (Character.toUpperCase(cp) != cp || Character.toLowerCase(cp) != cp)) return true
            i += Character.charCount(cp)
        }
        return false
    }

    init {
        for ((region, matcher) in matchers.withIndex()) {
            val terms = matcher.second.candidateTerms()
            if (terms.isEmpty()) always.set(region)
            for (term in terms) {
                if (term.isEmpty() || needsExactFallback(term)) {
                    always.set(region)
                    continue
                }
                var at = 0
                for (c in term) {
                    val key = fold(c)
                    val next = nodes[at].next[key] ?: nodes.size.also { index ->
                        nodes[at].next[key] = index
                        nodes.add(Node())
                    }
                    at = next
                }
                nodes[at].mark(region)
            }
        }
        val queue = ArrayDeque<Int>()
        nodes[0].next.values.forEach { queue.addLast(it) }
        while (!queue.isEmpty()) {
            val at = queue.removeFirst()
            val node = nodes[at]
            for ((key, child) in node.next) {
                var suffix = node.fail
                while (suffix != 0 && !nodes[suffix].next.containsKey(key)) suffix = nodes[suffix].fail
                nodes[child].fail = nodes[suffix].next[key] ?: 0
                nodes[child].merge(nodes[nodes[child].fail].outputs)
                queue.addLast(child)
            }
        }
    }

    /** Return every exact legacy matcher hit in original region order.
     * The automaton only prunes impossible candidates; the matcher decides. */
    fun matchingRegionIds(name: String): List<String> {
        if (name.isBlank()) return emptyList()
        val hit = always.clone() as BitSet
        var at = 0
        for (c in name) {
            val key = fold(c)
            while (at != 0 && !nodes[at].next.containsKey(key)) at = nodes[at].fail
            at = nodes[at].next[key] ?: 0
            nodes[at].outputs?.let { hit.or(it) }
        }
        val result = mutableListOf<String>()
        var index = hit.nextSetBit(0)
        while (index >= 0) {
            val (id, exact) = matchers[index]
            if (exact.matches(name)) result.add(id)
            index = hit.nextSetBit(index + 1)
        }
        return result
    }

    fun classifyUnique(name: String): String? = matchingRegionIds(name).singleOrNull()
}
