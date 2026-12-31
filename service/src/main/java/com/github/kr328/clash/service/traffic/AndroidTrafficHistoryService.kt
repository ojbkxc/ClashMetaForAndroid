package com.github.kr328.clash.service.traffic

import android.content.Context
import android.os.SystemClock
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope
import com.github.kr328.clash.service.ProfileProcessor
import com.github.kr328.clash.service.ProfileStorage
import com.github.kr328.clash.service.StatusProvider
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.route.LocalPurposeRoutes
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import kotlinx.coroutines.withContext
import java.util.TimeZone
import java.util.UUID

/** Actual service-side admission adapter. Deliberately no Binder methods or
 * engine source registration yet; root integrates only proven source adapters.
 * RemoteService, TunService, StatusProvider share the private :background process.
 */
internal class AndroidTrafficHistoryService(context: Context) {
    private val app = context.applicationContext
    private val preferences = ServiceStore(app)
    private data class OwnedView(val caller: UUID, val serviceNonce: UUID)
    private var ownedView: OwnedView? = null
    @Volatile private var retired = false

    // A stale RemoteService instance must never close/reuse the next manager's
    // view, even if a caller reused the same external UUID.
    @Synchronized private fun own(caller: UUID): UUID? {
        if (retired) return null
        ownedView?.takeIf { it.caller == caller }?.let { return it.serviceNonce }
        ownedView?.let { existing()?.close(it.serviceNonce) }
        return UUID.randomUUID().also { ownedView = OwnedView(caller, it) }
    }
    @Synchronized private fun nonce(caller: UUID): UUID? =
        ownedView?.takeIf { !retired && it.caller == caller }?.serviceNonce

    companion object {
        private val ownerEpoch = UUID.randomUUID()
        private var coordinator: TrafficHistoryCoordinator? = null
        @Synchronized private fun singleton(context: Context): TrafficHistoryCoordinator? {
            coordinator?.let { return it }
            // Dedicated app-private path excluded from backup, imported/pending and SAF.
            val root = context.noBackupFilesDir.canonicalFile
            val path = root.resolve("traffic-history-v2")
            if (path.canonicalFile != path.absoluteFile) return null
            val store = AndroidTrafficHistoryAuthority.acquire(path) ?: return null
            return TrafficHistoryCoordinator(store).also { coordinator = it }
        }
        @Synchronized private fun existing() = coordinator

        /** Invoked under the existing profile deletion lock after main profile
         * removal. A false result is only a finite redacted cleanup indicator. */
        fun deleteRemovedProfile(context: Context, profileId: UUID): Boolean = try {
            val dir = context.noBackupFilesDir.canonicalFile.resolve("traffic-history-v2")
            if (!dir.exists()) true
            else singleton(context.applicationContext)?.deleteProfile(profileId) == true
        } catch (_: Exception) { false }

    }

    private val engine: ConnectionEngine get() = if (Clash.isRust) ConnectionEngine.RUST else ConnectionEngine.GO

    private fun parseId(value: String): UUID? =
        if (value.length != 36) null else try {
            UUID.fromString(value).takeIf { it.toString() == value }
        } catch (_: IllegalArgumentException) { null }

    /** Only under ProfileProcessor.tryHistoryAccess. A saved preference alone
     * is insufficient; verify imported Room identity + settled installed primary.
     * Legitimately disconnected selected profiles remain eligible for read/clear. */
    private suspend fun selected(expected: UUID): TrafficHistoryScope? {
        if (retired || preferences.activeProfile != expected || !ImportedDao().exists(expected)) return null
        val directory = app.importedDir.resolve(expected.toString())
        if (ProfileStorage.hasUnresolvedBackup(directory)) return null
        val primary = directory.resolve("config.yaml")
        if (retired || !primary.isFile || primary.length() <= 0L || preferences.activeProfile != expected) return null
        return TrafficHistoryScope(engine, expected)
    }

    /** Readiness check used under profile lock, not suspend or re-entering it. */
    private fun ready(expected: UUID): ConnectionScope? {
        if (retired || preferences.activeProfile != expected || !LocalPurposeRoutes.isLoadedProfile(expected)) return null
        val generation = StatusProvider.readyGeneration()?.takeIf { it > 0L } ?: return null
        if (retired || preferences.activeProfile != expected || !LocalPurposeRoutes.isLoadedProfile(expected) ||
            StatusProvider.readyGeneration() != generation) return null
        return ConnectionScope(engine, expected, ownerEpoch, generation)
    }

    private suspend fun <T : Any> admitted(unavailable: T, block: suspend () -> T): T =
        withContext(Dispatchers.IO) {
            try {
                currentCoroutineContext().ensureActive()
                ProfileProcessor.tryHistoryAccess {
                    currentCoroutineContext().ensureActive()
                    if (retired) unavailable else block()
                } ?: unavailable
            } catch (cancelled: CancellationException) { throw cancelled }
            catch (_: Exception) { unavailable }
            catch (_: LinkageError) { unavailable }
        }

    suspend fun openView(expectedProfileId: String, viewId: String): Boolean = admitted(false) {
        val expected = parseId(expectedProfileId) ?: return@admitted false
        val view = parseId(viewId) ?: return@admitted false
        val selection = selected(expected) ?: return@admitted false
        val nonce = own(view) ?: return@admitted false
        singleton(app)?.open(nonce, selection, SystemClock.elapsedRealtime()) ?: false
    }

    @Synchronized
    fun closeView(viewId: String): Boolean {
        val caller = parseId(viewId) ?: return false
        val owned = ownedView?.takeIf { it.caller == caller } ?: return false
        ownedView = null
        existing()?.close(owned.serviceNonce)
        return true
    }

    /** Existing RemoteService teardown revokes only this manager's view. */
    fun retireOwned() {
        // Fence ACK/read permission immediately; manager cleanup can execute on
        // an IO dispatcher after this flag is published, not a VPN readiness lock.
        retired = true
        val owned = synchronized(this) { ownedView.also { ownedView = null } } ?: return
        existing()?.close(owned.serviceNonce)
    }

    private class Preflight(val admission: TrafficHistoryCoordinator.Admission?)
    suspend fun prepareCapture(expectedProfileId: String, viewId: String): TrafficHistoryCoordinator.Admission? =
        admitted(Preflight(null)) {
            val expected = parseId(expectedProfileId) ?: return@admitted Preflight(null)
            val view = parseId(viewId)?.let(::nonce) ?: return@admitted Preflight(null)
            val c = existing() ?: return@admitted Preflight(null) // read-only/unsupported won't create writer
            val selection = selected(expected)
            val zone = TimeZone.getDefault().id.let { if (it == "GMT") "UTC" else it }
            Preflight(c.preflightWithRenewal(view, selection, ready(expected), zone,
                System.currentTimeMillis(), SystemClock.elapsedRealtime(), SystemClock.elapsedRealtimeNanos(),
                allowRustBuffer = true))
        }.admission

    /** Confirm the exact preflight renewal after ordinary/native result; no
     * network, database read, new lease or deadline extension. */
    fun confirmRenewal(renewal: TrafficHistoryCoordinator.Renewal): Boolean {
        val actual = currentReadyScope(renewal.scope.profileId.toString()) ?: return false
        val selected = TrafficHistoryScope(actual.engine, actual.profileId)
        return existing()?.renewalCurrent(renewal, selected, actual, SystemClock.elapsedRealtime()) == true
    }

    /** Used solely as same-response core source pre/post callbacks. Never
     * query Room or hold a profile lock during the engine/controller request. */
    fun currentReadyScope(expectedProfileId: String): ConnectionScope? {
        val id = parseId(expectedProfileId) ?: return null
        return ProfileProcessor.tryRead { ReadyScope(ready(id)) }?.scope
    }

    private class ReadyScope(val scope: ConnectionScope?)

    fun currentDataEpoch(permit: TrafficHistoryCoordinator.Permit): UUID? {
        val scope = currentReadyScope(permit.lease.scope.profileId.toString()) ?: return null
        val selected = TrafficHistoryScope(scope.engine, scope.profileId)
        return existing()?.currentDataEpoch(permit, selected, scope, SystemClock.elapsedRealtime())
    }

    fun finishObservation(permit: TrafficHistoryCoordinator.Permit, accept: () -> Boolean): Boolean {
        val scope = currentReadyScope(permit.lease.scope.profileId.toString()) ?: return false
        val selected = TrafficHistoryScope(scope.engine, scope.profileId)
        return existing()?.finishObservation(permit, selected, scope, SystemClock.elapsedRealtime(), accept) == true
    }

    fun cancelCapture(permit: TrafficHistoryCoordinator.Permit) { existing()?.cancel(permit) }

    suspend fun complete(permit: TrafficHistoryCoordinator.Permit,
                         receipt: TrafficHistoryCoordinator.SourceReceipt): TrafficHistoryCoordinator.Outcome {
        val result = admitted(TrafficHistoryCoordinator.Outcome.STALE) {
            val c = existing() ?: return@admitted TrafficHistoryCoordinator.Outcome.STALE
            val id = permit.lease.scope.profileId
            c.complete(permit, selected(id), ready(id), receipt,
                System.currentTimeMillis(), SystemClock.elapsedRealtime()) { ready(id) }
        }
        if (result == TrafficHistoryCoordinator.Outcome.STALE) cancelCapture(permit)
        return result
    }

    private class Retry(val result: TrafficHistoryCoordinator.Outcome?)
    suspend fun retryPending(expectedProfileId: String, viewId: String): TrafficHistoryCoordinator.Outcome? =
        admitted(Retry(TrafficHistoryCoordinator.Outcome.STALE)) {
            val id = parseId(expectedProfileId) ?: return@admitted Retry(TrafficHistoryCoordinator.Outcome.STALE)
            val view = parseId(viewId)?.let(::nonce) ?: return@admitted Retry(TrafficHistoryCoordinator.Outcome.STALE)
            val c = existing() ?: return@admitted Retry(null)
            Retry(c.retry(view, selected(id), ready(id), System.currentTimeMillis(),
                SystemClock.elapsedRealtime()) { ready(id) })
        }.result

    suspend fun readAll(expectedProfileId: String): TrafficHistoryRead = admitted(TrafficHistoryRead.Unavailable) {
        val id = parseId(expectedProfileId) ?: return@admitted TrafficHistoryRead.Unavailable
        val selected = selected(id) ?: return@admitted TrafficHistoryRead.Unavailable
        // Opening storage for an authorized read does not start VPN or sample.
        singleton(app)?.readAll(selected, selected, System.currentTimeMillis()) ?: TrafficHistoryRead.Unavailable
    }

    suspend fun clear(expectedProfileId: String, expectedEngine: ConnectionEngine,
                      expectedEpoch: UUID, expectedRevision: Long): TrafficHistoryClearResult =
        admitted(TrafficHistoryClearResult.Unavailable) {
            val id = parseId(expectedProfileId) ?: return@admitted TrafficHistoryClearResult.Stale
            val expected = TrafficHistoryScope(expectedEngine, id)
            val selected = selected(id) ?: return@admitted TrafficHistoryClearResult.Stale
            if (expected != selected || expectedRevision <= 0) return@admitted TrafficHistoryClearResult.Stale
            singleton(app)?.clear(expected, selected, expectedEpoch, expectedRevision, System.currentTimeMillis())
                ?: TrafficHistoryClearResult.Unavailable
        }
}
