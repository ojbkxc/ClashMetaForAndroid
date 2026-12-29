package com.github.kr328.clash.common.region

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

    private fun tokenMatches(name: String, term: String, ignoreCase: Boolean = true): Boolean {
        var index = name.indexOf(term, ignoreCase = ignoreCase)
        while (index >= 0) {
            if ((!asciiLetter(term.first()) || !asciiLetter(name.getOrNull(index - 1))) &&
                (!asciiLetter(term.last()) || !asciiLetter(name.getOrNull(index + term.length)))) return true
            index = name.indexOf(term, startIndex = index + term.length, ignoreCase = ignoreCase)
        }
        return false
    }

    internal fun candidateTerms(): Set<String> = if (country != null) countryTerms.toSet() else (countryTerms + terms).toSet()

    /** Additional conservative evidence for automatic routing, not browsing:
     * common short alphabetic words (us, in, etc.) are not country evidence.
     * A short Latin code must be an exact uppercase token; full labels/flags
     * still require the same boundary-aware matcher. Names do not prove egress. */
    internal fun hasAutomaticLabel(name: String): Boolean = candidateTerms().any { term ->
        val shortLatin = term.length in 2..3 && term.all { asciiLetter(it) }
        if (shortLatin) tokenMatches(name, term.uppercase(java.util.Locale.ROOT), ignoreCase = false)
        else tokenMatches(name, term)
    }

    fun matches(name: String): Boolean = terms.isEmpty() || countryTerms.any { tokenMatches(name, it) } ||
        (country == null && terms.any { term ->
            if (term.length !in 2..3 || !term.all { it in 'A'..'Z' }) name.contains(term, ignoreCase = true)
            else tokenMatches(name, term)
        })
}
