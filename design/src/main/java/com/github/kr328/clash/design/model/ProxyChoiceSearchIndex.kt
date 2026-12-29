package com.github.kr328.clash.design.model

/** Local, immutable index: searches labels and optional subtitle without
 * changing original positions or merging duplicate display labels. Reuse
 * result for identical queries, and narrow from the last result when the
 * new query extends the previous one. No network or fuzzy target selection. */
class ProxyChoiceSearchIndex(
    private val labels: List<String>,
    private val subtitles: Map<Int, String> = emptyMap(),
) {
    private val all = labels.indices.toList()
    private var lastQuery = ""
    private var lastResult = all

    fun match(raw: String): List<Int> {
        val query = raw.trim()
        if (query.equals(lastQuery, ignoreCase = true)) return lastResult
        val source = if (query.startsWith(lastQuery, ignoreCase = true)) lastResult else all
        val result = if (query.isEmpty()) all else source.filter { index ->
            labels[index].contains(query, ignoreCase = true) ||
                subtitles[index]?.contains(query, ignoreCase = true) == true
        }
        lastQuery = query
        lastResult = result
        return result
    }
}
