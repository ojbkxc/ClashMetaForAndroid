package com.github.kr328.clash.service

import android.content.Context
import android.os.Parcel
import android.os.SystemClock
import java.util.UUID
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.bridge.ClashException
import com.github.kr328.clash.core.model.*
import com.github.kr328.clash.service.data.Selection
import com.github.kr328.clash.service.model.HomeRouteReadback
import com.github.kr328.clash.service.data.SelectionDao
import com.github.kr328.clash.service.remote.IClashManager
import com.github.kr328.clash.service.remote.ILogObserver
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.route.LocalPurposeRoutes
import com.github.kr328.clash.service.route.LocalAppRoutes
import com.github.kr328.clash.service.clash.module.AppListCacheModule
import com.github.kr328.clash.service.util.sendOverrideChanged
import kotlinx.coroutines.*
import kotlinx.coroutines.channels.ReceiveChannel

class ClashManager(private val context: Context) : IClashManager,
    CoroutineScope by CoroutineScope(Dispatchers.IO) {
    private val store = ServiceStore(context)
    private val nodeShare = NodeShare(context, store)
    private var logReceiver: ReceiveChannel<LogMessage>? = null

    override fun queryTunnelState(): TunnelState {
        return Clash.queryTunnelState()
    }

    companion object {
        // All Binder manager instances share one in-flight sample. A repeated
        // tap must not queue expensive package lookups or controller reads.
        private val activeTrafficBusy = java.util.concurrent.atomic.AtomicBoolean()
    }

    private fun rankingGeneration(expectedProfileId: String): Long? =
        ProfileProcessor.tryRead {
            val active = store.activeProfile?.takeIf { it.toString() == expectedProfileId }
                ?: return@tryRead -1L
            if (!LocalPurposeRoutes.isLoadedProfile(active)) return@tryRead -1L
            StatusProvider.readyGeneration() ?: -1L
        }?.takeIf { it > 0L }

    override suspend fun queryActiveTrafficRanking(expectedProfileId: String): ActiveTrafficRanking? =
        withContext(Dispatchers.IO) {
            if (!activeTrafficBusy.compareAndSet(false, true)) return@withContext null
            try {
                currentCoroutineContext().ensureActive()
                val generation = rankingGeneration(expectedProfileId) ?: return@withContext null
                // Don't hold ProfileProcessor.edit while reading native state.
                // Check generation again after the bounded read and aggregation.
                val pm = context.packageManager
                val packageByUid = HashMap<Int, String?>()
                val sites = HashMap<String, String>()
                val snapshot = Clash.queryActiveTrafficRanking(expectedProfileId, generation, { host ->
                    sites.getOrPut(host) { rankingSite(host) }
                }) { name, uid ->
                    // Rust supplies a real connection owner uid. Go's pinned Android
                    // resolver may return a package or shared-user label without uid;
                    // only accept projected exact singleton packages, never infer
                    // identity from a shared-user label or arbitrary process text.
                    val candidateUid = uid ?: if (!Clash.isRust) AppListCacheModule.rankableUid(name) else null
                    if (candidateUid == null || candidateUid <= 0) false else try {
                        if (!packageByUid.containsKey(candidateUid)) {
                            packageByUid[candidateUid] = pm.getPackagesForUid(candidateUid)?.singleOrNull()
                        }
                        val installed = packageByUid[candidateUid] == name
                        installed && (uid != null ||
                            (AppListCacheModule.rankableUid(name) == candidateUid &&
                                pm.getApplicationInfo(name, 0).uid == candidateUid))
                    } catch (_: Exception) { false }
                }
                currentCoroutineContext().ensureActive()
                snapshot.takeIf { rankingGeneration(expectedProfileId) == generation }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                // Raw native/controller errors may contain private hosts or credentials.
                null
            } catch (_: LinkageError) {
                null
            } finally {
                activeTrafficBusy.set(false)
            }
        }

    private val connectionOwner = UUID.randomUUID()
    private val connectionViews = ActiveConnectionSessions(SystemClock::elapsedRealtime)
    private var connectionExpiry: Pair<UUID, Job>? = null

    @Synchronized private fun openConnectionLease(id: UUID, scope: ConnectionScope) {
        connectionViews.open(id, scope)
        connectionExpiry?.second?.cancel()
        // Use the service manager scope, not the caller's withContext child.
        connectionExpiry = id to this@ClashManager.launch {
            delay(ActiveConnectionSessions.LEASE_MS)
            connectionViews.expire(id)
        }
    }

    @Synchronized private fun closeConnectionLease(id: UUID) {
        connectionViews.close(id)
        if (connectionExpiry?.first == id) {
            connectionExpiry?.second?.cancel()
            connectionExpiry = null
        }
    }

    private fun connectionScope(profileId: String): ConnectionScope? {
        val profile = parseViewId(profileId) ?: return null
        val generation = rankingGeneration(profileId) ?: return null
        return ConnectionScope(if (Clash.isRust) ConnectionEngine.RUST else ConnectionEngine.GO,
            profile, connectionOwner, generation)
    }

    private fun parseViewId(value: String): UUID? =
        if (value.length != 36) null else runCatching { UUID.fromString(value) }
            .getOrNull()?.takeIf { it.toString() == value }

    override suspend fun openActiveConnectionView(expectedProfileId: String, sessionId: String): Boolean =
        withContext(Dispatchers.IO) {
            val id = parseViewId(sessionId) ?: return@withContext false
            val scope = connectionScope(expectedProfileId) ?: return@withContext false
            openConnectionLease(id, scope)
            currentCoroutineContext().ensureActive()
            (connectionScope(expectedProfileId) == scope).also { if (!it) closeConnectionLease(id) }
        }

    override suspend fun closeActiveConnectionView(sessionId: String) {
        parseViewId(sessionId)?.let(::closeConnectionLease)
    }

    override suspend fun sampleActiveConnections(expectedProfileId: String,
        sessionId: String): ActiveConnectionPageWire = withContext(Dispatchers.IO) {
        val id = parseViewId(sessionId) ?: return@withContext connectionFailure(ActiveConnectionPageWire.Status.STALE)
        val scope = connectionScope(expectedProfileId)
            ?: return@withContext connectionFailure(ActiveConnectionPageWire.Status.UNAVAILABLE)
        // Both ranking and explicit details access the same engine tracker.
        if (!activeTrafficBusy.compareAndSet(false, true))
            return@withContext connectionFailure(ActiveConnectionPageWire.Status.BUSY)
        val ticket = connectionViews.reserve(id, scope)
        if (ticket == null) {
            activeTrafficBusy.set(false)
            return@withContext connectionFailure(ActiveConnectionPageWire.Status.STALE)
        }
        try {
            val callContext = currentCoroutineContext()
            val verifier = connectionApplicationVerifier()
            val result = Clash.queryActiveConnectionDetails(scope, { connectionScope(expectedProfileId) },
                ticket.prior, verifier, { callContext.ensureActive() })
            callContext.ensureActive()
            val current = connectionScope(expectedProfileId)
            when (result) {
                is ConnectionSnapshotResult.Available -> {
                    if (!connectionViews.publish(ticket, current, result.snapshot))
                        connectionFailure(ActiveConnectionPageWire.Status.STALE)
                    else connectionPage(id, expectedProfileId, null, 0)
                }
                else -> {
                    connectionViews.publish(ticket, current, null)
                    connectionFailure(when (result) {
                        ConnectionSnapshotResult.Unsupported -> ActiveConnectionPageWire.Status.UNSUPPORTED
                        ConnectionSnapshotResult.Stale -> ActiveConnectionPageWire.Status.STALE
                        ConnectionSnapshotResult.LimitExceeded -> ActiveConnectionPageWire.Status.LIMITED
                        else -> ActiveConnectionPageWire.Status.ERROR
                    })
                }
            }
        } catch (cancelled: CancellationException) {
            connectionViews.cancel(ticket)
            throw cancelled
        } catch (_: Exception) {
            connectionViews.cancel(ticket)
            connectionFailure(ActiveConnectionPageWire.Status.ERROR)
        } catch (_: LinkageError) {
            connectionViews.cancel(ticket)
            connectionFailure(ActiveConnectionPageWire.Status.UNSUPPORTED)
        } finally {
            activeTrafficBusy.set(false)
        }
    }

    override suspend fun queryActiveConnectionPage(expectedProfileId: String, sessionId: String,
        sampleId: String, offset: Int): ActiveConnectionPageWire = withContext(Dispatchers.IO) {
        val id = parseViewId(sessionId) ?: return@withContext connectionFailure(ActiveConnectionPageWire.Status.STALE)
        val sample = parseViewId(sampleId) ?: return@withContext connectionFailure(ActiveConnectionPageWire.Status.STALE)
        connectionPage(id, expectedProfileId, sample, offset)
    }

    private fun connectionPage(session: UUID, profileId: String, sample: UUID?,
        offset: Int): ActiveConnectionPageWire {
        val scope = connectionScope(profileId)
        if (scope == null) {
            closeConnectionLease(session)
            return connectionFailure(ActiveConnectionPageWire.Status.UNAVAILABLE)
        }
        val page = connectionViews.page(session, scope, sample, offset, ActiveConnectionSnapshot.MAX_PAGE_ROWS)
        val wire = ActiveConnectionPageWire.fromPage(session.toString(), offset, page)
        // Estimate in the pure model is intentionally conservative; check exact
        // serialized Android Parcel before calling through Binder as well.
        if (wire.status == ActiveConnectionPageWire.Status.AVAILABLE) {
            val parcel = Parcel.obtain()
            val withinLimit = try {
                wire.writeToParcel(parcel, 0)
                parcel.dataSize() <= ActiveConnectionPageWire.MAX_PARCEL_BYTES
            } catch (_: Exception) { false }
            finally { parcel.recycle() }
            if (!withinLimit) return connectionFailure(ActiveConnectionPageWire.Status.LIMITED)
        }
        val current = connectionScope(profileId)
        return if (current != scope ||
            (page is ActiveConnectionsPage.Available && !connectionViews.acceptsPage(session, current, page.token)))
            connectionFailure(ActiveConnectionPageWire.Status.STALE)
        else wire
    }

    private fun connectionFailure(status: ActiveConnectionPageWire.Status) = ActiveConnectionPageWire(status)

    private fun connectionApplicationVerifier(): (String, Int?) -> Boolean {
        val pm = context.packageManager
        val cache = HashMap<Int, String?>()
        return verifier@{ name, uid ->
            // Connection identity must come from the actual observed flow.
            // A name-only legacy Go label cannot prove the owner after app
            // uninstall/reinstall. Leave it unknown instead of guessing.
            val candidateUid = uid?.takeIf { it > 0 } ?: return@verifier false
            try {
                if (!cache.containsKey(candidateUid))
                    cache[candidateUid] = pm.getPackagesForUid(candidateUid)?.singleOrNull()
                cache[candidateUid] == name && pm.getApplicationInfo(name, 0).uid == candidateUid
            } catch (_: Exception) { false }
        }
    }

    override fun queryTrafficTotal(): Long {
        return Clash.queryTrafficTotal()
    }

    override fun queryProxyGroupNames(excludeNotSelectable: Boolean): List<String> {
        return Clash.queryGroupNames(excludeNotSelectable)
    }

    override fun queryProxyGroup(name: String, proxySort: ProxySort): ProxyGroup {
        return Clash.queryGroup(name, proxySort)
    }

    override fun queryProxyGroupSelections(parent: String, names: List<String>): List<String> =
        Clash.queryProxyGroupSelections(parent, names)

    override suspend fun queryLocalPurposeRoutes(): String =
        ProfileProcessor.edit { LocalPurposeRoutes.query(context) }

    override suspend fun patchLocalPurposeRoute(expectedProfileId: String, expectedRevision: String,
        expectedGeneration: String, purpose: String, group: String): String = ProfileProcessor.edit {
        LocalPurposeRoutes.patch(context, expectedProfileId, expectedRevision, expectedGeneration, purpose, group)
    }

    override suspend fun queryLocalAppRoutes(): String =
        ProfileProcessor.edit { LocalAppRoutes.query(context) }

    override suspend fun patchLocalAppRoute(expectedProfileId: String, expectedRevision: String,
        expectedGeneration: String, packageName: String, group: String, reset: Boolean): String =
        ProfileProcessor.edit {
            LocalAppRoutes.patch(context, expectedProfileId, expectedRevision, expectedGeneration, packageName, group, reset)
        }

    override fun querySelectedHomeProxy(group: String): Proxy? = Clash.querySelectedHomeProxy(group)

    override fun queryHomeRoute(expectedProfileId: String, excludeNotSelectable: Boolean,
                                savedRuleGroup: String): HomeRouteReadback {
        val unavailable = HomeRouteReadback(expectedProfileId)
        // The actual loaded UUID (not a display name or active preference
        // alone) must agree. Read mode and node together under the profile lock.
        if (expectedProfileId.isEmpty() || store.activeProfile?.toString() != expectedProfileId)
            return unavailable
        val result = ProfileProcessor.tryRead {
            val active = store.activeProfile
                ?.takeIf { it.toString() == expectedProfileId } ?: return@tryRead unavailable
            if (!LocalPurposeRoutes.isLoadedProfile(active)) return@tryRead unavailable
            val mode = Clash.queryTunnelState().mode
            val group = when (mode) {
                TunnelState.Mode.Global -> "GLOBAL"
                TunnelState.Mode.Rule -> {
                    val manual = Clash.queryGroupNames(true)
                    val groups = if (excludeNotSelectable) manual else Clash.queryGroupNames(false)
                    HomeRouteReadback.ruleGroup(groups, manual.toSet(), savedRuleGroup)
                }
                else -> null
            }
            // Native freshness is relative to this read, not arrival in UI.
            val sampledAt = android.os.SystemClock.elapsedRealtime()
            val node = group?.let(Clash::querySelectedHomeProxy)
            if (store.activeProfile != active || !LocalPurposeRoutes.isLoadedProfile(active))
                return@tryRead unavailable
            HomeRouteReadback(expectedProfileId, HomeRouteReadback.Status.Confirmed, mode, node, sampledAt)
        }
        if (result != null) return result
        // Busy only permits the UI to retain its previously confirmed display,
        // not accept a new mode or node, and never for a different active UUID.
        return if (store.activeProfile?.toString() == expectedProfileId && StatusProvider.currentProfile != null)
            HomeRouteReadback(expectedProfileId, HomeRouteReadback.Status.Busy) else unavailable
    }
    override suspend fun queryNodeShare(group: String, id: String): String = nodeShare.query(group, id)
    override suspend fun exportNodeShare(group: String, id: String, ticket: String): String? =
        nodeShare.export(group, id, ticket)

    override fun queryConfiguration(): UiConfiguration {
        return Clash.queryConfiguration()
    }

    override fun queryProviders(): ProviderList {
        return ProviderList(Clash.queryProviders())
    }

    override fun queryOverride(slot: Clash.OverrideSlot): ConfigurationOverride {
        return Clash.queryOverride(slot)
    }

    override suspend fun patchSelector(group: String, name: String): Boolean = ProfileProcessor.edit {
        val profile = store.activeProfile ?: return@edit false
        if (!LocalPurposeRoutes.isLoadedProfile(profile)) return@edit false
        currentCoroutineContext().ensureActive()
        // Serialize core mutation and durable persistence with configuration
        // loading/restoration. Once the core accepts, finish the write even if
        // this Binder caller goes away; never save a rejected selection.
        withContext(NonCancellable) {
            rememberAcceptedSelection(profile, { Clash.patchSelector(group, name) }, { store.activeProfile }) {
                SelectionDao().setSelected(Selection(it, group, name))
            }
        }
    }

    override fun patchOverride(slot: Clash.OverrideSlot, configuration: ConfigurationOverride) {
        Clash.patchOverride(slot, configuration)

        if (!Clash.isRust || slot != Clash.OverrideSlot.Session || configuration.mode == null) {
            context.sendOverrideChanged()
        }
    }

    override fun clearOverride(slot: Clash.OverrideSlot) {
        Clash.clearOverride(slot)
    }

    override suspend fun healthCheck(group: String) {
        if (Clash.isRust) {
            return runInterruptible(Dispatchers.IO) { com.github.kr328.clash.core.rust.RustControl.healthCheck(group) }
        }
        return Clash.healthCheck(group).await()
    }

    override suspend fun retestNode(group: String, id: String) = Clash.retestNode(group, id).await()

    override suspend fun tryQuickTest(group: String): Boolean = try {
        Clash.retestNode(group, "", combined = true).await()
        true
    } catch (error: ClashException) {
        // Only a capability miss before dispatch is safe to retry serially.
        if (error.message != "node_separate_checks") throw error
        false
    }

    override suspend fun updateProvider(type: Provider.Type, name: String) {
        return Clash.updateProvider(type, name).await()
    }

    override fun setLogObserver(observer: ILogObserver?) {
        synchronized(this) {
            logReceiver?.cancel()
            logReceiver = null

            if (observer != null) {
                logReceiver = Clash.subscribeLogcat().also { c ->
                    launch {
                        try {
                            while (isActive) {
                                observer.newItem(c.receive())
                            }
                        } catch (e: CancellationException) {
                            // intended behavior
                            // ignore
                        } catch (e: Exception) {
                            Log.w("UI crashed", e)
                        } finally {
                            withContext(NonCancellable) {
                                c.cancel()
                                synchronized(this@ClashManager) {
                                    if (logReceiver === c) logReceiver = null
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
