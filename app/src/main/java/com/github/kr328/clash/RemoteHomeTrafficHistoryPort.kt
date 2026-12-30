package com.github.kr328.clash

import com.github.kr328.clash.core.model.ActiveTrafficRanking
import com.github.kr328.clash.common.Global
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.service.remote.IClashManager
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import com.github.kr328.clash.service.traffic.TrafficHistoryWire
import java.util.UUID
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withTimeoutOrNull

/** Actual private Binder adapter, with exactly one manager resolution per action. */
internal fun remoteHomeTrafficHistoryPort(): HomeTrafficHistoryPort = ScopedHomeTrafficHistoryPort(
    resolve = {
        val resource = Remote.service.remote
        val remote = resource.get()
        if (!resource.isCurrent(remote)) null
        else {
            val manager = remote.clash()
            if (!resource.isCurrent(remote)) null
            else RemoteHistoryManager(manager) { resource.isCurrent(remote) }
        }
    },
    elapsedMillis = android.os.SystemClock::elapsedRealtime,
    closeOwner = { manager, nonce ->
        // Best-effort close only the original handle and nonce even if the
        // binding changed. Never bind a new manager from a retired view.
        Global.launch(Dispatchers.IO) {
            try { withTimeoutOrNull(750L) { manager.close(nonce) } }
            catch (_: Exception) { }
        }
    },
)

private class RemoteHistoryManager(
    private val manager: IClashManager, private val current: () -> Boolean,
) : HistoryBoundManager {
    override fun isCurrent() = current()

    override suspend fun readAll(expected: TrafficHistoryScope): TrafficHistoryRead =
        TrafficHistoryWire.decodeRead(manager.queryTrafficHistory(expected.profileId.toString()), expected)

    override suspend fun clear(expected: TrafficHistoryScope, epoch: UUID, revision: Long): TrafficHistoryClearResult =
        TrafficHistoryWire.decodeClear(manager.clearTrafficHistory(expected.profileId.toString(), expected.engine.name,
            epoch.toString(), revision), expected, epoch, revision, expectedEverRecorded = true)

    override suspend fun open(expected: TrafficHistoryScope, viewId: UUID): Boolean =
        manager.openTrafficHistoryView(expected.profileId.toString(), viewId.toString())

    override suspend fun close(viewId: UUID) = manager.closeTrafficHistoryView(viewId.toString())

    override suspend fun sample(expected: TrafficHistoryScope, viewId: UUID?): ActiveTrafficRanking? =
        if (viewId == null) manager.queryActiveTrafficRanking(expected.profileId.toString())
        else manager.queryActiveTrafficRankingWithHistory(expected.profileId.toString(), viewId.toString())
}
