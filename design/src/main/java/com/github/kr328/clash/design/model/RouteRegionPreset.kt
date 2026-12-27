package com.github.kr328.clash.design.model

/** Node-name filters, not GeoIP detection or changes to network routing. */
enum class RouteRegionPreset(val legacyPattern: String, val pattern: String) {
    All("", ""),
    HongKong("HK|Hong Kong|香港", "HK|Hong Kong|香港|🇭🇰"),
    Japan("JP|Japan|日本|东京|大阪|Tokyo|Osaka", "JP|Japan|日本|东京|東京|大阪|Tokyo|Osaka|🇯🇵"),
    Singapore("SG|Singapore|新加坡|狮城", "SG|Singapore|新加坡|狮城|獅城|🇸🇬"),
    UnitedStates("US|USA|United States|America|美国|洛杉矶|硅谷|西雅图|纽约|圣何塞",
        "US|USA|United States|美国|美國|洛杉矶|洛杉磯|硅谷|矽谷|西雅图|西雅圖|纽约|紐約|圣何塞|聖何塞|🇺🇸"),
    Taiwan("TW|Taiwan|台湾|台北|Taipei", "TW|Taiwan|台湾|台灣|臺灣|台北|臺北|Taipei|🇹🇼"),
    SouthKorea("KR|Korea|韩国|首尔|Seoul", "KR|Korea|韩国|韓國|首尔|首爾|Seoul|🇰🇷");

    companion object {
        /** Only concrete loaded node names determine availability, not a fixed list of countries. */
        fun availablePatterns(names: List<String>): Set<String> {
            val known = values().filter { preset ->
                preset == All || names.any(RouteRegionFilter(preset.pattern)::matches)
            }.mapTo(linkedSetOf()) { it.pattern }
            // Include other explicitly named flag regions without inventing a geographic classification.
            for (name in names) {
                var index = 0
                while (index + 3 < name.length) {
                    val first = name.codePointAt(index)
                    if (first in 0x1F1E6..0x1F1FF) {
                        val next = name.codePointAt(index + 2)
                        if (next in 0x1F1E6..0x1F1FF) {
                            val flag = name.substring(index, index + 4)
                            if (flag !in known && values().none { it.pattern.isNotEmpty() && flag in it.pattern } && flagCountry(flag) != null) {
                                known.add(flag)
                            }
                            index += 4
                            continue
                        }
                    }
                    index += Character.charCount(first)
                }
            }
            return known
        }

        fun flagCountry(flag: String, locale: java.util.Locale = java.util.Locale.getDefault()): String? {
            if (flag.length != 4) return null
            val first = flag.codePointAt(0)
            val second = flag.codePointAt(2)
            if (first !in 0x1F1E6..0x1F1FF || second !in 0x1F1E6..0x1F1FF) return null
            val code = "${('A'.code + first - 0x1F1E6).toChar()}${('A'.code + second - 0x1F1E6).toChar()}"
            if (code !in java.util.Locale.getISOCountries()) return null
            return java.util.Locale("", code).getDisplayCountry(locale).takeIf { it.isNotBlank() }
        }

        // Existing users store the literal old pattern rather than an enum ID.
        // Migrate only exact known preset values; preserve any other custom filter.
        fun canonical(pattern: String): String =
            values().firstOrNull { pattern == it.legacyPattern }?.pattern ?: pattern
    }
}
