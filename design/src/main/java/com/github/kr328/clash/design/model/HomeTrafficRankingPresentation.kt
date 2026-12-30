package com.github.kr328.clash.design.model

import com.github.kr328.clash.core.model.ActiveTrafficRanking

/**
 * In-memory presentation cache only. Keep a last observed positive ranking
 * while its verified profile is unchanged, not a persisted traffic ledger.
 * A failed/empty read, pause or prior service session is never live data.
 * Profile uncertainty hides rows until the current profile is read back.
 */
class HomeTrafficRankingPresentation {
    private var profileId: String? = null
    private var confirmed = false
    private var lastPositive: ActiveTrafficRanking? = null
    private var fresh = false

    val snapshot: ActiveTrafficRanking? get() = lastPositive.takeIf { confirmed }
    val live: Boolean get() = confirmed && fresh && snapshot != null

    fun confirmProfile(currentProfileId: String?) {
        if (profileId != currentProfileId) {
            lastPositive = null
            fresh = false
            profileId = currentProfileId
        }
        confirmed = currentProfileId != null
    }

    fun invalidateProfileConfirmation() {
        confirmed = false
        fresh = false
    }

    fun pause() {
        fresh = false
    }

    fun observe(incoming: ActiveTrafficRanking?) {
        if (!confirmed) return
        val positive = HomeTrafficRankingDisplay.visibleSnapshot(incoming)?.takeIf { it.profileId == profileId }
        fresh = positive != null
        if (positive != null) lastPositive = positive
    }

    fun canOpenConnections(expectedProfileId: String?, visible: Boolean): Boolean =
        live && HomeTrafficRankingDisplay.canOpenConnections(snapshot, expectedProfileId, visible)
}
