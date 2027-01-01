package com.github.kr328.clash.common.region

/** Run with the actual RouteRegionPreset/Filter/CandidateIndex source on
 * the pinned host JDK. Output is a versioned portable model, not GeoIP.
 * Regeneration must be reviewed when JDK/CLDR or aliases change. */
fun main() {
    println("# region-model-v1\tOpenJDK 21.0.13.1\tRouteRegionPreset/RouteRegionFilter source-derived\tpreset=e90d0b3c389068a1685b1e831f187453cd05bbdf\tfilter=87222c7fea3e8693530c15475a31a2c13e14d9d5")
    for (id in RouteRegionPreset.regionIdsInOrder()) {
        for (term in RouteRegionPreset.explicitCountryTerms(id)) {
            require(term.none { it == '\t' || it == '\n' || it == '\r' })
            println("C\t$id\t$term")
        }
        val pattern = RouteRegionPreset.patternForRegionId(id)!!
        if (RouteRegionPreset.values().any { it != RouteRegionPreset.All && it.pattern == pattern }) {
            for (term in pattern.split('|')) println("P\t$id\t$term")
        }
    }
    for (n in 0..65535) {
        val c = n.toChar()
        val folded = c.uppercaseChar().lowercaseChar()
        if (folded != c) println("F\t$n\t${folded.code}")
    }
    for (name in listOf(
        "日本1",
        "日本2",
        "美国洛杉矶1",
        "美國洛杉磯2",
        "香港1",
        "香港_vless",
        "台灣1",
        "东京1",
        "大阪2",
        "美国5_1G",
        "🇯🇵 1",
        "🇯🇵 🇺🇸 1",
        "🇺🇸 2",
        "US1",
        "us1",
        "US 日本1",
        "香港-日本",
        "JP 1",
        "Japan Tokyo",
        "Australia 2",
        "Russia proxy",
        "proxy",
        "Auto",
        "洛杉矶",
        "狮城1",
        "서울1",
        "臺北2",
        "UK-1",
        "東京",
        "Hy2 美国-香港",
        "🇸🇬 1",
        "Canada2",
        "IN-1",
        "in-1",
        "🇺🇸 US1",
        "🇯🇵 HK1",
        "unknown",
    )) {
        val broad = RouteRegionPreset.matchingRegionIds(name).joinToString(",")
        val automatic = RouteRegionPreset.classifyAutomatic(name).orEmpty()
        println("O\t$name\t$broad\t$automatic")
    }
}
