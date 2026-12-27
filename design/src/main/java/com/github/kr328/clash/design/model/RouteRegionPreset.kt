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
        // Existing users store the literal old pattern rather than an enum ID.
        // Migrate only exact known preset values; preserve any other custom filter.
        fun canonical(pattern: String): String =
            values().firstOrNull { pattern == it.legacyPattern }?.pattern ?: pattern
    }
}
