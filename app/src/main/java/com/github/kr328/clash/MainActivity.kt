package com.github.kr328.clash

import android.content.Intent
import android.content.pm.PackageManager
import android.os.Build
import android.os.Bundle
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.result.contract.ActivityResultContracts.RequestPermission
import androidx.core.content.ContextCompat
import androidx.core.content.pm.ShortcutInfoCompat
import androidx.core.content.pm.ShortcutManagerCompat
import androidx.core.graphics.drawable.IconCompat
import com.github.kr328.clash.common.constants.Intents
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.design.MainDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.util.startClashService
import com.github.kr328.clash.util.stopClashService
import com.github.kr328.clash.util.withClash
import com.github.kr328.clash.util.withProfile
import com.github.kr328.clash.v2board.SyncLog
import com.github.kr328.clash.v2board.V2BoardSync
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import kotlinx.coroutines.delay
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.isActive
import kotlinx.coroutines.launch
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

    private var isRefreshingAccountInfo = false
    private var lastAccountRefreshTime = 0L
    private var accountRefreshCooldown = ACCOUNT_REFRESH_COOLDOWN_MS
    private var refreshedIdentity: com.github.kr328.clash.v2board.SessionIdentity? = null
    private var syncJob: Job? = null
    private val quickStart = Channel<Unit>(Channel.CONFLATED)
    private var connectionTimeout: Job? = null
    private var warningProfile: java.util.UUID? = null
    private var expiryWarned = false
    private var trafficWarned = false

    override suspend fun main() {
        val design = MainDesign(this)

        setContentDesign(design)
        // ActivityStart is queued by BaseActivity, including on first launch.

        launch {
            delay(3000)
            val release = UpdateChecker.checkForUpdate(this@MainActivity) ?: return@launch
            if (!isFinishing && !isDestroyed && UpdateChecker.requiresUpdate(release)) {
                UpdateChecker.showUpdateDialog(this@MainActivity, BuildConfig.VERSION_NAME, release)
            }
        }

        val ticker = ticker(TimeUnit.SECONDS.toMillis(1))

        while (isActive) {
            select<Unit> {
                quickStart.onReceive {
                    if (!clashRunning && connectionTimeout?.isActive != true) {
                        design.requests.trySend(MainDesign.Request.ToggleStatus)
                    }
                }
                events.onReceive {
                    when (it) {
                        Event.ActivityStart,
                        Event.ServiceRecreated,
                        Event.ProfileLoaded,
                        Event.ProfileChanged,
                        Event.V2BoardLoginChanged -> design.fetch()
                        Event.ClashStop, Event.ClashStart -> {
                            connectionTimeout?.cancel()
                            connectionTimeout = null
                            design.fetch(connectionSettled = true)
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        MainDesign.Request.ToggleStatus -> {
                            if (connectionTimeout?.isActive == true) return@onReceive
                            val targetRunning = !clashRunning
                            if (targetRunning && !UpdateChecker.allowForegroundStart(this@MainActivity)) {
                                // The primary action was consumed, but no transition started.
                                design.setConnectionTarget(null)
                                return@onReceive
                            }
                            if (isFinishing || isDestroyed) return@onReceive
                            design.setConnectionTarget(targetRunning)
                            val dispatched = try {
                                if (targetRunning) {
                                    design.startClash()
                                } else {
                                    stopClashService()
                                    true
                                }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                design.showToast(DesignR.string.home_connection_failed, ToastDuration.Long)
                                false
                            }
                            if (!dispatched) {
                                design.setConnectionTarget(null)
                            } else {
                                connectionTimeout = launch {
                                    delay(CONNECTION_STATUS_TIMEOUT_MS)
                                    connectionTimeout = null
                                    design.setConnectionTarget(null)
                                    if (activityStarted && clashRunning != targetRunning) {
                                        design.showToast(DesignR.string.home_connection_failed, ToastDuration.Long)
                                    }
                                }
                            }
                        }
                        MainDesign.Request.OpenProxy ->
                            startActivity(ProxyActivity::class.intent)
                        MainDesign.Request.OpenProfiles ->
                            startActivity(ProfilesActivity::class.intent)
                        MainDesign.Request.OpenSettings ->
                            startActivity(SettingsActivity::class.intent)
                        MainDesign.Request.OpenV2BoardLogin ->
                            startActivity(V2BoardActivity.openLogin(this@MainActivity))
                        MainDesign.Request.SyncSubscription -> {
                            if (syncJob?.isActive != true) {
                                syncJob = launch {
                                    design.setSubscriptionSyncing(true)
                                    try {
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
                                },
                                onDuplicateSwitched = { name ->
                                    design.showToast(
                                        getString(DesignR.string.custom_subscription_duplicate_switched, name),
                                        ToastDuration.Short
                                    )
                                    design.fetch()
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
                        design.fetchTraffic()
                    }
                }
            }
        }
    }

    private suspend fun MainDesign.fetch(connectionSettled: Boolean = false) {
        val running = clashRunning
        // Do not retain an old mode when returning from the proxy screen or
        // when the service is restarted. We read it only from the live core.
        setMode(null)
        val active = withProfile { queryActive() }
        if (warningProfile != active?.uuid) {
            warningProfile = active?.uuid
            expiryWarned = false
            trafficWarned = false
        }
        val sync = V2BoardSync.getInstance(this@MainActivity)
        val session = sync.session

        val nowMs = System.currentTimeMillis()
        val elapsed = android.os.SystemClock.elapsedRealtime()
        val liveIdentity = session.identity()
        if (refreshedIdentity != liveIdentity) {
            refreshedIdentity = liveIdentity
            lastAccountRefreshTime = 0L
            accountRefreshCooldown = ACCOUNT_REFRESH_COOLDOWN_MS
        }
        if (session.isLoggedIn && !isRefreshingAccountInfo && syncJob?.isActive != true &&
            (lastAccountRefreshTime == 0L || elapsed - lastAccountRefreshTime >= accountRefreshCooldown)) {
            isRefreshingAccountInfo = true
            lastAccountRefreshTime = elapsed
            val identity = session.identity()
            val oldEmail = session.email
            val oldBalance = session.balance
            val oldPlan = session.planName
            val oldExpire = session.expiredAt
            val needSubscribeMeta = oldPlan.isBlank() || oldEmail.isBlank()
            this@MainActivity.launch {
                try {
                    if (needSubscribeMeta) {
                        val result = sync.fetchSubscribeUrl(identity)
                        if (result.isFailure) {
                            if (session.isCurrent(identity)) accountRefreshCooldown = ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS
                            return@launch // Don't immediately send a second account request to the same broken API.
                        }
                    }
                    if (!session.isCurrent(identity)) return@launch
                    val info = sync.fetchUserInfo(identity)
                    if (session.isCurrent(identity)) accountRefreshCooldown = if (info.isSuccess)
                        ACCOUNT_REFRESH_COOLDOWN_MS else ACCOUNT_REFRESH_FAILURE_COOLDOWN_MS
                    if (activityStarted && (session.email != oldEmail || session.balance != oldBalance ||
                            session.planName != oldPlan || session.expiredAt != oldExpire)) {
                        events.trySend(Event.V2BoardLoginChanged)
                    }
                } finally {
                    isRefreshingAccountInfo = false
                }
            }
        }

        val belongsToAccount = session.isLoggedIn && active != null &&
            active.uuid.toString() == session.v2boardProfileUuid
        val displayAccountName = session.email.takeIf { it.isNotBlank() }
            ?: active?.name?.takeIf { belongsToAccount }
            ?: getString(DesignR.string.v2board_dashboard)
        setAccountInfo(session.isLoggedIn, displayAccountName, session.balance)

        val used = SubscriptionPolicy.usedBytes(active?.upload ?: 0, active?.download ?: 0)
        val total = active?.total ?: 0
        val flowInfo = if (total > 0L) "${formatBytes(used)} / ${formatBytes(total)}" else null
        val flowProgress = SubscriptionPolicy.progress(used, total)
        val flowPercentText = if (flowInfo != null) "${flowProgress / 10}%" else null

        val expireMs = if (belongsToAccount && session.expiredAt > 0L) session.expiredAt else active?.expire ?: 0L
        val daysLeft = kotlin.math.ceil((expireMs - nowMs).toDouble() / TimeUnit.DAYS.toMillis(1)).toInt()
        val (expiryText, expiryColor) = if (expireMs > 0L) {
            when {
                daysLeft <= 0 -> getString(DesignR.string.home_expired) to this@MainActivity.resolveThemedColor(DesignR.attr.colorStatusError)
                daysLeft <= 7 -> getString(DesignR.string.home_days_left, daysLeft) to this@MainActivity.resolveThemedColor(DesignR.attr.colorStatusError)
                daysLeft <= 20 -> getString(DesignR.string.home_days_left, daysLeft) to this@MainActivity.resolveThemedColor(DesignR.attr.colorStatusWarning)
                else -> getString(DesignR.string.profile_expire_format, dateFormat.get()!!.format(Date(expireMs))) to null
            }
        } else {
            null to null
        }

        val planName = session.planName.takeIf { belongsToAccount && it.isNotBlank() }

        setHeroState(
            running = running,
            loggedIn = session.isLoggedIn,
            hasActiveProfile = active?.imported == true,
            profileName = active?.name,
            planName = planName,
            expiryText = expiryText,
            expiryColor = expiryColor,
            connectionSettled = connectionSettled,
        )
        if (running) {
            val mode = try {
                withClash { queryTunnelState() }.mode
            } catch (cancelled: CancellationException) {
                throw cancelled
            } catch (_: Exception) {
                null
            }
            setMode(mode.takeIf { clashRunning })
        }

        val profileSubtitle = when {
            active == null -> null
            !expiryText.isNullOrBlank() && !planName.isNullOrBlank() -> "$planName · $expiryText"
            !expiryText.isNullOrBlank() -> expiryText
            !planName.isNullOrBlank() -> planName
            else -> null
        }

        setProfileCard(
            profileName = active?.name,
            subtitle = profileSubtitle,
            flowInfo = flowInfo,
            flowPercentText = flowPercentText,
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
    }

    private suspend fun MainDesign.fetchTraffic() {
        withClash {
            setForwarded(queryTrafficTotal())
        }
    }

    private fun formatBytes(bytes: Long): String {
        return when {
            bytes < 1024 -> "${bytes}B"
            bytes < 1024 * 1024 -> "%.1fKB".format(bytes / 1024.0)
            bytes < 1024 * 1024 * 1024 -> "%.1fMB".format(bytes / (1024.0 * 1024))
            else -> "%.2fGB".format(bytes / (1024.0 * 1024 * 1024))
        }
    }

    private suspend fun MainDesign.startClash(): Boolean {
        val active = withProfile { queryActive() }

        if (active == null || !active.imported) {
            showToast(DesignR.string.no_profile_selected, ToastDuration.Long) {
                setAction(DesignR.string.profiles) {
                    startActivity(ProfilesActivity::class.intent)
                }
            }
            return false
        }

        val vpnRequest = startClashService() ?: return true
        val result = startActivityForResult(
            ActivityResultContracts.StartActivityForResult(),
            vpnRequest
        )
        if (isFinishing || isDestroyed) return false
        if (result.resultCode == RESULT_OK && startClashService() == null) return true

        showToast(DesignR.string.home_vpn_retry, ToastDuration.Long) {
            setAction(DesignR.string.retry) {
                request(MainDesign.Request.ToggleStatus)
            }
        }
        return false
    }

    private suspend fun autoSyncSubscription(design: MainDesign) {
        val sync = V2BoardSync.getInstance(this)
        val session = sync.session

        if (!session.isLoggedIn) {
            SyncLog.add("未登录，请先登录")
            startActivity(V2BoardActivity.openLogin(this))
            return
        }

        SyncLog.add("已登录，开始通过API获取订阅...")
        val identity = session.identity()
        val result = sync.fetchSubscribeUrl(identity)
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
                sync.fetchUserInfo(identity)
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
        val requiresLogin = failure == com.github.kr328.clash.service.SubscriptionFailure.PanelResponse ||
            failure == com.github.kr328.clash.service.SubscriptionFailure.Authorization
        showToast(failure.messageId, ToastDuration.Long) {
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
