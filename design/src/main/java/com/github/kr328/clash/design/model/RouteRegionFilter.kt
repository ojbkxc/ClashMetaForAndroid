package com.github.kr328.clash.design.model

/** Match country codes as tokens, not as pieces of names like "Russia" or "proxy".
 * A dynamically discovered country uses its flag as the stable preference key.
 * Explicit country labels (including supported translated names) match that key, too.
 */
class RouteRegionFilter(pattern: String) {
    private val terms = pattern.split('|').filter { it.isNotBlank() }
    private val country = RouteRegionPreset.flagCode(pattern)
    private val countryTerms = when {
        country != null -> RouteRegionPreset.explicitCountryTerms(country)
        RouteRegionPreset.values().any { it.pattern == pattern } ->
            terms.mapNotNull(RouteRegionPreset::flagCode).flatMap(RouteRegionPreset::explicitCountryTerms)
        else -> emptyList()
    }

    private fun asciiLetter(c: Char?) = c != null && (c in 'a'..'z' || c in 'A'..'Z')

    private fun tokenMatches(name: String, term: String): Boolean {
        var index = name.indexOf(term, ignoreCase = true)
        while (index >= 0) {
            if ((!asciiLetter(term.first()) || !asciiLetter(name.getOrNull(index - 1))) &&
                (!asciiLetter(term.last()) || !asciiLetter(name.getOrNull(index + term.length)))) return true
            index = name.indexOf(term, startIndex = index + term.length, ignoreCase = true)
        }
        return false
    }

    fun matches(name: String): Boolean = terms.isEmpty() || countryTerms.any { tokenMatches(name, it) } ||
        (country == null && terms.any { term ->
            if (term.length !in 2..3 || !term.all { it in 'A'..'Z' }) name.contains(term, ignoreCase = true)
            else tokenMatches(name, term)
        })
}
