package com.github.kr328.clash.design.model

import androidx.annotation.DrawableRes
import androidx.annotation.StringRes
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LocalPurposeSection.Domestic
import com.github.kr328.clash.design.model.LocalPurposeSection.HongKong
import com.github.kr328.clash.design.model.LocalPurposeSection.Overseas
import com.github.kr328.clash.design.model.PurposeIconCatalog.Artwork
import com.github.kr328.clash.design.model.PurposeIconCatalog.Style

/** Display shortcuts for the existing exact-host editor. No preset is saved on discovery. */
object LocalPurposeWebsites {
    class Entry internal constructor(
        val section: LocalPurposeSection,
        val category: LocalPurposeFilter,
        val host: String,
        @StringRes val label: Int,
        val artwork: Artwork,
        private val aliases: String,
        val common: Boolean,
    ) {
        val id = requireNotNull(CustomWebsiteRoute.normalizeId(host))

        internal fun matches(needle: String, exactHost: String?, name: String): Boolean =
            host == exactHost || host.contains(needle, ignoreCase = true) ||
                name.contains(needle, ignoreCase = true) || aliases.contains(needle, ignoreCase = true)
    }

    private fun bank(section: LocalPurposeSection, host: String, @StringRes label: Int,
                     @DrawableRes icon: Int, aliases: String, inset: Boolean = false, common: Boolean = false) =
        Entry(section, LocalPurposeFilter.Banks, host, label, Artwork(icon, if (inset) Style.Logo else Style.Tile),
            aliases, common)

    private fun site(section: LocalPurposeSection, host: String, @StringRes label: Int,
                     @DrawableRes icon: Int, aliases: String, inset: Boolean = false, common: Boolean = false) =
        Entry(section, LocalPurposeFilter.Websites, host, label, Artwork(icon, if (inset) Style.Logo else Style.Tile),
            aliases, common)

    val entries = listOf(
        // Domestic banks
        bank(Domestic, "www.icbc.com.cn", R.string.regional_name_icbc, R.drawable.ic_regional_icbc,
            "ICBC 中国工商银行 中國工商銀行 工行 工商银行 工銀 Industrial and Commercial Bank of China", common = true),
        bank(Domestic, "www.ccb.com", R.string.regional_name_ccb, R.drawable.ic_regional_ccb,
            "China Construction Bank 中国建设银行 中國建設銀行 建行 CCB 建設銀行"),
        bank(Domestic, "www.boc.cn", R.string.regional_name_boc, R.drawable.ic_regional_boc,
            "Bank of China 中国银行 中國銀行 中行 BOC"),
        bank(Domestic, "www.abchina.com.cn", R.string.regional_name_abc, R.drawable.ic_regional_abc,
            "Agricultural Bank of China 中国农业银行 中國農業銀行 农行 農行 ABC"),
        bank(Domestic, "www.bankcomm.com", R.string.regional_name_bocom, R.drawable.ic_regional_bocom,
            "Bank of Communications 交通银行 交通銀行 交行 BOCOM"),
        bank(Domestic, "www.psbc.com", R.string.regional_name_psbc, R.drawable.ic_regional_psbc,
            "Postal Savings Bank of China 中国邮政储蓄银行 中國郵政儲蓄銀行 邮储 郵儲 PSBC"),
        bank(Domestic, "www.cmbchina.com", R.string.regional_name_cmb, R.drawable.ic_regional_cmb,
            "China Merchants Bank 招商银行 招商銀行 招行 CMB", common = true),
        bank(Domestic, "www.citicbank.com", R.string.regional_name_citic, R.drawable.ic_regional_citic,
            "China CITIC Bank 中信银行 中信銀行 中信"),
        bank(Domestic, "www.cib.com.cn", R.string.regional_name_cib, R.drawable.ic_regional_cib,
            "Industrial Bank 兴业银行 興業銀行 兴业 興業 CIB"),
        bank(Domestic, "www.spdb.com.cn", R.string.regional_name_spdb, R.drawable.ic_regional_spdb,
            "Shanghai Pudong Development Bank 浦发银行 浦發銀行 浦东发展银行 浦東發展銀行 SPDB"),
        bank(Domestic, "www.cmbc.com.cn", R.string.regional_name_cmbc, R.drawable.ic_regional_cmbc,
            "China Minsheng Bank 中国民生银行 中國民生銀行 民生 CMBC", inset = true),
        bank(Domestic, "bank.pingan.com", R.string.regional_name_pab, R.drawable.ic_regional_pab,
            "Ping An Bank 平安银行 平安銀行 PAB"),

        // Domestic websites
        site(Domestic, "www.gov.cn", R.string.regional_name_govcn, R.drawable.ic_regional_govcn,
            "State Council 中国政府网 中國政府網 国务院 國務院", inset = true, common = true),
        site(Domestic, "www.people.com.cn", R.string.regional_name_people, R.drawable.ic_regional_people,
            "People's Daily 人民网 人民網 人民日报 人民日報"),
        site(Domestic, "www.weather.com.cn", R.string.regional_name_weather, R.drawable.ic_regional_weather,
            "China Weather 中国天气网 中國天氣網 天气 天氣", inset = true),
        site(Domestic, "www.sina.com.cn", R.string.regional_name_sina, R.drawable.ic_regional_sina,
            "Sina 新浪网 新浪網 新浪"),
        site(Domestic, "www.163.com", R.string.regional_name_163, R.drawable.ic_regional_163,
            "NetEase Portal 网易门户 網易門戶 163"),
        site(Domestic, "www.eastmoney.com", R.string.regional_name_eastmoney, R.drawable.ic_regional_eastmoney,
            "East Money 东方财富 東方財富 股票 证券 證券"),
        site(Domestic, "www.10086.cn", R.string.regional_name_cmcc, R.drawable.ic_regional_cmcc,
            "China Mobile 中国移动 中國移動 10086 CMCC"),
        site(Domestic, "www.10010.com", R.string.regional_name_unicom, R.drawable.ic_regional_unicom,
            "China Unicom 中国联通 中國聯通 10010"),

        // HongKong banks
        bank(HongKong, "www.hsbc.com.hk", R.string.regional_name_hsbc, R.drawable.ic_regional_hsbc,
            "HSBC Hong Kong 汇丰香港 滙豐香港 汇丰银行 匯豐 滙豐銀行", common = true),
        bank(HongKong, "www.bochk.com", R.string.regional_name_bochk, R.drawable.ic_regional_bochk,
            "Bank of China (Hong Kong) 中银香港 中銀香港 中行香港 中国银行香港 中國銀行香港 BOCHK", common = true),
        bank(HongKong, "www.hangseng.com", R.string.regional_name_hangseng, R.drawable.ic_regional_hangseng,
            "Hang Seng Bank 恒生银行 恒生銀行 恒生 HSB"),
        bank(HongKong, "www.dbs.com.hk", R.string.regional_name_dbshk, R.drawable.ic_regional_dbshk,
            "DBS Hong Kong 星展香港 星展银行 星展銀行"),
        bank(HongKong, "www.hkbea.com", R.string.regional_name_bea, R.drawable.ic_regional_bea,
            "Bank of East Asia 东亚银行 東亞銀行 BEA"),
        bank(HongKong, "www.citibank.com.hk", R.string.regional_name_citihk, R.drawable.ic_regional_citihk,
            "Citibank Hong Kong 花旗香港 花旗银行 花旗銀行 Citi"),
        bank(HongKong, "bank.za.group", R.string.regional_name_za, R.drawable.ic_regional_za,
            "ZA Bank 众安银行 眾安銀行 众安 眾安"),
        bank(HongKong, "www.welab.bank", R.string.regional_name_welab, R.drawable.ic_regional_welab,
            "WeLab Bank 汇立银行 匯立銀行 汇立 匯立", inset = true),
        bank(HongKong, "mox.com", R.string.regional_name_mox, R.drawable.ic_regional_mox,
            "Mox Bank Mox 虚拟银行 Mox 虛擬銀行 渣打虚拟银行 渣打虛擬銀行"),
        bank(HongKong, "www.icbcasia.com", R.string.regional_name_icbcasia, R.drawable.ic_regional_icbcasia,
            "ICBC Asia 工银亚洲 工銀亞洲 工商银行香港 工行香港 工商銀行香港", inset = true),
        bank(HongKong, "www.asia.ccb.com", R.string.regional_name_ccbasia, R.drawable.ic_regional_ccbasia,
            "CCB Asia 建行亚洲 建行亞洲 建设银行香港 建設銀行香港"),
        bank(HongKong, "www.cncbinternational.com", R.string.regional_name_cncb, R.drawable.ic_regional_cncb,
            "China CITIC Bank International 中信银行国际 中信銀行國際 中信香港 CNCBI"),

        // HongKong websites
        site(HongKong, "www.gov.hk", R.string.regional_name_govhk, R.drawable.ic_regional_govhk,
            "GovHK 香港政府一站通 政府", inset = true),
        site(HongKong, "www.hko.gov.hk", R.string.regional_name_hko, R.drawable.ic_regional_hko,
            "Hong Kong Observatory 香港天文台 HKO 天气 天氣"),
        site(HongKong, "www.mtr.com.hk", R.string.regional_name_mtr, R.drawable.ic_regional_mtr,
            "MTR 港铁 港鐵 地铁 地鐵", common = true),
        site(HongKong, "www.octopus.com.hk", R.string.regional_name_octopus, R.drawable.ic_regional_octopus,
            "Octopus 八达通 八達通"),
        site(HongKong, "www.hkex.com.hk", R.string.regional_name_hkex, R.drawable.ic_regional_hkex,
            "HKEX 香港交易所 港交所 港股", inset = true),
        site(HongKong, "www.hk01.com", R.string.regional_name_hk01, R.drawable.ic_regional_hk01,
            "HK01 香港01 新闻 新聞"),
        site(HongKong, "www.rthk.hk", R.string.regional_name_rthk, R.drawable.ic_regional_rthk,
            "RTHK 香港电台 香港電台 港台"),
        site(HongKong, "www.hktvmall.com", R.string.regional_name_hktvmall, R.drawable.ic_regional_hktvmall,
            "HKTVmall 香港电视购物 香港電視購物"),
        site(HongKong, "www.cathaypacific.com", R.string.regional_name_cathay, R.drawable.ic_regional_cathay,
            "Cathay Pacific 国泰航空 國泰航空 国泰 國泰", inset = true),
        site(HongKong, "www.hongkongpost.hk", R.string.regional_name_hkp, R.drawable.ic_regional_hkp,
            "Hongkong Post 香港邮政 香港郵政 邮政 郵政"),
        site(HongKong, "www.tvb.com", R.string.regional_name_tvb, R.drawable.ic_regional_tvb,
            "TVB TVB 无线电视 TVB 無綫電視 无线 無線 無綫"),

        // Overseas banks
        bank(Overseas, "www.chase.com", R.string.regional_name_chase, R.drawable.ic_regional_chase,
            "Chase 摩根大通银行 摩根大通銀行 摩根大通 大通银行 大通銀行 JPMorgan Chase", common = true),
        bank(Overseas, "www.bankofamerica.com", R.string.regional_name_boa, R.drawable.ic_regional_boa,
            "Bank of America 美国银行 美國銀行 美银 美銀 BOA BofA"),
        bank(Overseas, "www.citi.com", R.string.regional_name_citi, R.drawable.ic_regional_citi,
            "Citi 花旗银行 花旗銀行 Citibank 花旗"),
        bank(Overseas, "www.wellsfargo.com", R.string.regional_name_wells, R.drawable.ic_regional_wells,
            "Wells Fargo 富国银行 富國銀行 富国 富國"),
        bank(Overseas, "www.capitalone.com", R.string.regional_name_capitalone, R.drawable.ic_regional_capitalone,
            "Capital One 第一资本银行 第一資本銀行 CapitalOne"),
        bank(Overseas, "www.americanexpress.com", R.string.regional_name_amex, R.drawable.ic_regional_amex,
            "American Express 美国运通 美國運通 Amex", inset = true),
        bank(Overseas, "www.barclays.co.uk", R.string.regional_name_barclays, R.drawable.ic_regional_barclays,
            "Barclays 巴克莱银行 巴克萊銀行 巴克莱 巴克萊"),
        bank(Overseas, "www.sc.com", R.string.regional_name_sc, R.drawable.ic_regional_sc,
            "Standard Chartered (incl. Hong Kong) 渣打银行（含香港） 渣打銀行（含香港） 渣打 SCB 渣打香港"),
        bank(Overseas, "www.hsbc.com", R.string.regional_name_hsbcgroup, R.drawable.ic_regional_hsbcgroup,
            "HSBC Group 汇丰集团 滙豐集團 匯豐 汇丰银行 滙豐銀行"),
        bank(Overseas, "www.dbs.com.sg", R.string.regional_name_dbs, R.drawable.ic_regional_dbs,
            "DBS Singapore 星展新加坡 星展银行 星展銀行"),
        bank(Overseas, "www.ubs.com", R.string.regional_name_ubs, R.drawable.ic_regional_ubs,
            "UBS 瑞银集团 瑞銀集團 瑞士银行 瑞士銀行 瑞银 瑞銀"),
        bank(Overseas, "www.db.com", R.string.regional_name_db, R.drawable.ic_regional_db,
            "Deutsche Bank 德意志银行 德意志銀行 德银 德銀"),
        bank(Overseas, "www.jpmorgan.com", R.string.regional_name_jpm, R.drawable.ic_regional_jpm,
            "J.P. Morgan 摩根大通 JPMorgan"),
        bank(Overseas, "www.ocbc.com", R.string.regional_name_ocbc, R.drawable.ic_regional_ocbc,
            "OCBC 华侨银行 華僑銀行 华侨 華僑"),

        // Overseas websites
        site(Overseas, "www.bbc.com", R.string.regional_name_bbc, R.drawable.ic_regional_bbc,
            "BBC 英国广播 英國廣播", common = true),
        site(Overseas, "www.cnn.com", R.string.regional_name_cnn, R.drawable.ic_regional_cnn,
            "CNN 美国有线 美國有線"),
        site(Overseas, "www.reuters.com", R.string.regional_name_reuters, R.drawable.ic_regional_reuters,
            "Reuters 路透社 路透"),
        site(Overseas, "www.nytimes.com", R.string.regional_name_nytimes, R.drawable.ic_regional_nytimes,
            "The New York Times 纽约时报 紐約時報 NYT"),
        site(Overseas, "www.bloomberg.com", R.string.regional_name_bloomberg, R.drawable.ic_regional_bloomberg,
            "Bloomberg 彭博社 彭博"),
        site(Overseas, "www.yahoo.com", R.string.regional_name_yahoo, R.drawable.ic_regional_yahoo,
            "Yahoo 雅虎"),
        site(Overseas, "www.booking.com", R.string.regional_name_booking, R.drawable.ic_regional_booking,
            "Booking.com 缤客 繽客 酒店", common = true),
        site(Overseas, "www.airbnb.com", R.string.regional_name_airbnb, R.drawable.ic_regional_airbnb,
            "Airbnb 爱彼迎 愛彼迎 民宿"),
        site(Overseas, "stackoverflow.com", R.string.regional_name_stackoverflow, R.drawable.ic_regional_stackoverflow,
            "Stack Overflow StackOverflow 编程 程式設計"),
        site(Overseas, "medium.com", R.string.regional_name_medium, R.drawable.ic_regional_medium,
            "Medium 博客 網誌"),
        site(Overseas, "www.pinterest.com", R.string.regional_name_pinterest, R.drawable.ic_regional_pinterest,
            "Pinterest 图片 圖片"),
        site(Overseas, "www.cloudflare.com", R.string.regional_name_cloudflare, R.drawable.ic_regional_cloudflare,
            "Cloudflare CDN"),
    )

    private val byId = entries.associateBy { it.id }

    fun find(id: String): Entry? = byId[id]

    fun visible(snapshot: LocalPurposeRoutes, filter: LocalPurposeFilter, query: String,
                restoreOnly: Boolean, label: (Entry) -> String): List<Entry> {
        if (!snapshot.hasRevision) return emptyList()
        val needle = query.trim()
        if (needle.isEmpty() && !restoreOnly && !filter.isScope && !filter.isWebsiteCategory) return emptyList()
        val host = if ('.' in needle) CustomWebsiteRoute.normalizePastedId(needle)?.let(CustomWebsiteRoute::host)
            else null
        return entries.filter { entry ->
            val saved = snapshot.customRoutes[entry.id]
            when {
                restoreOnly && saved == null -> false
                needle.isNotEmpty() -> entry.matches(needle, host, label(entry)) ||
                    saved?.contains(needle, ignoreCase = true) == true
                restoreOnly || filter == LocalPurposeFilter.Configured -> saved != null
                filter == LocalPurposeFilter.Common -> entry.common
                else -> filter == LocalPurposeFilter.All || filter == entry.category
            }
        }.sortedBy { it.id !in snapshot.customRoutes }
    }
}
