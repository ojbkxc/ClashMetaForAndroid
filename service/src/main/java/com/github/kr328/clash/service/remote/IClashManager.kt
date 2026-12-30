package com.github.kr328.clash.service.remote

import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.*
import com.github.kr328.clash.service.model.HomeRouteReadback
import com.github.kr328.kaidl.BinderInterface

@BinderInterface
interface IClashManager {
    fun queryTunnelState(): TunnelState
    fun queryTrafficTotal(): Long
    fun queryProxyGroupNames(excludeNotSelectable: Boolean): List<String>
    fun queryProxyGroup(name: String, proxySort: ProxySort): ProxyGroup
    fun queryConfiguration(): UiConfiguration
    fun queryProviders(): ProviderList

    suspend fun patchSelector(group: String, name: String): Boolean

    suspend fun healthCheck(group: String)
    suspend fun updateProvider(type: Provider.Type, name: String)

    fun queryOverride(slot: Clash.OverrideSlot): ConfigurationOverride
    fun patchOverride(slot: Clash.OverrideSlot, configuration: ConfigurationOverride)
    fun clearOverride(slot: Clash.OverrideSlot)

    fun setLogObserver(observer: ILogObserver?)
    suspend fun retestNode(group: String, id: String)
    fun queryProxyGroupSelections(parent: String, names: List<String>): List<String>
    suspend fun queryLocalPurposeRoutes(): String
    suspend fun patchLocalPurposeRoute(expectedProfileId: String, expectedRevision: String, expectedGeneration: String, purpose: String, group: String): String
    fun querySelectedHomeProxy(group: String): Proxy?
    suspend fun queryNodeShare(group: String, id: String): String
    suspend fun exportNodeShare(group: String, id: String, ticket: String): String?
    fun queryHomeRoute(expectedProfileId: String, excludeNotSelectable: Boolean, savedRuleGroup: String): HomeRouteReadback
    suspend fun tryQuickTest(group: String): Boolean
    suspend fun queryActiveTrafficRanking(expectedProfileId: String): ActiveTrafficRanking?
    suspend fun openTrafficHistoryView(expectedProfileId: String, viewId: String): Boolean
    suspend fun closeTrafficHistoryView(viewId: String)
    suspend fun queryActiveTrafficRankingWithHistory(expectedProfileId: String, viewId: String): ActiveTrafficRanking?
    suspend fun queryTrafficHistory(expectedProfileId: String): String
    suspend fun clearTrafficHistory(expectedProfileId: String, expectedEngine: String,
        expectedEpoch: String, expectedRevision: Long): String
    suspend fun openActiveConnectionView(expectedProfileId: String, sessionId: String): Boolean
    suspend fun sampleActiveConnections(expectedProfileId: String, sessionId: String): ActiveConnectionPageWire
    suspend fun queryActiveConnectionPage(expectedProfileId: String, sessionId: String,
        sampleId: String, offset: Int): ActiveConnectionPageWire
    suspend fun closeActiveConnectionView(sessionId: String)
    suspend fun queryLocalAppRoutes(): String
    suspend fun patchLocalAppRoute(expectedProfileId: String, expectedRevision: String, expectedGeneration: String,
        packageName: String, group: String, reset: Boolean): String

    // Rust-only first-screen read. Long.MIN_VALUE is the reserved missing
    // receipt; a measured 0/0 is valid but hidden. Old Go ABI unchanged.
    fun queryRustHomeTrafficTotal(expectedProfileId: String, expectedGeneration: Long): Long
}