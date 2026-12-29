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
        private val isoCountries = java.util.Locale.getISOCountries().toSet()

        private val additionalAliases = mapOf(
            "GB" to listOf("UK", "GB", "Britain", "London", "伦敦", "倫敦", "英国", "英國"),
            "CA" to listOf("Canada", "加拿大", "Toronto", "多伦多", "多倫多"),
            "DE" to listOf("DE", "Germany", "德国", "德國", "Frankfurt", "法兰克福", "法蘭克福"),
            "FR" to listOf("FR", "France", "法国", "法國", "Paris", "巴黎"),
            "AU" to listOf("AU", "Australia", "澳大利亚", "澳大利亞", "澳洲", "Sydney", "悉尼", "雪梨"),
            "NL" to listOf("NL", "Netherlands", "荷兰", "荷蘭", "Amsterdam", "阿姆斯特丹"),
            "IN" to listOf("India", "印度", "Mumbai", "孟买", "孟買"),
            "TH" to listOf("TH", "Thailand", "泰国", "泰國", "Bangkok", "曼谷"),
            "MY" to listOf("Malaysia", "马来西亚", "馬來西亞", "Kuala Lumpur", "吉隆坡"),
            "VN" to listOf("VN", "Vietnam", "越南", "Hanoi", "河内", "河內"),
            "PH" to listOf("PH", "Philippines", "菲律宾", "菲律賓", "Manila", "马尼拉", "馬尼拉"),
            "AE" to listOf("UAE", "阿联酋", "阿聯酋", "Dubai", "迪拜", "杜拜"),
            "RU" to listOf("RU", "Russia", "俄罗斯", "俄羅斯", "Moscow", "莫斯科"),
            "NZ" to listOf("NZ", "New Zealand", "新西兰", "新西蘭", "紐西蘭"),
            "TR" to listOf("Turkey", "Türkiye", "土耳其", "Istanbul", "伊斯坦布尔", "伊斯坦堡"),
        )

        private fun flagFor(code: String): String =
            String(Character.toChars(0x1F1E6 + (code[0] - 'A'))) +
                String(Character.toChars(0x1F1E6 + (code[1] - 'A')))

        fun flagCode(flag: String): String? {
            if (flag.length != 4 || flag.codePointCount(0, flag.length) != 2) return null
            val first = flag.codePointAt(0)
            if (first !in 0x1F1E6..0x1F1FF) return null
            val second = flag.codePointAt(2)
            if (second !in 0x1F1E6..0x1F1FF) return null
            val code = "${('A'.code + first - 0x1F1E6).toChar()}${('A'.code + second - 0x1F1E6).toChar()}"
            return code.takeIf { it in isoCountries }
        }

        // Never classify arbitrary two-letter words as country codes. The
        // six established presets retain their documented legacy matching.
        // For other countries use actual flags, full names and bounded
        // common city/code aliases. Localize the display, not the saved key.
        private val countryTerms by lazy {
            isoCountries.associateWith { code ->
                val country = java.util.Locale("", code)
                val fullNames = listOf(java.util.Locale.ENGLISH, java.util.Locale.SIMPLIFIED_CHINESE,
                    java.util.Locale.TRADITIONAL_CHINESE, java.util.Locale.JAPANESE, java.util.Locale.KOREAN,
                    java.util.Locale("ru"), java.util.Locale("vi")).map { country.getDisplayCountry(it) }
                (listOf(flagFor(code)) + fullNames.filter { it.length >= 2 && it != code } +
                    additionalAliases[code].orEmpty()).distinct()
            }
        }

        fun explicitCountryTerms(code: String): List<String> = countryTerms[code].orEmpty()

        private val dynamicPatterns by lazy {
            val represented = values().map { it.pattern }
            isoCountries.sorted().map(::flagFor).filterNot { flag ->
                represented.any { it.contains(flag) }
            }.map { it to RouteRegionFilter(it) }
        }

        /** Counts are actual distinct loaded leaf node names, before the search filter.
         * A composite/ambiguous label can match more than one category; the All
         * count is independent, not a sum of region guesses. No GeoIP or routing.
         */
        fun counts(names: List<String>): Map<String, Int> {
            val loaded = names.distinct()
            val regions = linkedMapOf(All.pattern to loaded.size)
            for (preset in values()) {
                if (preset == All) continue
                val count = loaded.count(RouteRegionFilter(preset.pattern)::matches)
                if (count > 0) regions[preset.pattern] = count
            }
            for ((pattern, filter) in dynamicPatterns) {
                val count = loaded.count(filter::matches)
                if (count > 0) regions[pattern] = count
            }
            return regions
        }

        fun availablePatterns(names: List<String>): Set<String> = counts(names).keys

        fun flagCountry(flag: String, locale: java.util.Locale = java.util.Locale.getDefault()): String? =
            flagCode(flag)?.let { java.util.Locale("", it).getDisplayCountry(locale) }.takeIf { !it.isNullOrBlank() }

        // Existing users store the literal old pattern rather than an enum ID.
        // Migrate only exact known preset values; preserve any other custom filter.
        fun canonical(pattern: String): String =
            values().firstOrNull { pattern == it.legacyPattern }?.pattern ?: pattern
    }
}
