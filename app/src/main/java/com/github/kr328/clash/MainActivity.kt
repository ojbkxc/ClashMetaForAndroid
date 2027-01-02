package com.github.kr328.clash

import android.content.BroadcastReceiver
import android.content.Context
import android.content.Intent
import android.content.IntentFilter
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.remote.Remote
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import androidx.lifecycle.lifecycleScope
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import com.github.kr328.clash.common.log.DiagnosticJournal
import com.github.kr328.clash.common.log.TunDiagnosticStage
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.constants.Permissions
import com.github.kr328.clash.common.compat.registerReceiverCompat
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.design.model.HomeTrafficHistoryPresentation
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.design.MainDesign
import com.github.kr328.clash.design.model.HomeAccountPresentation
import com.github.kr328.clash.design.model.HomeStartIssue
import com.github.kr328.clash.service.RustVpnStartIssue
import com.github.kr328.clash.design.model.HomeAllowanceFormat
import com.github.kr328.clash.design.model.HomeProxyCardTitle
import com.github.kr328.clash.design.model.RouteLatencyLabel
import com.github.kr328.clash.design.model.RouteNodePresentation
import com.github.kr328.clash.design.model.LocalPurposeRecovery
import com.github.kr328.clash.util.parseLocalPurposeRoutes
import com.github.kr328.clash.service.model.HomeRouteReadback
import com.github.kr328.clash.service.model.Profile
import kotlinx.coroutines.withTimeoutOrNull
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.util.startClashService
import com.github.kr328.clash.util.stopClashService
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.SessionIdentity
import com.github.kr328.clash.v2board.V2BoardSession
import com.github.kr328.clash.v2board.SyncLog
import com.github.kr328.clash.v2board.V2BoardSync
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Job
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.delay
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.selects.select
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.TimeUnit
import com.github.kr328.clash.design.R as DesignR

class MainActivity : BaseActivity<MainDesign>() {
    companion object {
        private const val ACCOUNT_REFRESH_COOLDOWN_MS = 60_000L
        private const val ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS = 300_000L
        private const val CONNECTION_STATUS_TIMEOUT_MS = 30_000L
        fun startFromQuickControl(context: android.content.Context): Intent =
            Intent(context, MainActivity::class.java)
                .setAction(Intents.ACTION_START_CLASH)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP)
        private val dateFormat = object : ThreadLocal<SimpleDateFormat>() {
            override fun initialValue(): SimpleDateFormat {
                return SimpleDateFormat("yyyy-MM-dd", Locale.getDefault())
            }
        }
    }

    private var accountRefreshJob: Job? = null
    private var lastAccountRefreshTime = 0L
    private var accountRefreshCooldown = ACCOUNT_REFRESH_COOLDOWN_MS
    private var refreshedIdentity: SessionIdentity? = null
    private var rejectedIdentity: SessionIdentity? = null
    private var confirmedIdentity: SessionIdentity? = null
    private var syncJob: Job? = null
    private val quickStart = Channel<Unit>(Channel.CONFLATED)
    private var connectionTimeout: Job? = null
    private val updateConnect = Channel<CompletableDeferred<Boolean>>(Channel.BUFFERED)
    private data class RustFirstRequest(val epoch: Long, val owner: Job, val reply: CompletableDeferred<Boolean>)
    private val rustFirstConnect = Channel<RustFirstRequest>(Channel.BUFFERED)
    private var rustFirstEpoch = 0L
    private var updateCheckJob: Job? = null
    private var checkedWithVpn = false
    private var nextForegroundUpdateAttempt = 0L
    private val updatePath = UpdatePathGeneration()
    private var updateMetadataInFlight = false
    private val updateNetworkChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (intent?.action == Intents.ACTION_PHYSICAL_NETWORK_CHANGED && intent.`package` == packageName) {
                invalidateUpdatePath(reason = 3, serviceBoundary = false)
            }
        }
    }

    private fun invalidateUpdatePath(reason: Int, serviceBoundary: Boolean = false) {
        cancelHomeIp()
        val now = android.os.SystemClock.elapsedRealtime()
        updatePath.invalidateForRetry(now, reason, serviceBoundary)
        checkedWithVpn = false
        stopTrafficRanking()
        if (reason != 2) design?.clearHomeGlobe(clearRegions = false)
        if (reason != 2) ExitIpHomeMemory.clear()
        design?.clearHomeExitIp()
        // The bootstrap and foreground ticker share this same quiet period.
        nextForegroundUpdateAttempt = now + updatePath.settleRemaining(now)
        if (updateMetadataInFlight) updateCheckJob?.cancel()
    }
    private var rustFirstConnectionJob: Job? = null
    private var rustFirstCheckAgain = false
    private var userConnectionAction = false
    private var autoStartedForUpdate = false
    private var pendingMode: TunnelState.Mode? = null
    private var pendingModeUntil = 0L
    private var nextModeRead = 0L
    private val homeReadback = HomeReadbackGate()
    private var homeIpTarget: HomeIpAttempt? = null
    private var homeIpJob: Job? = null

    private fun cancelHomeIp() {
        homeIpTarget = null
        homeIpJob?.cancel()
        homeIpJob = null
    }

    private fun homeIpForeground() = activityStarted && !isFinishing && !isDestroyed &&
        lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) && clashRunning && pendingMode == null &&
        connectionTimeout?.isActive != true

    private suspend fun MainDesign.maybeObserveHomeIp(profile: String, mode: String, node: String) {
        if (!homeIpForeground() || !canDetectExitIp) { cancelHomeIp(); return }
        val epoch = homeReadback.epoch
        val watch = try { ExitIpHomeMemory.currentOrBegin(applicationContext) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { null } ?: return
        val generation = watch.generation.get()
        fun sameRoute(attempt: HomeIpAttempt) = attempt.sameRoute(watch.attemptEpoch, generation, profile, mode, node)
        if (homeIpTarget?.let { !sameRoute(it) } == true) cancelHomeIp()
        val attempts = ExitIpHomeMemory.attempts
        if (homeIpJob?.isActive == true || attempts.hasAttempted(::sameRoute)) return
        val ticket = attempts.reserve(android.os.SystemClock.elapsedRealtime()) ?: return
        val prepared = try { ExitIpDialog.homeScope(applicationContext, watch, profile, mode, node) }
            catch (e: CancellationException) { throw e }
            catch (_: Exception) { null } ?: return
        val (key, checkedGeneration) = prepared
        if (!homeIpForeground() || !canDetectExitIp || epoch != homeReadback.epoch ||
            homeReadback.activeProfileId != profile || checkedGeneration != watch.generation.get()) return
        val target = HomeIpAttempt(watch.attemptEpoch, key, checkedGeneration)
        homeIpTarget = target
        homeIpJob = lifecycleScope.launch {
            try {
                ExitIpDialog.observeHome(applicationContext, watch, target, ticket) {
                    homeIpForeground() && canDetectExitIp && homeIpTarget == target && epoch == homeReadback.epoch &&
                        homeReadback.activeProfileId == profile
                }
            } catch (e: CancellationException) { throw e }
            catch (_: Exception) { /* Failed observation remains hidden. */ }
        }
    }

    private val rustHomeTrafficRead = RustHomeTrafficReadGate<com.github.kr328.clash.service.remote.IRemoteService>()
    private var homeFetchSequence = 0L
    private var homeServiceBoundary = false
    private var homeConnectionSettled = false
    private var warningProfile: java.util.UUID? = null
    private var expiryWarned = false
    private var trafficWarned = false
    private var globeCatalogueKey: Pair<java.util.UUID, Long>? = null
    private var globeCatalogueJob: Job? = null
    private var globeCatalogueSequence = 0L

    private fun invalidateGlobeCatalogue() {
        globeCatalogueSequence++
        globeCatalogueKey = null
        globeCatalogueJob?.cancel()
        // No old subscription dots or selected highlight can survive an event.
        design?.clearHomeGlobe()
    }

    private fun MainDesign.scheduleGlobeCatalogue(profile: Profile?) {
        val key = profile?.takeIf { it.imported }?.let { it.uuid to it.updatedAt }
        if (key == globeCatalogueKey) return
        invalidateGlobeCatalogue()
        if (key == null) return
        globeCatalogueKey = key
        val sequence = globeCatalogueSequence
        val epoch = homeReadback.epoch
        // The metadata read runs off main. No periodic parsing, network, or
        // node probing; new subscription/profile events invalidate the key.
        val previous = globeCatalogueJob
        globeCatalogueJob = this@MainActivity.launch {
            previous?.join()
            fun current() = activityStarted && globeCatalogueSequence == sequence &&
                globeCatalogueKey == key && homeReadback.epoch == epoch
            if (!current()) return@launch
            val value = readHomeGlobe(::current) {
                try {
                    withTimeoutOrNull(2000L) { withProfile { queryHomeRegions(key.first, key.second) } }
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    null
                }
            }
            if (!current()) return@launch
            // Allow a later lifecycle refresh to recover from a prolonged sync.
            if (value == null) globeCatalogueKey = null
            // This small, private Binder projection needs no additional JSON
            // library in the app module. Reject non-string, oversized or
            // malformed IDs rather than retaining the preceding catalogue.
            val ids = value?.takeIf { it.isNotEmpty() && it.length <= 2000 }?.let { json ->
                runCatching {
                    val array = org.json.JSONArray(json)
                    require(array.length() <= 249)
                    List(array.length()) { index ->
                        (array.get(index) as String).also { id ->
                            require(id.length == 2 && id.all { it in 'A'..'Z' })
                        }
                    }
                }.getOrNull()
            }.orEmpty()
            setHomeGlobeRegions(ids)
        }
    }

    // Authenticated scoped manager adapter. No history row is rendered
    // until a validated durable receipt is returned.
    private val homeHistoryPort: HomeTrafficHistoryPort = remoteHomeTrafficHistoryPort()
    private var homeHistoryScope: TrafficHistoryScope? = null
    private var homeHistoryEpoch = 0L
    private var homeHistoryReadJob: Job? = null
    private var homeHistoryClearJob: Job? = null
    private var homeHistoryRefreshPending = false
    private var nextHomeHistoryRead = 0L
    private var historyClockRegistered = false
    private val historyClockChanged = object : BroadcastReceiver() {
        override fun onReceive(context: Context?, intent: Intent?) {
            if (activityStarted) {
                design?.refreshTrafficHistoryClock()
                design?.scheduleTrafficHistoryRead(force = true)
            }
        }
    }

    private fun retireTrafficHistoryScope() {
        homeHistoryEpoch++
        homeHistoryPort.retireRanking()
        homeHistoryScope = null
        homeHistoryRefreshPending = false
        nextHomeHistoryRead = 0
        // Keep the references until each one-shot call drains. An uncertain
        // clear cannot be automatically retried or overlapped with a read.
        homeHistoryReadJob?.cancel()
        homeHistoryClearJob?.cancel()
        design?.invalidateTrafficHistoryScope()
    }

    private fun MainDesign.confirmHomeHistoryScope(profile: Profile?) {
        val verified = profile?.takeIf { it.imported }?.let {
            TrafficHistoryScope(if (Clash.isRust) ConnectionEngine.RUST else ConnectionEngine.GO, it.uuid)
        }
        val changed = homeHistoryScope != verified
        if (changed) retireTrafficHistoryScope()
        homeHistoryScope = verified
        confirmTrafficHistoryScope(verified)
        scheduleTrafficHistoryRead(force = changed)
    }

    private fun MainDesign.scheduleTrafficHistoryRead(force: Boolean = false) {
        val port = homeHistoryPort
        val scope = homeHistoryScope ?: return
        if (!activityStarted || isFinishing || isDestroyed) return
        if (homeHistoryReadJob?.isCompleted == false || homeHistoryClearJob?.isCompleted == false) {
            if (force) homeHistoryRefreshPending = true
            return
        }
        val now = android.os.SystemClock.elapsedRealtime()
        if (!force && now < nextHomeHistoryRead) return
        val ticket = beginTrafficHistoryRead() ?: return
        val epoch = homeHistoryEpoch
        nextHomeHistoryRead = now + 30_000L
        val job = this@MainActivity.launch {
            val result = try {
                withTimeoutOrNull(2500L) { withContext(Dispatchers.IO) { port.readAll(scope) } }
                    ?: TrafficHistoryRead.Unavailable
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                TrafficHistoryRead.Unavailable
            }
            if (activityStarted && epoch == homeHistoryEpoch && homeHistoryScope == scope)
                finishTrafficHistoryRead(ticket, result)
        }
        homeHistoryReadJob = job
        job.invokeOnCompletion {
            this@MainActivity.launch {
                if (homeHistoryReadJob === job) homeHistoryReadJob = null
                if (homeHistoryRefreshPending && activityStarted && homeHistoryScope != null) {
                    homeHistoryRefreshPending = false
                    scheduleTrafficHistoryRead(force = true)
                }
            }
        }
    }

    private fun MainDesign.clearHomeTrafficHistory(command: HomeTrafficHistoryPresentation.ClearCommand) {
        val port = homeHistoryPort
        if (!activityStarted || isFinishing || isDestroyed ||
            command.scope != homeHistoryScope || homeHistoryReadJob?.isCompleted == false ||
            homeHistoryClearJob?.isCompleted == false) {
            finishTrafficHistoryClear(command, TrafficHistoryClearResult.Unavailable)
            if (activityStarted && command.scope == homeHistoryScope)
                scheduleTrafficHistoryRead(force = true)
            return
        }
        // Retire the live capture nonce before clearing, without restarting
        // the VPN or discarding previously observed local rows.
        stopTrafficRanking()
        val epoch = homeHistoryEpoch
        val job = this@MainActivity.launch {
            val result = try {
                // Exactly one explicitly confirmed CAS. No withClash retry loop.
                withTimeoutOrNull(2500L) {
                    withContext(Dispatchers.IO) {
                        port.clear(command.scope, command.expectedEpoch, command.expectedRevision)
                    }
                } ?: TrafficHistoryClearResult.Unavailable
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                TrafficHistoryClearResult.Unavailable
            }
            if (activityStarted && epoch == homeHistoryEpoch && command.scope == homeHistoryScope) {
                val confirmed = finishTrafficHistoryClear(command, result)
                showToast(if (confirmed) DesignR.string.home_history_cleared
                    else DesignR.string.home_history_clear_unconfirmed, ToastDuration.Short)
            }
        }
        homeHistoryClearJob = job
        job.invokeOnCompletion {
            this@MainActivity.launch {
                if (homeHistoryClearJob === job) homeHistoryClearJob = null
                // Always a separate read-only receipt after the clear call
                // drains; a stale/unknown mutation is never automatically replayed.
                if (activityStarted && homeHistoryScope != null) {
                    homeHistoryRefreshPending = false
                    scheduleTrafficHistoryRead(force = true)
                }
            }
        }
    }

    private var trafficRankingJob: Job? = null
    private val trafficRankingPoll = TrafficRankingPollGate()

    private fun stopTrafficRanking() {
        trafficRankingPoll.invalidate()
        homeHistoryPort.retireRanking()
        trafficRankingJob?.cancel()
        // Keep the Job reference until it completes; Binder cancellation cannot
        // interrupt a synchronous server transaction that is already in progress.
        design?.pauseTrafficRanking()
    }

    private fun MainDesign.trafficRankingVisibleNow(): Boolean =
        activityStarted && clashRunning && connectionTimeout?.isActive != true &&
            pendingMode == null && homeHistoryClearJob?.isCompleted != false && trafficRankingVisible()

    private fun MainDesign.scheduleTrafficRanking() {
        val visible = trafficRankingVisibleNow()
        if (!visible) {
            stopTrafficRanking()
            return
        }
        val ticket = trafficRankingPoll.begin(android.os.SystemClock.elapsedRealtime(),
            homeReadback.activeProfileId, visible, trafficRankingJob?.isCompleted == false) ?: return
        val readbackEpoch = homeReadback.epoch
        trafficRankingJob = this@MainActivity.launch {
            val snapshot = try {
                withTimeoutOrNull(2500L) {
                    val scope = homeHistoryScope?.takeIf { it.profileId.toString() == ticket.profile }
                    if (scope == null) withClash { queryActiveTrafficRanking(ticket.profile) }
                    else withContext(Dispatchers.IO) { homeHistoryPort.sampleActiveRanking(scope) }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            if (readbackEpoch == homeReadback.epoch &&
                trafficRankingPoll.accepts(ticket, trafficRankingVisibleNow(),
                    homeReadback.activeProfileId, null)) {
                // A current failure/mismatch pauses the last verified sample.
                // The card labels cached rows as past data; old tickets still lose.
                showTrafficRanking(snapshot?.takeIf { it.profileId == ticket.profile })
                // Reuse the existing foreground sampling cadence for a
                // throttled local history read. No new periodic job/HTTP call.
                scheduleTrafficHistoryRead()
            }
        }
    }

    override suspend fun main() {
        val design = MainDesign(this, rustPreview = BuildConfig.CORE_ENGINE == "rust")
        // A saved current session is an account, not a new sign-in, even before
        // the first profile load. Wait for the existing refresh to confirm its email.
        accountSnapshot(V2BoardSync.getInstance(this).session).let {
            design.setAccountInfo(it.loggedIn, it.email, it.balanceFen)
        }

        val connections = HomeConnectionsController(this, window, design.connections) {
            homeReadback.activeProfileId?.takeIf {
                !isFinishing && !isDestroyed && design.trafficRankingVisibleNow() &&
                    design.canOpenActiveConnections(it)
            }
        }
        design.connections.onRequest = connections::handle
        setContentDesign(design)
        // ActivityStart is queued by BaseActivity, including on first launch.

        design.scheduleUpdateCheck(allowAutoConnect = true)

        val ticker = ticker(TimeUnit.SECONDS.toMillis(1))

        while (isActive) {
            select<Unit> {
                quickStart.onReceive {
                    userConnectionAction = true
                    UpdateChecker.suppressStartupConnection()
                    com.github.kr328.clash.service.RustFirstConnection.suppress(this@MainActivity)
                    autoStartedForUpdate = false
                    if (!clashRunning && connectionTimeout?.isActive != true) design.requestConnection(true)
                }
                updateConnect.onReceive { reply ->
                    // Explicit target, never toggle an already-running VPN off.
                    // If a user tapped the power control first, let their choice win.
                    val accepted = if (!activityStarted || userConnectionAction ||
                        !UpdateChecker.canDispatchStartupConnection()) false
                        else if (clashRunning || connectionTimeout?.isActive == true) true
                        else design.requestConnection(true, automaticForUpdate = true).also { autoStartedForUpdate = it && !Clash.isRust }
                    reply.complete(accepted)
                }
                rustFirstConnect.onReceive { request ->
                    // Retired foreground jobs may have queued a buffered message.
                    // Do not open VPN consent in a newer foreground session.
                    val valid = request.owner === rustFirstConnectionJob && request.owner.isActive &&
                        request.epoch == rustFirstEpoch && activityStarted && !isFinishing && !isDestroyed &&
                        lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED) &&
                        !userConnectionAction && UpdateChecker.canDispatchStartupConnection()
                    val accepted = if (!valid) false
                        else if (clashRunning || connectionTimeout?.isActive == true) true
                        else design.requestConnection(true, automaticForUpdate = true)
                    request.reply.complete(accepted)
                }
                events.onReceive {
                    when (it) {
                        Event.ActivityStart -> {
                            design.markHomeRouteUnconfirmed()
                            design.fetch()
                            design.scheduleUpdateCheck(allowAutoConnect = true)
                            scheduleRustFirstConnection()
                        }
                        Event.ServiceRecreated, Event.ProfileLoaded -> {
                            invalidateUpdatePath(reason = 4, serviceBoundary = true)
                            design.fetch()
                        }
                        Event.ProfileChanged, Event.V2BoardLoginChanged -> {
                            design.fetch()
                            scheduleRustFirstConnection()
                        }
                        Event.ClashStop, Event.ClashStart -> {
                            if (Clash.isRust && it == Event.ClashStart)
                                UpdateChecker.suppressStartupConnection()
                            invalidateUpdatePath(reason = 1, serviceBoundary = true)
                            pendingMode = null
                            design.setModePending(false)
                            connectionTimeout?.cancel()
                            connectionTimeout = null
                            design.fetch(connectionSettled = true)
                            // An existing bootstrap waits for TUN. Otherwise the foreground
                            // ticker starts a new request after the short network-settle window.
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        MainDesign.Request.Connect, MainDesign.Request.Disconnect -> {
                            userConnectionAction = true
                            UpdateChecker.suppressStartupConnection()
                            com.github.kr328.clash.service.RustFirstConnection.suppress(this@MainActivity)
                            autoStartedForUpdate = false
                            if (connectionTimeout?.isActive == true) return@onReceive
                            design.requestConnection(it == MainDesign.Request.Connect)
                        }
                        MainDesign.Request.ModeRule, MainDesign.Request.ModeGlobal -> {
                            val desired = if (it == MainDesign.Request.ModeRule) TunnelState.Mode.Rule else TunnelState.Mode.Global
                            if (!clashRunning) {
                                design.setMode(null)
                                return@onReceive
                            }
                            if (pendingMode != null) return@onReceive
                            stopTrafficRanking()
                            ExitIpHomeMemory.clear()
                            design.clearHomeExitIp()
                            pendingMode = desired
                            pendingModeUntil = android.os.SystemClock.elapsedRealtime() + 6_000L
                            design.setModePending(true)
                            // A patch triggers a profile reload asynchronously. Keep the switch
                            // locked while awaiting readback, not just until the binder returns.
                            try {
                                withClash {
                                    val slot = Clash.OverrideSlot.Session
                                    val config = queryOverride(slot)
                                    if (config.mode != desired) {
                                        config.mode = desired
                                        patchOverride(slot, config)
                                    }
                                }
                                design.refreshHomeMode()
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                pendingMode = null
                                design.setModePending(false)
                                design.refreshHomeMode()
                                design.showToast(DesignR.string.home_mode_change_failed, ToastDuration.Long)
                            }
                        }
                        MainDesign.Request.OpenProxy ->
                            startActivity(ProxyActivity::class.intent)
                        MainDesign.Request.RefreshTrafficHistory ->
                            design.scheduleTrafficHistoryRead(force = true)
                        MainDesign.Request.ClearTrafficHistory ->
                            design.takeTrafficHistoryClear()?.let { design.clearHomeTrafficHistory(it) }
                        MainDesign.Request.OpenPurposeRecovery -> {
                            if (activityStarted && !clashRunning && connectionTimeout?.isActive != true)
                                design.openPurposeRecovery()
                        }
                        MainDesign.Request.RefreshPurposeRecovery -> {
                            if (design.isPurposeRecoveryOpen && !clashRunning) {
                                try {
                                    val result = withTimeoutOrNull(8000L) {
                                        withClash { parseLocalPurposeRoutes(queryLocalPurposeRoutes()) }
                                    }
                                    if (result == null) design.showPurposeRecoveryFailure()
                                    else design.showPurposeRecovery(result)
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (_: Exception) {
                                    design.showPurposeRecoveryFailure()
                                }
                            }
                        }
                        MainDesign.Request.SavePurposeRecovery -> {
                            val outgoing = design.takePurposeClear() ?: return@onReceive
                            if (!design.isPurposeRecoveryOpen || !activityStarted ||
                                !LocalPurposeRecovery.canClear(outgoing.snapshot, outgoing.purpose, "",
                                    offline = !clashRunning && connectionTimeout?.isActive != true)) {
                                design.showPurposeRecoveryFailure()
                                return@onReceive
                            }
                            try {
                                val before = outgoing.snapshot
                                val result = try {
                                    withTimeoutOrNull(8000L) {
                                        withContext(Dispatchers.IO) {
                                            val remote = Remote.service.remote.get()
                                            check(Remote.service.remote.isCurrent(remote))
                                            parseLocalPurposeRoutes(remote.clash().patchLocalPurposeRoute(
                                                before.profileId, before.revision, before.generation,
                                                outgoing.purpose, ""))
                                        }
                                    }
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (_: Exception) { null } ?: withTimeoutOrNull(3500L) {
                                    // Unknown write outcome: query only, never replay the removal.
                                    withClash { parseLocalPurposeRoutes(queryLocalPurposeRoutes()) }
                                }
                                if (result == null) {
                                    design.showPurposeRecoveryFailure()
                                } else when (LocalPurposeRecovery.outcome(before, outgoing.purpose, result)) {
                                    LocalPurposeRecovery.Outcome.Conflict -> {
                                        // A conflict is never rebased or silently retried.
                                        design.showPurposeRecovery(result.copy(status =
                                            com.github.kr328.clash.design.model.LocalPurposeStatus.Conflict))
                                    }
                                    LocalPurposeRecovery.Outcome.Unconfirmed -> {
                                        design.showPurposeRecoveryFailure()
                                    }
                                    LocalPurposeRecovery.Outcome.ClearedOne -> {
                                        design.showPurposeRecovery(result)
                                    }
                                    LocalPurposeRecovery.Outcome.Restored -> {
                                        design.showPurposeRecovery(result)
                                        if (design.isPurposeRecoveryOpen && activityStarted && !clashRunning)
                                            design.showToast(DesignR.string.home_purpose_recovered, ToastDuration.Long)
                                    }
                                }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                // An unknown write result requires an explicit readback before retry.
                                design.showPurposeRecoveryFailure()
                            }
                        }
                        MainDesign.Request.OpenProfiles ->
                            startActivity(ProfilesActivity::class.intent)
                        MainDesign.Request.OpenSettings ->
                            startActivity(SettingsActivity::class.intent)
                        MainDesign.Request.OpenNetworkSettings ->
                            startActivity(NetworkSettingsActivity::class.intent)
                        MainDesign.Request.OpenV2BoardLogin -> openAccount()
                        MainDesign.Request.SyncSubscription -> {
                            if (syncJob?.isActive != true) {
                                syncJob = launch {
                                    design.setSubscriptionSyncing(true)
                                    try {
                                        // A manual sync supersedes the opportunistic account refresh.
                                        // Its socket is cancelled before the explicit request starts.
                                        accountRefreshJob?.cancelAndJoin()
                                        autoSyncSubscription(design)
                                    } finally {
                                        design.setSubscriptionSyncing(false)
                                    }
                                }
                            }
                        }
                        MainDesign.Request.AddSubscription -> {
                            CustomSubscriptionDialog.show(
                                activity = this@MainActivity,
                                onImported = { name ->
                                    design.showToast(
                                        getString(DesignR.string.custom_subscription_success, name),
                                        ToastDuration.Short
                                    )
                                    design.fetch()
                                    scheduleRustFirstConnection()
                                },
                                onDuplicateSwitched = { name ->
                                    design.showToast(
                                        getString(DesignR.string.custom_subscription_duplicate_switched, name),
                                        ToastDuration.Short
                                    )
                                    design.fetch()
                                    scheduleRustFirstConnection()
                                },
                                onError = { msg ->
                                    design.showToast(msg, ToastDuration.Long)
                                }
                            )
                        }
                    }
                }
                if (activityStarted && clashRunning) {
                    ticker.onReceive {
                        if (!ExitIpHomeMemory.hasConfirmedObservation()) design.clearHomeExitIp()
                        design.scheduleTrafficRanking()
                        design.fetchTraffic()
                        if (android.os.SystemClock.elapsedRealtime() >= nextModeRead) {
                            design.refreshHomeMode()
                        }
                        if (activityStarted && clashRunning && updateCheckJob?.isCompleted != false &&
                            UpdateChecker.foregroundCheckDue(clashRunning, checkedWithVpn, nextForegroundUpdateAttempt)) {
                            design.scheduleUpdateCheck(allowAutoConnect = false)
                        }
                    }
                }
            }
        }
    }

    private suspend fun MainDesign.requestConnection(targetRunning: Boolean, automaticForUpdate: Boolean = false): Boolean {
        if (isFinishing || isDestroyed || !activityStarted) return false
        if (connectionTimeout?.isActive == true) return false
        if (clashRunning == targetRunning) {
            setConnectionTarget(null)
            return false
        }
        stopTrafficRanking()
        ExitIpHomeMemory.clear()
        clearHomeExitIp()
        setConnectionTarget(targetRunning)
        val dispatched = try {
            if (targetRunning) startClash(automaticForUpdate) else {
                stopClashService()
                true
            }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            if (targetRunning) showConnectionIssue()
            showToast(DesignR.string.home_connection_failed, ToastDuration.Long)
            false
        }
        if (!dispatched) {
            setConnectionTarget(null)
        } else {
            connectionTimeout = launch {
                delay(CONNECTION_STATUS_TIMEOUT_MS)
                connectionTimeout = null
                setConnectionTarget(null)
                if (activityStarted && clashRunning != targetRunning) {
                    if (targetRunning) showConnectionIssue()
                    showToast(DesignR.string.home_connection_failed, ToastDuration.Long)
                }
            }
        }
        return dispatched
    }

    private suspend fun vpnReadyForUpdate(): Boolean =
        clashRunning && withContext(Dispatchers.IO) { StatusClient(this@MainActivity).currentStatus()?.tun == true }

    private data class StableUpdatePath(val generation: Long, val ready: Boolean)

    private suspend fun awaitStableUpdatePath(): StableUpdatePath? = withTimeoutOrNull(10_000L) {
        while (activityStarted && !isFinishing && !isDestroyed) {
            val wait = updatePath.settleRemaining(android.os.SystemClock.elapsedRealtime())
            if (wait > 0L) {
                delay(wait)
            } else {
                val generation = updatePath.generation
                val ready = vpnReadyForUpdate()
                if (activityStarted && !isFinishing && !isDestroyed &&
                    updatePath.accepts(generation) &&
                    updatePath.settleRemaining(android.os.SystemClock.elapsedRealtime()) == 0L) {
                    return@withTimeoutOrNull StableUpdatePath(generation, ready)
                }
            }
        }
        null
    }

    private fun scheduleRustFirstConnection() {
        if (!Clash.isRust || !activityStarted || userConnectionAction) return
        if (clashRunning) {
            // A cold launch into an already-running service is not permission
            // to reconnect later in this same process after the user stops it.
            UpdateChecker.claimRustColdConnection(this, profileReady = false,
                foreground = false, alreadyConnected = true)
            return
        }
        if (connectionTimeout?.isActive == true || !UpdateChecker.canClaimStartupConnection()) return
        if (rustFirstConnectionJob?.isActive == true) {
            rustFirstCheckAgain = true
            return
        }
        val epoch = rustFirstEpoch
        rustFirstConnectionJob = launch(Dispatchers.Main) {
            val owner = checkNotNull(coroutineContext[Job])
            try {
                val imported = try {
                    withTimeoutOrNull(5000L) { withProfile { hasActiveImportedProfile() } } == true
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) { false }
                if (owner === rustFirstConnectionJob && epoch == rustFirstEpoch &&
                    !userConnectionAction && connectionTimeout?.isActive != true &&
                    UpdateChecker.claimRustColdConnection(this@MainActivity,
                        profileReady = imported,
                        foreground = activityStarted && !isFinishing && !isDestroyed &&
                            lifecycle.currentState.isAtLeast(Lifecycle.State.RESUMED),
                        alreadyConnected = clashRunning)) {
                    val reply = CompletableDeferred<Boolean>()
                    rustFirstConnect.send(RustFirstRequest(epoch, owner, reply))
                    reply.await()
                }
            } finally {
                if (rustFirstConnectionJob === owner) {
                    val again = rustFirstCheckAgain
                    rustFirstCheckAgain = false
                    rustFirstConnectionJob = null
                    if (again && isActive) scheduleRustFirstConnection()
                }
            }
        }
    }

    private fun MainDesign.scheduleUpdateCheck(allowAutoConnect: Boolean) {
        // A cancelled job is not finished until its finally block releases
        // request ownership. Do not overlap that cleanup with a successor.
        if (updateCheckJob?.isCompleted == false) return
        // Bound readiness retries even when the service exists but TUN is not yet ready.
        nextForegroundUpdateAttempt = android.os.SystemClock.elapsedRealtime() + 10_000L
        // MainDesign has an Unconfined scope; after a Room/Binder suspension
        // its continuation can run on a worker. Own the entire check in the
        // activity's main scope, including request dispatch and prompt delivery.
        updateCheckJob = this@MainActivity.launch(Dispatchers.Main.immediate) {
            try {
                if (allowAutoConnect) delay(1000)
                if (!activityStarted || isFinishing || isDestroyed) return@launch
                if (allowAutoConnect && !Clash.isRust && !userConnectionAction && !clashRunning && connectionTimeout?.isActive != true) {
                    val imported = try {
                        withTimeoutOrNull(5000L) { withProfile { hasActiveImportedProfile() } } == true
                    } catch (cancelled: CancellationException) {
                        throw cancelled
                    } catch (_: Exception) { false }
                    if (imported && activityStarted && !userConnectionAction && !clashRunning &&
                        connectionTimeout?.isActive != true && UpdateChecker.claimStartupConnection(this@MainActivity)) {
                        val reply = CompletableDeferred<Boolean>()
                        updateConnect.send(reply)
                        // Android's consent screen is an explicit system-owned operation.
                        // No update prompt is drawn on top of it.
                        reply.await()
                    }
                }
                // Never check the update first and block the VPN on that result. Allow
                // the normal service start and profile load to settle, with a bounded wait.
                withTimeoutOrNull(CONNECTION_STATUS_TIMEOUT_MS) {
                    while (activityStarted && !isFinishing && !isDestroyed) {
                        if (vpnReadyForUpdate()) break
                        if (!clashRunning && connectionTimeout?.isActive != true) break
                        delay(500)
                    }
                }
                var path = awaitStableUpdatePath() ?: return@launch
                // A failed offline metadata lookup must not poison the subsequent
                // lookup after the VPN actually comes up. Fresh successful release
                // metadata remains valid across routes.
                val release = try {
                    updateMetadataInFlight = true
                    var candidate = UpdateChecker.checkForUpdate(this@MainActivity,
                        retryFailedMetadata = path.ready && !checkedWithVpn,
                        pathRetryReason = updatePath.takeRetryReason(android.os.SystemClock.elapsedRealtime()))
                    if (!path.ready && activityStarted && vpnReadyForUpdate()) {
                        // A VPN can become ready without a service/path event.
                        // Wait for the same quiet period before retrying a failure.
                        path = awaitStableUpdatePath() ?: return@launch
                        if (path.ready) {
                            candidate = UpdateChecker.checkForUpdate(this@MainActivity,
                                retryFailedMetadata = true,
                                pathRetryReason = updatePath.takeRetryReason(android.os.SystemClock.elapsedRealtime()))
                        }
                    }
                    candidate
                } finally {
                    updateMetadataInFlight = false
                }
                val stillReady = path.ready && vpnReadyForUpdate()
                if (!updatePath.accepts(path.generation)) return@launch
                checkedWithVpn = stillReady
                if (release != null && activityStarted && !isFinishing && !isDestroyed && UpdateChecker.requiresUpdate(release)) {
                    UpdateChecker.showUpdateDialog(this@MainActivity, BuildConfig.VERSION_NAME, release,
                        connectionReady = stillReady,
                        onExit = {
                            if (autoStartedForUpdate && clashRunning) stopClashService()
                            finishAffinity()
                        })
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (error: Exception) {
                // Update metadata, VPN startup and transient UI failures must not cancel the activity's MainScope.
                DiagnosticJournal.recordUpdateException(error, DiagnosticJournal.Event.UPDATE_CHECK_FAILED)
            }
        }
    }

    // Read identity and its metadata together, using the session's own mutation lock.
    // No profile name, prior UI value or independent cache can stand in for an account email.
    private class AccountSnapshot(
        val loggedIn: Boolean,
        val email: String?,
        val balanceFen: Int?,
        val plan: String,
        val expiredAt: Long,
        val profileBinding: com.github.kr328.clash.v2board.AccountProfileBinding?,
    )

    private fun accountSnapshot(session: V2BoardSession): AccountSnapshot = synchronized(session) {
        val identity = session.identity()
        val loggedIn = session.isLoggedIn && session.isCurrent(identity) && rejectedIdentity != identity
        AccountSnapshot(
            loggedIn,
            HomeAccountPresentation.emailForDisplay(loggedIn && confirmedIdentity == identity, session.email),
            if (loggedIn && confirmedIdentity == identity) session.balance else null,
            if (loggedIn && confirmedIdentity == identity) session.planName else "",
            if (loggedIn) session.expiredAt else 0L,
            if (loggedIn && confirmedIdentity == identity) session.confirmedProfileBinding(identity) else null,
        )
    }

    private fun openAccount() {
        val session = V2BoardSync.getInstance(this).session
        // A locally stored credential can have been rejected by the server.
        // Offer a fresh login in that case, but never silently delete credentials.
        val rejected = rejectedIdentity?.let(session::isCurrent) == true
        if (rejected) lastAccountRefreshTime = 0L
        startActivity(if (rejected) V2BoardActivity.openFreshLogin(this) else V2BoardActivity.openLogin(this))
    }

    private fun recordAccountResult(session: V2BoardSession, identity: SessionIdentity, result: Result<*>) {
        if (!session.isCurrent(identity)) return
        val previousRejected = rejectedIdentity
        val previousConfirmed = confirmedIdentity
        val noSubscription = com.github.kr328.clash.service.SubscriptionFailure.from(result.exceptionOrNull()) ==
            com.github.kr328.clash.service.SubscriptionFailure.NoSubscription
        if (result.isSuccess || noSubscription) {
            confirmedIdentity = identity
            if (rejectedIdentity == identity) rejectedIdentity = null
        } else if (HomeAccountPresentation.authorizationRejected(result.exceptionOrNull()?.message)) {
            rejectedIdentity = identity
            confirmedIdentity = null
        }
        if ((previousRejected != rejectedIdentity || previousConfirmed != confirmedIdentity) && activityStarted) {
            events.trySend(Event.V2BoardLoginChanged)
        }
    }

    private suspend fun MainDesign.fetch(connectionSettled: Boolean = false) {
        if (connectionSettled) homeConnectionSettled = true
        val fetchSequence = ++homeFetchSequence
        val fetchEpoch = homeReadback.epoch
        val running = clashRunning
        val sync = V2BoardSync.getInstance(this@MainActivity)
        val session = sync.session
        val (active, noSavedProfiles) = withProfile {
            val selected = queryActive()
            // A missing selection is not proof that the subscription list is empty.
            val empty = if (selected != null) false else try {
                queryAll().isEmpty()
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            selected to empty
        }
        // No frame from an older fetch may overwrite a newer profile or a
        // service transition that arrived while the database read suspended.
        if (!activityStarted || fetchSequence != homeFetchSequence ||
            fetchEpoch != homeReadback.epoch || running != clashRunning) return
        if (warningProfile != active?.uuid) {
            warningProfile = active?.uuid
            expiryWarned = false
            trafficWarned = false
        }
        val nowMs = System.currentTimeMillis()
        val elapsed = android.os.SystemClock.elapsedRealtime()
        val liveIdentity = session.identity()
        if (refreshedIdentity != liveIdentity) {
            // Prior failures are identity-specific, including the issuing origin.
            if (rejectedIdentity != liveIdentity) rejectedIdentity = null
            if (confirmedIdentity != liveIdentity) confirmedIdentity = null
            refreshedIdentity = liveIdentity
            lastAccountRefreshTime = 0L
            accountRefreshCooldown = ACCOUNT_REFRESH_COOLDOWN_MS
        }
        if (session.isLoggedIn && accountRefreshJob?.isActive != true && syncJob?.isActive != true &&
            (lastAccountRefreshTime == 0L || elapsed - lastAccountRefreshTime >= accountRefreshCooldown)) {
            lastAccountRefreshTime = elapsed
            val identity = session.identity()
            val oldEmail = session.email
            val oldBalance = session.balance
            val oldPlan = session.planName
            val oldExpire = session.expiredAt
            val needSubscribeMeta = oldPlan.isBlank() || oldEmail.isBlank()
            accountRefreshJob = this@MainActivity.launch {
                try {
                    if (!activityStarted || !session.isCurrent(identity)) return@launch
                    if (needSubscribeMeta) {
                        val result = sync.fetchSubscribeUrl(identity)
                        recordAccountResult(session, identity, result)
                        if (result.isFailure &&
                            com.github.kr328.clash.service.SubscriptionFailure.from(result.exceptionOrNull()) !=
                            com.github.kr328.clash.service.SubscriptionFailure.NoSubscription) {
                            if (session.isCurrent(identity)) accountRefreshCooldown = ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS
                            return@launch // Don't immediately send a second account request to the same broken API.
                        }
                    }
                    if (!activityStarted || !session.isCurrent(identity)) return@launch
                    val info = sync.fetchUserInfo(identity)
                    recordAccountResult(session, identity, info)
                    if (session.isCurrent(identity)) accountRefreshCooldown = if (info.isSuccess)
                        ACCOUNT_REFRESH_COOLDOWN_MS else ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS
                    if (activityStarted && (session.identity() != identity || session.email != oldEmail || session.balance != oldBalance ||
                            session.planName != oldPlan || session.expiredAt != oldExpire)) {
                        events.trySend(Event.V2BoardLoginChanged)
                    }
                } finally {
                    if (activityStarted && session.identity() != identity) events.trySend(Event.V2BoardLoginChanged)
                }
            }
        }

        val account = accountSnapshot(session)
        val belongsToAccount = account.loggedIn && active != null && active.imported &&
            !active.pending && active.type == Profile.Type.Url &&
            account.profileBinding?.matches(active.uuid.toString(), active.source) == true
        val used = SubscriptionPolicy.usedBytes(active?.upload ?: 0, active?.download ?: 0)
        val total = active?.total ?: 0
        val flowInfo = if (total > 0L) getString(DesignR.string.home_usage_compact,
            formatBytes(used), formatBytes(total)) else null
        val flowDescription = if (total > 0L) getString(DesignR.string.home_usage_description,
            formatBytes(used), formatBytes(total)) else null
        val flowProgress = SubscriptionPolicy.progress(used, total)
        val underOne = used > 0L && flowProgress < 10
        val flowPercentText = if (flowInfo == null) null else if (underOne)
            getString(DesignR.string.home_percent_under_one) else getString(DesignR.string.home_percent_compact, flowProgress / 10)
        val flowPercentDescription = if (flowInfo == null) null else if (underOne)
            getString(DesignR.string.home_used_under_one) else getString(DesignR.string.home_used_percent, flowProgress / 10)

        val expireMs = if (belongsToAccount && account.expiredAt > 0L) account.expiredAt else active?.expire ?: 0L
        val daysLeft = kotlin.math.ceil((expireMs - nowMs).toDouble() / TimeUnit.DAYS.toMillis(1)).toInt()
        val (expiryText, expiryColor) = if (expireMs > 0L) {
            when {
                daysLeft <= 0 -> getString(DesignR.string.home_expired) to this@MainActivity.resolveThemedColor(DesignR.attr.colorStatusError)
                daysLeft <= 20 -> getString(DesignR.string.home_days_left, daysLeft) to this@MainActivity.resolveThemedColor(DesignR.attr.colorStatusWarning)
                else -> getString(DesignR.string.profile_expire_format, dateFormat.get()!!.format(Date(expireMs))) to null
            }
        } else {
            null to null
        }

        val planName = HomeAccountPresentation.boundPlanName(belongsToAccount, account.plan, account.email)
        val repeatsEmail = HomeAccountPresentation.profileRepeatsAccount(belongsToAccount, active?.name, account.email)
        // The exact confirmed plan is the primary subscription title, even when
        // the associated config has a custom name. No duplicate account email.
        val profileName = planName ?: if (repeatsEmail)
            getString(DesignR.string.home_current_subscription) else active?.name
        val distinctConfigName = active?.name?.takeIf {
            planName != null && !repeatsEmail && !it.trim().equals(planName, ignoreCase = true)
        }

        // The configured switch describes the *next* start. The current
        // service's actual ready owner is the only source for its current type.
        // Bind the Rust first-screen meter to the same already-bound remote
        // identity and native generation as this existing status read.
        val remoteResource = Remote.service.remote
        val rustReadyOwner = if (Clash.isRust && running) remoteResource.currentOrNull() else null
        val readyStatus = if (running) withContext(Dispatchers.IO) {
            StatusClient(this@MainActivity).currentStatus()
        } else null
        val activeTun = readyStatus?.tun
        if (!activityStarted || fetchSequence != homeFetchSequence ||
            fetchEpoch != homeReadback.epoch || running != clashRunning ||
            session.identity() != liveIdentity) return
        val settled = homeConnectionSettled
        val routeReset = homeReadback.attach(active?.uuid?.toString().takeIf { running },
            homeServiceBoundary || settled)
        if (routeReset) invalidateGlobeCatalogue()
        homeServiceBoundary = false
        homeConnectionSettled = false
        if (routeReset) pendingMode = null
        setAccountInfo(account.loggedIn, account.email, account.balanceFen)
        // Display scope is the selected imported profile even while disconnected.
        // The live polling gate above still requires the running, loaded profile.
        confirmTrafficRankingProfile(active?.takeIf { it.imported }?.uuid?.toString())
        confirmHomeHistoryScope(active)
        setHeroState(
            activeTun = activeTun,
            running = running,
            loggedIn = account.loggedIn,
            hasActiveProfile = active?.imported == true,
            noSavedProfiles = noSavedProfiles,
            connectionSettled = settled,
            resetRoute = routeReset,
            routePrefix = HomeProxyCardTitle.prefix(planName),
        )
        if (Clash.isRust && rustHomeTrafficRead.confirm(
                active?.takeIf { running && it.imported }?.uuid?.toString(),
                homeReadback.epoch, readyStatus?.generation,
                rustReadyOwner?.takeIf { remoteResource.isCurrent(it) })) {
            // Existing valid rows never carry into a replacement generation.
            setForwarded(null)
        }
        scheduleGlobeCatalogue(active)

        val profileSubtitle = distinctConfigName?.let { getString(DesignR.string.home_profile_config_label, it) }

        setProfileCard(
            profileName = profileName,
            subtitle = profileSubtitle,
            expiryText = expiryText,
            expiryColor = expiryColor,
            flowInfo = flowInfo,
            flowDescription = flowDescription,
            flowPercentText = flowPercentText,
            flowPercentDescription = flowPercentDescription,
            flowProgress = flowProgress,
        )

        // Deduplicated session warnings
        if (!expiryWarned && expireMs > 0L) {
            if (daysLeft <= 0) {
                expiryWarned = true
                showToast(DesignR.string.subscription_expired, ToastDuration.Long)
            } else if (daysLeft <= 3) {
                expiryWarned = true
                showToast(getString(DesignR.string.subscription_expiring_soon, daysLeft), ToastDuration.Long)
            }
        }

        if (!trafficWarned && flowProgress >= 900) {
            trafficWarned = true
            showToast(DesignR.string.subscription_traffic_warning, ToastDuration.Long)
        }

        if (running && activityStarted && fetchSequence == homeFetchSequence) refreshHomeMode()
    }

    private suspend fun MainDesign.refreshHomeMode() {
        val ticket = homeReadback.begin()
        val snapshot = if (!clashRunning || ticket == null) null else try {
            // One profile-bound Binder read for mode + selected leaf. Core
            // readback is serialized with profile loading/selection.
            withClash { queryHomeRoute(ticket.profileId, uiStore.proxyExcludeNotSelectable, uiStore.proxyLastGroup) }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            null
        }
        if (!activityStarted) return
        if (ticket != null && !homeReadback.accepts(ticket, snapshot?.profileId ?: ticket.profileId)) return
        val running = clashRunning
        val confirmed = running && snapshot?.status == HomeRouteReadback.Status.Confirmed
        val busy = running && snapshot?.status == HomeRouteReadback.Status.Busy
        val mode = snapshot?.mode.takeIf { confirmed }
        if (confirmed && snapshot != null && mode != null &&
            updatePath.observeRoute(snapshot.profileId, mode.name, snapshot.node?.name)) {
            invalidateUpdatePath(reason = 2)
        }
        val now = android.os.SystemClock.elapsedRealtime()
        val pending = pendingMode
        val finishPending = pending != null && (!running || mode == pending || now >= pendingModeUntil)
        if (finishPending) pendingMode = null
        // A busy lock does not prove a new value. Keep confirmed text for
        // this UUID only, but don't allow another mode tap until a fresh read.
        if (busy) {
            cancelHomeIp()
            markHomeRouteUnconfirmed(pending = pendingMode != null)
        } else {
            val node = snapshot?.node?.takeIf {
                confirmed && (mode == TunnelState.Mode.Rule || mode == TunnelState.Mode.Global) &&
                    !it.isGroup && it.name.isNotBlank() &&
                    !RouteNodePresentation.isSubscriptionHint(it.name, it.isGroup)
            }
            val delay = node?.let { selected ->
                selected.nodeDelay.takeIf {
                    selected.nodeFreshForMs > 0 && RouteLatencyLabel.from(
                        selected.isGroup, it, selected.nodeDelayKind, selected.nodeTestState, selected.type
                    ) == RouteLatencyLabel.Numeric
                }
            }
            val observedIp = if (confirmed && snapshot != null && mode != null && pendingMode == null && node != null)
                ExitIpHomeMemory.displayFor(this@MainActivity, BuildConfig.CORE_ENGINE,
                    snapshot.profileId, mode.name, node.name) else null
            // A lifecycle/profile event can race the optional local status read.
            if (!activityStarted || ticket != null && !homeReadback.accepts(ticket, snapshot?.profileId ?: ticket.profileId)) return
            applyHomeRoute(mode, node?.name, delay,
                (snapshot?.sampledAtMs ?: 0L) + (node?.nodeFreshForMs ?: 0L).coerceIn(0L, 60_000L),
                pending = pendingMode != null, observedIp = observedIp,
                region = node?.takeIf { RouteLatencyLabel.isRemote(it.isGroup, it.type) }?.let {
                    com.github.kr328.clash.common.region.RouteRegionPreset.classifyAutomatic(it.name)
                })
            if (observedIp == null && confirmed && snapshot != null && mode != null && pendingMode == null && node != null)
                maybeObserveHomeIp(snapshot.profileId, mode.name, node.name)
            else if (!confirmed || node == null || pendingMode != null) cancelHomeIp()
        }
        // Only pending/busy refresh needs the fast cadence.
        nextModeRead = now + if (pendingMode != null || busy || !confirmed) 1_000L else 5_000L
        if (finishPending && running && mode != pending)
            showToast(DesignR.string.home_mode_change_failed, ToastDuration.Short)
    }

    private suspend fun MainDesign.fetchTraffic() {
        val epoch = homeReadback.epoch
        if (Clash.isRust) {
            val resource = Remote.service.remote
            val ticket = rustHomeTrafficRead.begin(homeReadback.activeProfileId, epoch, resource.currentOrNull())
            if (!activityStarted || !clashRunning || connectionTimeout?.isActive == true) {
                setForwarded(null)
                return
            }
            if (ticket == null) {
                setForwarded(null)
                // Recover a missed ready-status response or replaced remote
                // only from the same confirmed imported-profile target, on
                // this existing ticker, with a monotonic backoff.
                val attempt = rustHomeTrafficRead.beginReconcile(homeReadback.activeProfileId,
                    epoch, resource.currentOrNull(), android.os.SystemClock.elapsedRealtime())
                    ?: return
                val generation = try {
                    // Coroutine timeout suppresses late results; synchronous
                    // Binder/provider work itself may not be interruptible.
                    withTimeoutOrNull(1500L) {
                        withContext(Dispatchers.IO) {
                            if (!resource.isCurrent(attempt.owner)) return@withContext null
                            StatusClient(this@MainActivity).currentStatus()?.generation
                                ?.takeIf { resource.isCurrent(attempt.owner) }
                        }
                    }
                } catch (cancelled: CancellationException) {
                    rustHomeTrafficRead.finishReconcile(attempt, null, epoch, null, null)
                    throw cancelled
                } catch (_: Exception) {
                    null
                }
                rustHomeTrafficRead.finishReconcile(attempt, homeReadback.activeProfileId,
                    homeReadback.epoch, resource.currentOrNull(),
                    generation.takeIf { activityStarted && clashRunning && connectionTimeout?.isActive != true })
                // No extra meter read in this tick, even after recovery.
                return
            }
            val value = try {
                // One read; the coroutine timeout is not a hard bound on
                // an in-progress synchronous Binder/native monitor call.
                withTimeoutOrNull(1500L) {
                    withContext(Dispatchers.IO) {
                        // Exactly this manager once; never retry against a replacement owner.
                        if (!resource.isCurrent(ticket.owner)) return@withContext null
                        val manager = ticket.owner.clash()
                        if (!resource.isCurrent(ticket.owner)) return@withContext null
                        manager.queryRustHomeTrafficTotal(ticket.profileId, ticket.generation)
                            .takeIf { resource.isCurrent(ticket.owner) }
                    }
                }
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            // A retired UI epoch cannot repopulate or clear a newer meter.
            if (epoch == homeReadback.epoch) {
                val accepted = activityStarted && clashRunning && connectionTimeout?.isActive != true &&
                    rustHomeTrafficRead.accepts(ticket, homeReadback.activeProfileId, epoch, resource.currentOrNull())
                if (accepted && !rustHomeTrafficRead.available(value)) rustHomeTrafficRead.retire(ticket)
                setForwarded(rustHomeTrafficRead.display(value.takeIf { accepted }))
            }
            return
        }
        val value = try {
            withClash { queryTrafficTotal() }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (_: Exception) {
            // The service can disappear between the tick and its Binder call.
            // Hide stale totals, but keep the home event loop and controls alive.
            null
        }
        if (epoch == homeReadback.epoch) setForwarded(value.takeIf { activityStarted && clashRunning && connectionTimeout?.isActive != true })
    }

    private fun formatBytes(bytes: Long): String = HomeAllowanceFormat.bytes(bytes)

    private fun invalidateHomeReadback() {
        cancelHomeIp()
        homeReadback.invalidate()
        if (Clash.isRust) {
            rustHomeTrafficRead.confirm(null, homeReadback.epoch, null, null)
        }
        design?.clearHomeTraffic()
    }

    override fun onProfileChanged() {
        design?.clearRustStartIssue()
        design?.invalidateTrafficRankingProfile()
        retireTrafficHistoryScope()
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        invalidateHomeReadback()
        super.onProfileChanged()
    }

    override fun onProfileLoaded() {
        design?.invalidateTrafficRankingProfile()
        retireTrafficHistoryScope()
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        invalidateHomeReadback()
        super.onProfileLoaded()
    }

    override fun onServiceRecreated() {
        retireTrafficHistoryScope()
        design?.clearRustStartIssue()
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        homeServiceBoundary = true
        invalidateHomeReadback()
        super.onServiceRecreated()
    }

    override fun onStarted() {
        design?.clearRustStartIssue()
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        homeServiceBoundary = true
        invalidateHomeReadback()
        super.onStarted()
    }

    override fun onStopped(cause: String?) {
        when (RustVpnStartIssue.classify(BuildConfig.CORE_ENGINE, cause)) {
            RustVpnStartIssue.Kind.Network -> design?.recordRustStartIssue(HomeStartIssue.RustNetwork)
            RustVpnStartIssue.Kind.Profile -> {
                if (RustVpnStartIssue.isWebsiteRoutes(BuildConfig.CORE_ENGINE, cause)) {
                    design?.recordRustStartIssue(HomeStartIssue.RustWebsiteRoutes)
                } else {
                    design?.recordRustStartIssue(HomeStartIssue.RustProfile)
                    val safeReason = RustVpnStartIssue.safeReason(cause)
                    val detail = when (safeReason) {
                        RustVpnStartIssue.PROFILE_MISSING -> getString(DesignR.string.home_rust_profile_missing)
                        RustVpnStartIssue.PROFILE_SELECTION -> getString(DesignR.string.home_rust_profile_selection)
                        RustVpnStartIssue.PROFILE_RELOAD -> getString(DesignR.string.home_rust_profile_reload)
                        else -> com.github.kr328.clash.service.SubscriptionFailure.message(
                            this, IllegalStateException(safeReason),
                        )
                    }
                    design?.setRustStartIssueDetail(detail)
                }
            }
            RustVpnStartIssue.Kind.Runtime -> design?.recordRustStartIssue(HomeStartIssue.RustRuntime)
            null -> Unit
        }
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        homeServiceBoundary = true
        invalidateHomeReadback()
        super.onStopped(cause)
    }

    override fun onStart() {
        super.onStart()
        registerReceiverCompat(updateNetworkChanged, IntentFilter(Intents.ACTION_PHYSICAL_NETWORK_CHANGED),
            Permissions.RECEIVE_SELF_BROADCASTS)
        if (!historyClockRegistered) {
            val filter = IntentFilter().apply {
                addAction(Intent.ACTION_DATE_CHANGED)
                addAction(Intent.ACTION_TIME_CHANGED)
                addAction(Intent.ACTION_TIMEZONE_CHANGED)
            }
            // AndroidX core is pinned to 1.8; use the guarded platform API.
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU)
                registerReceiver(historyClockChanged, filter, Context.RECEIVER_NOT_EXPORTED)
            else @Suppress("DEPRECATION") registerReceiver(historyClockChanged, filter)
            historyClockRegistered = true
        }
    }

    override fun onResume() {
        super.onResume()
        scheduleRustFirstConnection()
    }

    private fun retireRustFirstConnection() {
        rustFirstEpoch++
        rustFirstCheckAgain = false
        rustFirstConnectionJob?.cancel()
        rustFirstConnectionJob = null
    }

    override fun onPause() {
        cancelHomeIp()
        retireRustFirstConnection()
        super.onPause()
    }

    override fun onStop() {
        cancelHomeIp()
        retireRustFirstConnection()
        retireTrafficHistoryScope()
        if (historyClockRegistered) {
            unregisterReceiver(historyClockChanged)
            historyClockRegistered = false
        }
        invalidateGlobeCatalogue()
        design?.clearHomeExitIp()
        stopTrafficRanking()
        unregisterReceiver(updateNetworkChanged)
        if (updateMetadataInFlight) {
            checkedWithVpn = false
            updateCheckJob?.cancel()
        }
        invalidateHomeReadback()
        design?.dismissPurposeRecovery()
        super.onStop()
        // Only speculative refresh is visibility-owned; user-requested subscription sync
        // and update installation keep their existing lifecycle.
        if (accountRefreshJob?.isActive == true) {
            accountRefreshJob?.cancel()
            lastAccountRefreshTime = 0L // interrupted work does not consume the refresh interval
        }
    }

    private suspend fun MainDesign.startClash(automaticForUpdate: Boolean): Boolean {
        if (!withProfile { hasActiveImportedProfile() }) {
            showToast(DesignR.string.no_profile_selected, ToastDuration.Long) {
                setAction(DesignR.string.profiles) {
                    startActivity(ProfilesActivity::class.intent)
                }
            }
            return false
        }

        // The permission result must be rechecked through VpnService.prepare.
        // No local-core fallback exists when permission is denied or revoked.
        if (automaticForUpdate && !UpdateChecker.canDispatchStartupConnection()) return false
        val vpnRequest = startClashService() ?: return true
        val result = startActivityForResult(
            ActivityResultContracts.StartActivityForResult(),
            vpnRequest
        )
        if (result.resultCode != RESULT_OK) TunDiagnosticStage.PERMISSION_RESULT_UNCONFIRMED.record()
        if (isFinishing || isDestroyed ||
            (automaticForUpdate && !UpdateChecker.canDispatchStartupConnection())) return false
        if (result.resultCode == RESULT_OK && startClashService() == null) return true

        showToast(DesignR.string.home_vpn_retry, ToastDuration.Long) {
            setAction(DesignR.string.retry) {
                request(MainDesign.Request.Connect)
            }
        }
        return false
    }

    private suspend fun autoSyncSubscription(design: MainDesign) {
        val sync = V2BoardSync.getInstance(this)
        val session = sync.session

        if (!accountSnapshot(session).loggedIn) {
            SyncLog.add("未登录，请先登录")
            openAccount()
            return
        }

        SyncLog.add("已登录，开始通过API获取订阅...")
        val identity = session.identity()
        val result = sync.fetchSubscribeUrl(identity)
        recordAccountResult(session, identity, result)
        if (!session.isCurrent(identity)) return

        if (result.isSuccess) {
            val subscribeUrl = result.getOrNull() ?: return
            SyncLog.add("API获取订阅URL成功")
            val syncResult = V2BoardAutoSync.sync(this, subscribeUrl, identity)
            if (!session.isCurrent(identity)) return
            if (syncResult.isSuccess) {
                design.showToast(
                    syncResult.getOrNull() ?: getString(DesignR.string.sync_subscription_success),
                    ToastDuration.Short
                )
                design.fetch()
                val info = sync.fetchUserInfo(identity)
                recordAccountResult(session, identity, info)
                if (session.isCurrent(identity)) {
                    refreshedIdentity = identity
                    lastAccountRefreshTime = android.os.SystemClock.elapsedRealtime()
                    accountRefreshCooldown = if (info.isSuccess)
                        ACCOUNT_REFRESH_COOLDOWN_MS else ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS
                }
                if (activityStarted && session.isCurrent(identity)) events.trySend(Event.V2BoardLoginChanged)
            } else {
                design.showSubscriptionRetry(syncResult.exceptionOrNull())
            }
        } else {
            SyncLog.add("API获取订阅失败 (${result.exceptionOrNull()?.javaClass?.simpleName})")
            design.showSubscriptionRetry(result.exceptionOrNull())
        }
    }

    private suspend fun MainDesign.showSubscriptionRetry(error: Throwable?) {
        val failure = com.github.kr328.clash.service.SubscriptionFailure.from(error)
        if (failure.rustCompatibility || failure == com.github.kr328.clash.service.SubscriptionFailure.NoSubscription) {
            showToast(com.github.kr328.clash.service.SubscriptionFailure.message(this@MainActivity, error), ToastDuration.Long)
            return
        }
        val requiresLogin = failure == com.github.kr328.clash.service.SubscriptionFailure.PanelResponse ||
            failure == com.github.kr328.clash.service.SubscriptionFailure.Authorization ||
            failure == com.github.kr328.clash.service.SubscriptionFailure.NotSignedIn
        showToast(com.github.kr328.clash.service.SubscriptionFailure.message(this@MainActivity, error), ToastDuration.Long) {
            if (requiresLogin) setAction(DesignR.string.panel_sign_in_again) {
                startActivity(V2BoardActivity.openFreshLogin(this@MainActivity))
            } else setAction(DesignR.string.retry) { request(MainDesign.Request.SyncSubscription) }
        }
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (savedInstanceState == null && intent.action == Intents.ACTION_START_CLASH) {
            quickStart.trySend(Unit)
        }
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            val requestPermissionLauncher =
                registerForActivityResult(RequestPermission()) { _ -> }
            if (ContextCompat.checkSelfPermission(
                    this,
                    android.Manifest.permission.POST_NOTIFICATIONS
                ) != PackageManager.PERMISSION_GRANTED
            ) {
                requestPermissionLauncher.launch(android.Manifest.permission.POST_NOTIFICATIONS)
            }
        }
        setupShortcuts()
    }

    override fun onNewIntent(intent: Intent) {
        super.onNewIntent(intent)
        setIntent(intent)
        if (intent.action == Intents.ACTION_START_CLASH) quickStart.trySend(Unit)
    }

    private fun setupShortcuts() {
        if (uiStore.hideAppIcon) return

        val flags = Intent.FLAG_ACTIVITY_NEW_TASK or
            Intent.FLAG_ACTIVITY_EXCLUDE_FROM_RECENTS or
            Intent.FLAG_ACTIVITY_NO_ANIMATION

        val toggle = ShortcutInfoCompat.Builder(this, "toggle_clash")
            .setShortLabel(getString(DesignR.string.shortcut_toggle_short))
            .setLongLabel(getString(DesignR.string.shortcut_toggle_long))
            .setIcon(IconCompat.createWithResource(this, R.drawable.ic_toggle_all))
            .setIntent(
                Intent(Intents.ACTION_TOGGLE_CLASH)
                    .setClassName(this, ExternalControlActivity::class.java.name)
                    .addFlags(flags)
            )
            .setRank(0)
            .build()

        val start = ShortcutInfoCompat.Builder(this, "start_clash")
            .setShortLabel(getString(DesignR.string.shortcut_start_short))
            .setLongLabel(getString(DesignR.string.shortcut_start_long))
            .setIcon(IconCompat.createWithResource(this, R.drawable.ic_toggle_on))
            .setIntent(
                Intent(Intents.ACTION_START_CLASH)
                    .setClassName(this, ExternalControlActivity::class.java.name)
                    .addFlags(flags)
            )
            .setRank(1)
            .build()

        val stop = ShortcutInfoCompat.Builder(this, "stop_clash")
            .setShortLabel(getString(DesignR.string.shortcut_stop_short))
            .setLongLabel(getString(DesignR.string.shortcut_stop_long))
            .setIcon(IconCompat.createWithResource(this, R.drawable.ic_toggle_off))
            .setIntent(
                Intent(Intents.ACTION_STOP_CLASH)
                    .setClassName(this, ExternalControlActivity::class.java.name)
                    .addFlags(flags)
            )
            .setRank(2)
            .build()

        ShortcutManagerCompat.setDynamicShortcuts(this, listOf(toggle, start, stop))
    }
}
