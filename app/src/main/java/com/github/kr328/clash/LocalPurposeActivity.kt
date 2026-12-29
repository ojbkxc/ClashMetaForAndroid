package com.github.kr328.clash

import android.os.DeadObjectException
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.design.LocalPurposeDesign
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalAppRoutes
import com.github.kr328.clash.design.model.LocalPurposeStatus
import com.github.kr328.clash.remote.Remote
import com.github.kr328.clash.util.PurposePendingReads
import com.github.kr328.clash.util.PurposeSaveResult
import com.github.kr328.clash.util.canSubmitPurposeChoice
import com.github.kr328.clash.util.classifyPurposeSave
import com.github.kr328.clash.util.parseLocalPurposeRoutes
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import kotlinx.coroutines.withTimeoutOrNull

/** Dedicated service/website routes editor, entered only from confirmed rule mode.
 * A persisted edit and a loaded supplement are separate receipts. */
class LocalPurposeActivity : BaseActivity<LocalPurposeDesign>() {
    override suspend fun main() {
        val page = LocalPurposeDesign(this)
        setContentDesign(page)

        var latest: LocalPurposeRoutes? = null
        // Keep the known persistence identity for bounded retry even when a
        // poll fails; it does not authorize edits while readback is unknown.
        var pendingBasis: LocalPurposeRoutes? = null
        val pendingReads = PurposePendingReads()
        val polls = Channel<PurposePendingReads.Identity>(Channel.CONFLATED)
        var pollJob: Job? = null
        var scheduled: PurposePendingReads.Identity? = null
        var closing = false
        var appRoutingOpening = false
        fun alive() = !closing && !isFinishing && !isDestroyed

        fun stopPolling(reset: Boolean = false) {
            pollJob?.cancel()
            pollJob = null
            scheduled = null
            // Discard a timer already delivered to the channel.
            polls.tryReceive()
            if (reset) pendingReads.reset()
        }

        fun schedulePolling() {
            val token = pendingReads.token(pendingBasis)
            if (token == null || !alive() || !activityStarted) {
                stopPolling(reset = token == null)
                return
            }
            if (scheduled == token) return
            stopPolling()
            val wait = pendingReads.nextDelay(pendingBasis) ?: return
            scheduled = token
            pollJob = launch {
                delay(wait)
                polls.trySend(token)
            }
        }

        suspend fun read(timeoutMillis: Long): LocalPurposeRoutes? {
            val result: Pair<TunnelState.Mode, LocalPurposeRoutes?>? = withTimeoutOrNull(timeoutMillis) {
                withContext(Dispatchers.IO) {
                    val resource = Remote.service.remote
                    val remote = resource.get()
                    try {
                        if (!resource.isCurrent(remote)) return@withContext null
                        val manager = remote.clash()
                        val mode = manager.queryTunnelState().mode
                        if (mode != TunnelState.Mode.Rule)
                            return@withContext if (resource.isCurrent(remote)) mode to null else null
                        val snapshot = parseLocalPurposeRoutes(manager.queryLocalPurposeRoutes())
                        // The snapshot read and mode check must belong to the
                        // same remote. A replaced Binder cannot authorize a choice.
                        val after = manager.queryTunnelState().mode
                        if (!resource.isCurrent(remote)) null
                        else after to snapshot.takeIf { after == TunnelState.Mode.Rule }
                    } catch (dead: DeadObjectException) {
                        // Read only; a new service event will request a fresh receipt.
                        resource.reset(remote)
                        null
                    }
                }
            }
            if (result != null && result.first != TunnelState.Mode.Rule) {
                closing = true
                stopPolling(reset = true)
                finish()
                return null
            }
            return result?.second
        }

        suspend fun safeRead(timeoutMillis: Long): LocalPurposeRoutes? = try {
            read(timeoutMillis)
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) { null }

        suspend fun refresh(forcePresentation: Boolean = false, fromPoll: Boolean = false) {
            if (!activityStarted || !alive()) return
            val result = safeRead(5000L)
            if (!alive()) return
            val previous = latest
            latest = result
            if (result != null || !fromPoll) pendingBasis = result
            // A save may have been queued while the earlier refresh was
            // suspended. Don't clear its saving feedback or re-enable controls.
            if (!page.savePending) {
                if (result == null) page.showFailure()
                else if (forcePresentation || result != previous) page.update(result)
            }
            schedulePolling()
        }

        suspend fun save(outgoing: LocalPurposeDesign.Request.Save) {
            stopPolling(reset = true)
            pendingBasis = null
            if (!activityStarted || !alive() ||
                !canSubmitPurposeChoice(outgoing.snapshot, latest, outgoing.purpose, outgoing.group)) {
                if (!alive()) return
                val current = latest
                if (activityStarted && current != null)
                    page.update(current.copy(status = LocalPurposeStatus.Conflict, failure = null))
                else page.showFailure()
                latest = null
                return
            }
            // Pin the write to a single remote. A lost Binder result is an
            // unknown outcome, not permission to replay the write.
            val patched: LocalPurposeRoutes? = try {
                withTimeoutOrNull(8000L) {
                    withContext(Dispatchers.IO) {
                        val resource = Remote.service.remote
                        val remote = resource.get()
                        try {
                            if (!resource.isCurrent(remote)) return@withContext null
                            val manager = remote.clash()
                            if (manager.queryTunnelState().mode != TunnelState.Mode.Rule ||
                                !resource.isCurrent(remote)) return@withContext null
                            val receipt = parseLocalPurposeRoutes(manager.patchLocalPurposeRoute(
                                outgoing.snapshot.profileId, outgoing.snapshot.revision,
                                outgoing.snapshot.generation, outgoing.purpose, outgoing.group))
                            // The write may have persisted just as the mode
                            // changed. Read back (never retry) and leave this
                            // rule-only screen if Rule is no longer active.
                            val modeAfter = manager.queryTunnelState().mode
                            receipt.takeIf { modeAfter == TunnelState.Mode.Rule && resource.isCurrent(remote) }
                        } catch (dead: DeadObjectException) {
                            resource.reset(remote)
                            null
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) { null }
            if (!alive()) return

            // Query only if reply is lost. Exact identity and full maps are
            // required, rather than assuming the requested target was saved.
            val observed = patched ?: safeRead(3500L)
            if (!alive()) return
            val outcome = classifyPurposeSave(outgoing.snapshot, observed,
                outgoing.purpose, outgoing.group, directReply = patched != null)
            when (outcome) {
                PurposeSaveResult.Saved -> {
                    val verified = requireNotNull(observed)
                    latest = verified
                    page.update(verified, savedPurpose = outgoing.purpose)
                }
                PurposeSaveResult.Rejected, PurposeSaveResult.UnchangedInvalid -> {
                    latest = observed
                    page.update(requireNotNull(observed))
                }
                PurposeSaveResult.Conflict -> {
                    latest = null
                    page.update(requireNotNull(observed).copy(status = LocalPurposeStatus.Conflict, failure = null))
                }
                PurposeSaveResult.Unverified -> {
                    latest = null
                    page.showFailure()
                }
            }
            pendingBasis = latest
            schedulePolling()
        }

        var latestApps: LocalAppRoutes? = null
        var appPoll: Job? = null
        var remainingAppPolls = 0
        val appPolls = Channel<Unit>(Channel.CONFLATED)

        fun stopAppPolling() {
            appPoll?.cancel()
            appPoll = null
            appPolls.tryReceive()
        }

        suspend fun readApps(): LocalAppRoutes? = try {
            withTimeoutOrNull(5000L) {
                withContext(Dispatchers.IO) {
                    val resource = Remote.service.remote
                    val remote = resource.get()
                    try {
                        if (!resource.isCurrent(remote)) return@withContext null
                        val manager = remote.clash()
                        if (manager.queryTunnelState().mode != TunnelState.Mode.Rule) return@withContext null
                        val snapshot = parseLocalAppRoutes(manager.queryLocalAppRoutes())
                        snapshot.takeIf { resource.isCurrent(remote) && manager.queryTunnelState().mode == TunnelState.Mode.Rule }
                    } catch (dead: DeadObjectException) {
                        resource.reset(remote)
                        null
                    }
                }
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) { null }

        fun scheduleAppPolling() {
            stopAppPolling()
            if (page.isAppTab && activityStarted && latestApps?.status == "pending" && remainingAppPolls > 0) {
                remainingAppPolls--
                appPoll = launch { delay(2000); appPolls.trySend(Unit) }
            }
        }

        suspend fun refreshApps(reloadCatalog: Boolean) {
            if (!activityStarted || !alive() || !page.isAppTab) return
            val catalog = if (reloadCatalog) try { installedRouteApps(this@LocalPurposeActivity) }
                catch (cancelled: CancellationException) { throw cancelled }
                catch (_: Exception) { null } else null
            val snapshot = readApps()
            if (!alive() || !activityStarted || !page.isAppTab) return
            latestApps = snapshot
            page.updateApps(snapshot, catalog, failed = snapshot == null || reloadCatalog && catalog == null)
            scheduleAppPolling()
        }

        suspend fun saveApp(outgoing: LocalPurposeDesign.Request.AppSave) {
            stopAppPolling()
            val basis = latestApps
            if (!activityStarted || !alive() || !page.isAppTab ||
                basis == null || !basis.sameVersion(outgoing.snapshot) ||
                (if (outgoing.reset || outgoing.group.isEmpty()) !basis.canRestore
                    else !basis.canEdit || outgoing.group !in basis.selectableGroups)) {
                latestApps = null
                page.updateApps(null, failed = true)
                return
            }
            val patched = try {
                withTimeoutOrNull(8000L) {
                    withContext(Dispatchers.IO) {
                        val resource = Remote.service.remote
                        val remote = resource.get()
                        try {
                            if (!resource.isCurrent(remote)) return@withContext null
                            val manager = remote.clash()
                            if (manager.queryTunnelState().mode != TunnelState.Mode.Rule || !resource.isCurrent(remote))
                                return@withContext null
                            val snapshot = parseLocalAppRoutes(manager.patchLocalAppRoute(
                                basis.profileId, basis.revision, basis.generation, outgoing.packageName,
                                outgoing.group, outgoing.reset))
                            snapshot.takeIf { resource.isCurrent(remote) && manager.queryTunnelState().mode == TunnelState.Mode.Rule }
                        } catch (dead: DeadObjectException) {
                            resource.reset(remote)
                            null
                        }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) { null }
            // A lost response is not authorization to replay a mutation.
            val observed = patched ?: readApps()
            if (!alive() || !activityStarted || !page.isAppTab) return
            val verified = observed != null && basis.verifiesEdit(observed, outgoing.packageName, outgoing.group, outgoing.reset)
            latestApps = observed.takeIf { verified }
            page.updateApps(latestApps, failed = !verified,
                highlight = outgoing.packageName.takeIf { verified && !outgoing.reset && outgoing.group.isNotEmpty() })
            remainingAppPolls = 8
            scheduleAppPolling()
        }

        try {
            // BaseActivity always enqueues ActivityStart, including if it arrived
            // before the content view was attached. Read once from that event.
            while (isActive && alive()) {
                select<Unit> {
                    // A queued explicit save has priority over background
                    // observations; the service still enforces CAS under lock.
                    page.requests.onReceive {
                        when (it) {
                            LocalPurposeDesign.Request.AppRouting -> {
                                if (alive() && activityStarted && !appRoutingOpening) {
                                    appRoutingOpening = true
                                    startActivity(AccessControlActivity::class.intent)
                                }
                            }
                            LocalPurposeDesign.Request.Refresh -> {
                                stopAppPolling()
                                stopPolling(reset = true)
                                refresh(forcePresentation = true)
                            }
                            LocalPurposeDesign.Request.AppTab, LocalPurposeDesign.Request.AppRefresh -> {
                                stopPolling(reset = true)
                                remainingAppPolls = 8
                                refreshApps(reloadCatalog = true)
                            }
                            is LocalPurposeDesign.Request.AppSave -> saveApp(it)
                            is LocalPurposeDesign.Request.Save -> save(it)
                        }
                    }
                    events.onReceive {
                        var event = it
                        var refreshNeeded = false
                        // Coalesce already queued lifecycle/profile events; don't
                        // hash and query the same large profile repeatedly.
                        for (index in 0 until 64) {
                            when (event) {
                                Event.ActivityStart -> {
                                    appRoutingOpening = false
                                    stopPolling(reset = true)
                                    refreshNeeded = true
                                }
                                Event.ActivityStop -> {
                                    stopPolling(reset = true)
                                    stopAppPolling()
                                    page.invalidateApps()
                                    latestApps = null
                                }
                                Event.ProfileChanged, Event.ProfileLoaded,
                                Event.ProfileUpdateCompleted, Event.ProfileUpdateFailed,
                                Event.ServiceRecreated, Event.ClashStart, Event.ClashStop -> refreshNeeded = true
                                else -> Unit
                            }
                            if (index == 63) break
                            event = events.tryReceive().getOrNull() ?: break
                        }
                        if (refreshNeeded && activityStarted) {
                            if (page.isAppTab) {
                                remainingAppPolls = 8
                                refreshApps(reloadCatalog = true)
                            } else refresh()
                        }
                    }
                    appPolls.onReceive {
                        appPoll = null
                        if (page.isAppTab && activityStarted) refreshApps(reloadCatalog = false)
                    }
                    polls.onReceive {
                        if (scheduled == it) {
                            pollJob = null
                            scheduled = null
                            if (pendingReads.token(pendingBasis) == it && activityStarted) refresh(fromPoll = true)
                        }
                    }
                }
            }
        } finally {
            stopPolling(reset = true)
            polls.close()
            stopAppPolling()
            appPolls.close()
        }
    }
}
