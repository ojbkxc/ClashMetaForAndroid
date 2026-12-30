package com.github.kr328.clash.service.traffic

import com.github.kr328.clash.service.model.PurposeDomainCatalog
import okhttp3.HttpUrl

/** Local PSL only; no DNS, no network, no raw-host fallback. */
internal object HistorySiteLabels {
    fun label(host: String, catalogOnly: Boolean): String? {
        if (!TrafficHistoryStore.labelOk(TrafficHistoryDimension.WEBSITE, host) || host.startsWith("service:"))
            return null
        val canonical = try {
            HttpUrl.Builder().scheme("https").host(host).build().host.takeIf { it == host }
        } catch (_: IllegalArgumentException) { null } ?: return null
        val root = try {
            HttpUrl.Builder().scheme("https").host(canonical).build().topPrivateDomain()?.takeIf {
                TrafficHistoryStore.labelOk(TrafficHistoryDimension.WEBSITE, it)
            }
        } catch (_: IllegalArgumentException) { null } ?: return null
        if (catalogOnly) return if (root == canonical) PurposeDomainCatalog.serviceIdForAggregatedRoot(root) else null
        return PurposeDomainCatalog.serviceId(canonical) ?: root
    }
}
