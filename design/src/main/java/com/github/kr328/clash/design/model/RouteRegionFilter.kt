package com.github.kr328.clash.design.model

/** Match country codes as tokens, not as pieces of names like "Russia" or "proxy". */
class RouteRegionFilter(pattern: String) {
    private val terms = pattern.split('|').filter { it.isNotBlank() }
    private fun asciiLetter(c: Char?) = c != null && (c in 'a'..'z' || c in 'A'..'Z')

    fun matches(name: String): Boolean = terms.isEmpty() || terms.any { term ->
        if (term.length !in 2..3 || !term.all { it in 'A'..'Z' }) {
            name.contains(term, ignoreCase = true)
        } else {
            var index = name.indexOf(term, ignoreCase = true)
            while (index >= 0) {
                if (!asciiLetter(name.getOrNull(index - 1)) && !asciiLetter(name.getOrNull(index + term.length))) {
                    return@any true
                }
                index = name.indexOf(term, startIndex = index + term.length, ignoreCase = true)
            }
            false
        }
    }
}
