package com.github.kr328.clash.design

import android.animation.ObjectAnimator
import android.animation.ValueAnimator
import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.GradientDrawable
import android.graphics.drawable.StateListDrawable
import android.os.Build
import android.provider.Settings
import android.view.View
import android.view.ViewTreeObserver
import androidx.core.view.ViewCompat
import com.google.android.material.button.MaterialButton
import com.github.kr328.clash.design.model.HomeModeControl
import com.github.kr328.clash.design.model.HomeProxyCardTitle
import androidx.core.content.ContextCompat
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.util.trafficBytePair
import com.github.kr328.clash.design.model.HomeGlobeTrafficPulse
import com.github.kr328.clash.common.region.RouteRegionPreset
import com.github.kr328.clash.core.util.trafficDownload
import com.github.kr328.clash.core.util.trafficUpload
import com.github.kr328.clash.design.databinding.DesignMainBinding
import com.github.kr328.clash.design.model.HomeConnectionState
import com.github.kr328.clash.design.model.HomeTrafficHistoryPresentation
import com.github.kr328.clash.service.traffic.TrafficHistoryClearResult
import com.github.kr328.clash.service.traffic.TrafficHistoryRead
import com.github.kr328.clash.service.traffic.TrafficHistoryScope
import com.github.kr328.clash.design.model.HomeProxyScope
import com.github.kr328.clash.design.model.HomeHeroChrome
import com.github.kr328.clash.design.model.HomeStartIssue
import com.github.kr328.clash.design.model.HomeAccountHeader
import com.github.kr328.clash.design.component.LocalPurposeRouteSheet
import com.github.kr328.clash.design.model.LocalPurposeRoutes
import com.github.kr328.clash.design.model.LocalPurposeRecovery
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class MainDesign(context: Context, private val rustPreview: Boolean = false) : Design<MainDesign.Request>(context) {
    enum class Request {
        Connect,
        Disconnect,
        OpenProxy,
        RefreshTrafficHistory,
        ClearTrafficHistory,
        OpenPurposeRecovery,
        RefreshPurposeRecovery,
        SavePurposeRecovery,
        ModeRule,
        ModeGlobal,
        OpenProfiles,
        OpenSettings,
        OpenNetworkSettings,
        OpenV2BoardLogin,
        SyncSubscription,
        AddSubscription,
    }

    private val binding = DesignMainBinding
        .inflate(context.layoutInflater, context.root, false)

    data class PurposeClear(val snapshot: LocalPurposeRoutes, val purpose: String)

    private var recoverySheet: LocalPurposeRouteSheet? = null
    private var pendingClear: PurposeClear? = null

    val isPurposeRecoveryOpen: Boolean get() = recoverySheet?.isShowing == true

    private fun recoveryAllowed(): Boolean =
        HomeHeroChrome.showPurposeRecovery(rustPreview, loaded, hasActiveProfile, running, targetRunning, toggleRequested)

    fun openPurposeRecovery() {
        if (!recoveryAllowed() || isPurposeRecoveryOpen) return
        recoverySheet = LocalPurposeRouteSheet(context,
            refresh = {
                if (!requests.trySend(Request.RefreshPurposeRecovery).isSuccess) showPurposeRecoveryFailure()
            },
            save = { snapshot, purpose, group ->
                if (!recoveryAllowed() || pendingClear != null ||
                    !LocalPurposeRecovery.canClear(snapshot, purpose, group, offline = true)) {
                    showPurposeRecoveryFailure()
                } else {
                    pendingClear = PurposeClear(snapshot, purpose)
                    if (!requests.trySend(Request.SavePurposeRecovery).isSuccess) {
                        pendingClear = null
                        showPurposeRecoveryFailure()
                    }
                }
            },
            restoreOnly = true,
        ).also { it.show() }
        if (!requests.trySend(Request.RefreshPurposeRecovery).isSuccess) showPurposeRecoveryFailure()
    }

    fun takePurposeClear(): PurposeClear? = pendingClear.also { pendingClear = null }

    fun showPurposeRecovery(snapshot: LocalPurposeRoutes) {
        if (isPurposeRecoveryOpen) recoverySheet?.update(snapshot)
    }

    fun showPurposeRecoveryFailure() {
        if (isPurposeRecoveryOpen) recoverySheet?.showFailure()
    }

    fun dismissPurposeRecovery() {
        pendingClear = null
        recoverySheet?.dismiss()
        recoverySheet = null
    }

    private var heroAction: Request? = null
    private var toggleRequested = false
    private var lastHero: Triple<HomeConnectionState, HomeProxyScope, HomeStartIssue>? = null
    private var lastHeroMode: TunnelState.Mode? = null
    private var lastFirstSetup: Boolean? = null
    private var connectionIssue = HomeStartIssue.None
    private var proxyScope = HomeProxyScope.Unknown
    private var loaded = false
    private var running = false
    private var loggedIn = false
    private var hasActiveProfile = false
    private var noSavedProfiles: Boolean? = null
    private var syncing = false
    private var showSyncShortcut = false
    private var syncRotation: ObjectAnimator? = null
    private var syncFocusObserver: ViewTreeObserver? = null
    private val syncWindowFocusListener = ViewTreeObserver.OnWindowFocusChangeListener { focused ->
        if (focused) updateSyncRotation() else stopSyncRotation()
    }
    private var modeCueState: Pair<Boolean, Boolean>? = null
    private val modeCue by lazy { ContextCompat.getDrawable(context, R.drawable.ic_home_mode_swap)?.mutate() }
    private var targetRunning: Boolean? = null
    private var lastTraffic: Long? = null
    private val globePulse = HomeGlobeTrafficPulse()
    private var globeRegions = emptyList<String>()
    private var globeCurrentRegion: String? = null

    // Catalogue IDs represent installed name labels, not physical IP geolocation.
    fun setHomeGlobeRegions(ids: List<String>) {
        val next = ids.distinct().filter { RouteRegionPreset.patternForRegionId(it) != null }
        if (next != globeRegions) {
            globeRegions = next
            renderGlobe()
        }
    }

    fun clearHomeGlobe(clearRegions: Boolean = true) {
        if (clearRegions) globeRegions = emptyList()
        globeCurrentRegion = null
        globePulse.clear()
        binding.statusIcon.clearTraffic()
        renderGlobe()
    }

    private fun renderGlobe() {
        val state = HomeConnectionState.resolve(loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning)
        val firstSetup = state.isFirstSetup(noSavedProfiles)
        val actual = state == HomeConnectionState.Connected && routeReadable && !modePending && !toggleRequested
        binding.statusIcon.setGlobe(state.usesPowerControl || firstSetup, state == HomeConnectionState.Connected,
            if (firstSetup) emptyList() else globeRegions, globeCurrentRegion.takeIf { actual })
        if (!actual) { globePulse.clear(); binding.statusIcon.clearTraffic() }
    }

    private var homeNode: String? = null
    private var homeNodeDelay: Int? = null
    private var homeNodeIp: String? = null
    private var homeRoutePrefix: String? = null
    private var nodeDeadline = 0L
    private var effectiveMode: TunnelState.Mode? = null
    private var modePending = false
    private var routeReadable = false

    private data class ProfileCardPresentation(
        val title: String, val detail: String?, val expiry: String?, val expiryColor: Int,
        val flowInfo: String?, val flowDescription: String?, val percent: String?,
        val percentDescription: String?, val progress: Int,
    )
    private var lastProfileCard: ProfileCardPresentation? = null

    private fun android.widget.TextView.setTextIfChanged(value: CharSequence?) {
        if (!android.text.TextUtils.equals(text, value ?: "")) text = value ?: ""
    }

    private fun View.setVisibilityIfChanged(value: Int) {
        if (visibility != value) visibility = value
    }

    private fun View.setDescriptionIfChanged(value: CharSequence?) {
        if (!android.text.TextUtils.equals(contentDescription, value)) contentDescription = value
    }

    private val colorTextPrimary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val colorTextSecondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val colorModeSelected = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val colorModeSelectedText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val colorModeIdle = context.resolveThemedColor(R.attr.colorSubtlePill)
    private val colorSuccess = context.resolveThemedColor(R.attr.colorStatusSuccess)
    private val colorWarning = context.resolveThemedColor(R.attr.colorStatusWarning)
    private val colorError = context.resolveThemedColor(R.attr.colorStatusError)

    override val root: View
        get() = binding.root

    // Poll from the focused home viewport, not the ranking card: a GONE card
    // must be able to receive its first positive sample without a placeholder.
    fun trafficRankingVisible(): Boolean = loaded && running && hasActiveProfile &&
        targetRunning == null && !toggleRequested && root.isShown && root.hasWindowFocus() &&
        root.getGlobalVisibleRect(android.graphics.Rect())

    fun showTrafficRanking(snapshot: com.github.kr328.clash.core.model.ActiveTrafficRanking?) =
        binding.homeTrafficRanking.show(snapshot)

    fun pauseTrafficRanking() = binding.homeTrafficRanking.pause()

    fun confirmTrafficRankingProfile(profileId: String?) = binding.homeTrafficRanking.confirmProfile(profileId)

    fun invalidateTrafficRankingProfile() = binding.homeTrafficRanking.invalidateProfileConfirmation()

    private var pendingHistoryClear: HomeTrafficHistoryPresentation.ClearCommand? = null

    fun confirmTrafficHistoryScope(scope: TrafficHistoryScope?) = binding.homeTrafficRanking.confirmHistoryScope(scope)

    fun invalidateTrafficHistoryScope() {
        pendingHistoryClear = null
        binding.homeTrafficRanking.invalidateHistoryScope()
    }

    fun pauseTrafficHistory() {
        pendingHistoryClear = null
        binding.homeTrafficRanking.pauseHistory()
    }

    fun beginTrafficHistoryRead(): HomeTrafficHistoryPresentation.ReadTicket? =
        binding.homeTrafficRanking.beginHistoryRead()

    fun finishTrafficHistoryRead(ticket: HomeTrafficHistoryPresentation.ReadTicket, result: TrafficHistoryRead) =
        binding.homeTrafficRanking.finishHistoryRead(ticket, result)

    fun takeTrafficHistoryClear(): HomeTrafficHistoryPresentation.ClearCommand? =
        pendingHistoryClear.also { pendingHistoryClear = null }

    fun finishTrafficHistoryClear(command: HomeTrafficHistoryPresentation.ClearCommand, result: TrafficHistoryClearResult) =
        binding.homeTrafficRanking.finishHistoryClear(command, result)

    fun refreshTrafficHistoryClock() = binding.homeTrafficRanking.refreshHistoryClock()

    val connections get() = binding.homeTrafficRanking.connections

    fun canOpenActiveConnections(profileId: String?): Boolean =
        trafficRankingVisible() && binding.homeTrafficRanking.connectionsVisible(profileId)

    private var headerAccountLoggedIn = false
    private var headerSignInHero = false

    private fun renderAccountHeader() {
        val chrome = HomeAccountHeader.resolve(headerAccountLoggedIn, headerSignInHero)
        binding.accountLoginIcon.setVisibilityIfChanged(when (chrome) {
            HomeAccountHeader.Icon -> View.VISIBLE
            HomeAccountHeader.Hidden -> if (headerAccountLoggedIn) View.GONE else View.INVISIBLE
            HomeAccountHeader.Account -> View.GONE
        })
        binding.accountLabel.setVisibilityIfChanged(when (chrome) {
            HomeAccountHeader.Account -> View.VISIBLE
            HomeAccountHeader.Hidden -> if (headerAccountLoggedIn) View.INVISIBLE else View.GONE
            HomeAccountHeader.Icon -> View.GONE
        })
    }

    suspend fun setAccountInfo(loggedIn: Boolean, email: String?, balanceFen: Int?) {
        withContext(Dispatchers.Main) {
            headerAccountLoggedIn = loggedIn
            val label = if (loggedIn) email.orEmpty().trim() else ""
            binding.accountLabel.setTextIfChanged(label)
            binding.accountLabel.setDescriptionIfChanged(
                if (loggedIn) label.ifBlank { context.getString(R.string.home_header_account) } else null
            )
            renderAccountHeader()
            binding.balancePill.apply {
                val amount = com.github.kr328.clash.design.model.HomeWalletBalance.visibleBadgeText(loggedIn, balanceFen)
                val visible = if (amount != null) View.VISIBLE else View.GONE
                if (visibility != visible) visibility = visible
                setTextIfChanged(amount)
                setDescriptionIfChanged(amount?.let { context.getString(R.string.home_wallet_verified_description, it) })
            }
        }
    }

    suspend fun setHeroState(
        activeTun: Boolean?,
        running: Boolean,
        loggedIn: Boolean,
        hasActiveProfile: Boolean,
        connectionSettled: Boolean,
        resetRoute: Boolean = false,
        routePrefix: String? = null,
        noSavedProfiles: Boolean? = null,
    ) {
        withContext(Dispatchers.Main) {
            loaded = true
            val wasRunning = this@MainDesign.running
            this@MainDesign.running = running
            this@MainDesign.proxyScope = HomeProxyScope.resolve(running, activeTun)
            this@MainDesign.loggedIn = loggedIn
            this@MainDesign.hasActiveProfile = hasActiveProfile
            this@MainDesign.noSavedProfiles = noSavedProfiles
            if (running || !hasActiveProfile) connectionIssue = HomeStartIssue.None
            if (connectionSettled) {
                if (targetRunning == true && !running && hasActiveProfile && connectionIssue == HomeStartIssue.None)
                    connectionIssue = unclassifiedConnectionIssue()
                toggleRequested = false
                targetRunning = null
            }
            val prefixChanged = homeRoutePrefix != routePrefix
            homeRoutePrefix = routePrefix
            binding.clashRunning = running
            binding.homeLoaded = true
            if (resetRoute || !running) {
                clearHomeGlobe(clearRegions = resetRoute && running)
                effectiveMode = null
                routeReadable = false
                resetHomeNode()
                modePending = false
                pauseTrafficRanking()
                binding.hasTrafficReading = false
                lastTraffic = null
                binding.trafficUpload.setTextIfChanged("")
                binding.trafficDownload.setTextIfChanged("")
                binding.trafficUpload.setDescriptionIfChanged(null)
                binding.trafficDownload.setDescriptionIfChanged(null)
            }
            if (prefixChanged && !resetRoute && running) renderHomeNode()
            if (wasRunning != running || resetRoute) updateModeButtons()
            renderHero()
        }
    }

    suspend fun setSubscriptionSyncing(syncing: Boolean) {
        withContext(Dispatchers.Main) {
            this@MainDesign.syncing = syncing
            binding.syncingSubscription = syncing
            renderHero()
        }
    }

    private var rustStartIssueDetail: String? = null
    private var lastHeroIssueDetail: String? = null

    suspend fun setConnectionTarget(targetRunning: Boolean?) {
        withContext(Dispatchers.Main) {
            toggleRequested = false
            if (targetRunning != null) connectionIssue = HomeStartIssue.None
            if (targetRunning != null) rustStartIssueDetail = null
            this@MainDesign.targetRunning = targetRunning
            pauseTrafficRanking()
            renderHero()
        }
    }

    private fun unclassifiedConnectionIssue() = HomeHeroChrome.unclassifiedIssue(rustPreview)

    // Broadcast callbacks are delivered on main before the settled-state
    // readback. Keep a typed result; a duplicate/unknown stop cannot replace
    // a more specific known failure from this attempt.
    fun recordRustStartIssue(issue: HomeStartIssue) {
        if (rustPreview) connectionIssue = HomeHeroChrome.mergeRustIssue(connectionIssue, issue)
    }

    fun setRustStartIssueDetail(detail: String?) {
        if (rustPreview) {
            rustStartIssueDetail = detail?.takeIf { it.isNotBlank() }
            renderHero()
        }
    }

    fun clearRustStartIssue() {
        if (rustPreview) {
            connectionIssue = HomeStartIssue.None
            rustStartIssueDetail = null
            renderHero()
        }
    }

    suspend fun showConnectionIssue() = withContext(Dispatchers.Main) {
        if (!running) {
            if (!rustPreview || connectionIssue == HomeStartIssue.None)
                connectionIssue = unclassifiedConnectionIssue()
            renderHero()
        }
    }

    fun onIssueShortcutClicked() {
        val state = HomeConnectionState.resolve(loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning)
        when {
            HomeHeroChrome.showProfiles(state, connectionIssue) -> request(Request.OpenProfiles)
            HomeHeroChrome.showNetworkSettings(state, proxyScope, connectionIssue) -> request(Request.OpenNetworkSettings)
        }
    }

    private fun renderHero() {
        val state = HomeConnectionState.resolve(
            loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning
        )
        val firstSetup = state.isFirstSetup(noSavedProfiles)
        binding.showFirstSetup = firstSetup
        binding.statusTitle.visibility = if (firstSetup) View.GONE else View.VISIBLE
        // Login can change while the service stays connected.
        // Refresh the quick-sync affordance independently of the hero cache.
        showSyncShortcut = state.showSyncShortcut(loggedIn)
        binding.showQuickSync = showSyncShortcut
        // With the management chevron visible, reserve its independent width
        // as well as the leading icon; no need to squeeze a large-font title.
        binding.homeProfileSummary.primaryChromeWidthDp = if (showSyncShortcut) 28f else 50f
        updateSyncRotation()
        // The sign-in hero already opens the same screen. Keep the header for local profiles.
        headerSignInHero = state == HomeConnectionState.SignIn
        renderAccountHeader()
        binding.homePurposeRecovery.visibility = if (recoveryAllowed()) View.VISIBLE else View.GONE
        if (!recoveryAllowed() && isPurposeRecoveryOpen) dismissPurposeRecovery()
        // The enabled state must also update on a same-state gate rejection:
        // the presentation cache below is deliberately independent of tap suppression.
        val actionEnabled = state.primaryActionEnabled(toggleRequested)
        val powerEnabled = state.powerActionEnabled(toggleRequested)
        binding.statusIcon.isEnabled = powerEnabled
        binding.statusIcon.isClickable = powerEnabled
        binding.statusIcon.isFocusable = powerEnabled
        binding.statusIcon.importantForAccessibility = if (state.usesPowerControl)
            View.IMPORTANT_FOR_ACCESSIBILITY_YES else View.IMPORTANT_FOR_ACCESSIBILITY_NO
        binding.statusIcon.alpha = if (state.usesPowerControl && !powerEnabled) 0.65f else 1f
        binding.statusActionPill.isEnabled = actionEnabled && state.showsSetupAction
        binding.statusActionPill.alpha = if (actionEnabled) 1f else 0.55f
        binding.statusSetupImport.isEnabled = firstSetup && actionEnabled
        val next = nextStatusMode()
        binding.statusTitle.isClickable = next != null
        binding.statusTitle.isFocusable = next != null
        if (next == null) {
            binding.statusTitle.isPressed = false
            resetModeTitleAnimation()
        }
        val showModeCue = state == HomeConnectionState.Connected && proxyScope == HomeProxyScope.Tun &&
                (effectiveMode == TunnelState.Mode.Rule || effectiveMode == TunnelState.Mode.Global)
        updateModeCue(showModeCue, next != null)
        ViewCompat.setStateDescription(binding.statusTitle, if (showModeCue && modePending) {
            context.getString(R.string.home_mode_waiting)
        } else next?.let {
            context.getString(R.string.home_switch_mode_hint, context.getString(
                if (it == TunnelState.Mode.Global) R.string.route_mode_global_label else R.string.route_mode_rule_label))
        })
        renderGlobe() // Catalogue/route changes must not be swallowed by the hero cache.
        val presentation = Triple(state, proxyScope, connectionIssue)
        val heroMode = effectiveMode.takeIf { state == HomeConnectionState.Connected && proxyScope == HomeProxyScope.Tun }
        val activeDetail = rustStartIssueDetail.takeIf { state == HomeConnectionState.Ready && connectionIssue == HomeStartIssue.RustProfile }
        if (presentation == lastHero && heroMode == lastHeroMode && activeDetail == lastHeroIssueDetail &&
            firstSetup == lastFirstSetup) return
        val modeChanged = presentation == lastHero && (
            (lastHeroMode == TunnelState.Mode.Rule && heroMode == TunnelState.Mode.Global) ||
            (lastHeroMode == TunnelState.Mode.Global && heroMode == TunnelState.Mode.Rule)
        )
        val connectionTransition = lastHero?.let { it.first != state || it.third != connectionIssue } == true
        resetModeTitleAnimation()
        resetPowerAnimation()
        lastHero = presentation
        lastHeroMode = heroMode
        lastFirstSetup = firstSetup
        lastHeroIssueDetail = activeDetail

        heroAction = when (state) {
            HomeConnectionState.SignIn -> Request.OpenV2BoardLogin
            HomeConnectionState.GetRoutes -> Request.SyncSubscription
            HomeConnectionState.Ready -> Request.Connect
            HomeConnectionState.Connected -> Request.Disconnect
            else -> null
        }

        val title = when (state) {
            HomeConnectionState.Loading -> R.string.home_loading
            HomeConnectionState.SignIn -> R.string.home_first_subscription
            HomeConnectionState.GetRoutes -> R.string.home_routes_title
            HomeConnectionState.Syncing -> R.string.home_syncing_routes
            HomeConnectionState.Ready -> R.string.home_tap_connect
            HomeConnectionState.Connecting -> R.string.home_connecting
            HomeConnectionState.Connected -> when (proxyScope) {
                HomeProxyScope.Local -> R.string.home_scope_local_running
                HomeProxyScope.Tun -> R.string.home_scope_tun_running
                HomeProxyScope.Unknown -> R.string.home_scope_unknown_running
            }
            HomeConnectionState.Disconnecting -> R.string.home_disconnecting
        }

        val subtitle = when (state) {
            HomeConnectionState.SignIn -> if (firstSetup) "" else context.getString(R.string.home_first_subscription_hint)
            HomeConnectionState.GetRoutes -> context.getString(R.string.home_routes_hint)
            HomeConnectionState.Ready ->
                when (connectionIssue) {
                    HomeStartIssue.LegacyNetwork -> context.getString(R.string.home_scope_ready_failed)
                    HomeStartIssue.RustNetwork -> context.getString(R.string.rust_network_start_blocked)
                    HomeStartIssue.RustProfile -> context.getString(R.string.home_rust_profile_failed)
                    HomeStartIssue.RustWebsiteRoutes -> context.getString(R.string.home_rust_website_routes_failed)
                    HomeStartIssue.RustRuntime -> context.getString(R.string.home_rust_runtime_failed)
                    HomeStartIssue.None -> ""
                }
            HomeConnectionState.Connected -> when (proxyScope) {
                HomeProxyScope.Local -> context.getString(R.string.home_scope_local_active)
                HomeProxyScope.Tun -> ""
                HomeProxyScope.Unknown -> context.getString(R.string.home_scope_unknown)
            }
            else -> ""
        }
        val displaySubtitle = activeDetail ?: subtitle

        // Login/sync use text buttons; initial setup also offers direct import.
        // Power actions use the circle exclusively.
        // The setup pill stays visible while syncing, but never accepts duplicate taps.
        val cta = when (state.primaryAction) {
            HomeConnectionState.PrimaryAction.SignIn -> R.string.home_onboarding_cta
            HomeConnectionState.PrimaryAction.Sync -> R.string.home_routes_cta
            HomeConnectionState.PrimaryAction.Connect, HomeConnectionState.PrimaryAction.Disconnect, null -> null
        }
        val icon = when (state) {
            HomeConnectionState.SignIn -> if (firstSetup) 0 else R.drawable.ic_home_account_line
            HomeConnectionState.GetRoutes, HomeConnectionState.Syncing,
            HomeConnectionState.Loading -> R.drawable.ic_home_sync_outline
            HomeConnectionState.Ready, HomeConnectionState.Connecting,
            HomeConnectionState.Connected, HomeConnectionState.Disconnecting -> R.drawable.ic_home_power
        }

        with(binding) {
            statusIcon.setImageResource(icon)
            val active = state == HomeConnectionState.Connected ||
                (state == HomeConnectionState.Disconnecting && running)
            // A high-contrast white power glyph on green indicates the local service,
            // not a verified VPN tunnel or external connectivity.
            // Tinting a whole ripple can also tint its mask; set the exact
            // circular state drawable instead, with no inherited button shadow.
            statusIcon.backgroundTintList = null
            statusIcon.setBackgroundResource(when {
                state.usesPowerControl || firstSetup -> R.drawable.bg_home_globe_touch
                active -> R.drawable.bg_home_hero_symbol_active
                state == HomeConnectionState.Ready -> R.drawable.bg_home_hero_symbol_ready
                else -> R.drawable.bg_home_hero_symbol
            })
            if (state == HomeConnectionState.Ready && !state.usesPowerControl) {
                (statusIcon.background as? android.graphics.drawable.RippleDrawable)?.setColor(
                    ColorStateList.valueOf((colorModeSelectedText and 0x00FFFFFF) or 0x26000000))
            }
            statusIcon.imageTintList = ColorStateList.valueOf(when {
                active -> android.graphics.Color.WHITE
                state == HomeConnectionState.Ready -> colorModeSelectedText
                else -> colorTextPrimary
            })
            statusIcon.contentDescription = if (state.usesPowerControl) context.getString(when (state) {
                HomeConnectionState.Ready -> R.string.home_tap_connect
                HomeConnectionState.Connected -> R.string.home_tap_disconnect
                HomeConnectionState.Connecting -> R.string.home_connecting
                else -> R.string.home_disconnecting
            }) else null
            val modeLabel = when (heroMode) {
                TunnelState.Mode.Rule -> R.string.route_mode_rule_label
                TunnelState.Mode.Global -> R.string.route_mode_global_label
                TunnelState.Mode.Direct -> R.string.direct_mode
                TunnelState.Mode.Script -> R.string.route_script
                null -> null
            }
            statusTitle.setText(modeLabel ?: title)
            if (modeChanged && statusTitle.isClickable && statusTitle.isShown &&
                ViewCompat.isAttachedToWindow(statusTitle) && motionEnabled()) {
                // The new label is already the service readback. Only its presentation animates.
                statusTitle.alpha = 0.85f
                statusTitle.scaleX = 0.97f
                statusTitle.scaleY = 0.97f
                statusTitle.animate().alpha(1f).scaleX(1f).scaleY(1f).setDuration(140L).start()
            }
            statusSubtitle.text = displaySubtitle
            statusSubtitle.visibility = if (displaySubtitle.isEmpty()) View.GONE else View.VISIBLE
            statusSubtitle.setTextColor(if (
                state == HomeConnectionState.Ready && connectionIssue != HomeStartIssue.None
            ) colorError else colorTextSecondary)
            // A short settling transition only when the observed state changes.
            // Pending states remain explicitly labelled and power remains disabled.
            if (connectionTransition && statusIcon.isShown &&
                ViewCompat.isAttachedToWindow(statusIcon) && motionEnabled()) {
                statusIcon.scaleX = 0.94f
                statusIcon.scaleY = 0.94f
                statusIcon.animate().scaleX(1f).scaleY(1f).setDuration(180L).start()
            }
            val profileRecovery = HomeHeroChrome.showProfiles(state, connectionIssue)
            networkSettingsShortcut.setText(if (profileRecovery) R.string.profiles else R.string.home_scope_network_settings)
            networkSettingsShortcut.visibility =
                if (profileRecovery || HomeHeroChrome.showNetworkSettings(state, proxyScope, connectionIssue))
                    View.VISIBLE else View.GONE
            statusActionPill.visibility = if (cta == null) View.GONE else View.VISIBLE
            if (cta != null) statusActionPill.setText(cta)
        }
    }

    /** Immediate Rust-only boundary retirement; never touch history rows
     * or the old Go live meter. Already verified values cannot outlive an
     * explicit profile/service identity change. */
    fun clearRustHomeTraffic() {
        if (!rustPreview) return
        lastTraffic = null
        binding.hasTrafficReading = false
        binding.trafficUpload.setTextIfChanged("")
        binding.trafficDownload.setTextIfChanged("")
        binding.trafficUpload.setDescriptionIfChanged(null)
        binding.trafficDownload.setDescriptionIfChanged(null)
        binding.statusIcon.observeTraffic(globePulse.observe(null, android.os.SystemClock.elapsedRealtime()))
    }

    suspend fun setForwarded(value: Long?) {
        withContext(Dispatchers.Main) {
            if (nodeDeadline != 0L && android.os.SystemClock.elapsedRealtime() >= nodeDeadline) {
                nodeDeadline = 0L
                homeNodeDelay = null
                renderHomeNode()
            }
            val mayAnimate = running && routeReadable && !modePending && !toggleRequested && targetRunning == null && globeCurrentRegion != null && binding.statusIcon.acceptsTrafficSamples()
            val sample = value?.takeIf { mayAnimate }?.trafficBytePair()?.let { HomeGlobeTrafficPulse.Counters(it.first, it.second) }
            binding.statusIcon.observeTraffic(globePulse.observe(sample, android.os.SystemClock.elapsedRealtime()))
            if (value == null) {
                lastTraffic = null
                binding.hasTrafficReading = false
            } else if (binding.clashRunning && lastTraffic != value) {
                lastTraffic = value
                binding.hasTrafficReading = true
                val uploaded = value.trafficUpload()
                val downloaded = value.trafficDownload()
                binding.trafficUpload.setTextIfChanged("↑ $uploaded")
                binding.trafficDownload.setTextIfChanged("↓ $downloaded")
                binding.trafficUpload.setDescriptionIfChanged(context.getString(R.string.home_total_sent, uploaded))
                binding.trafficDownload.setDescriptionIfChanged(context.getString(R.string.home_total_received, downloaded))
            }
        }
    }

    private fun updateModeCue(show: Boolean, enabled: Boolean) {
        val state = show to enabled
        if (modeCueState == state) return
        modeCueState = state
        val icon = modeCue.takeIf { show }
        icon?.alpha = if (enabled) 180 else 95
        binding.statusTitle.setCompoundDrawablesRelativeWithIntrinsicBounds(null, null, icon, null)
    }

    private fun resetPowerAnimation() {
        binding.statusIcon.animate().cancel()
        binding.statusIcon.scaleX = 1f
        binding.statusIcon.scaleY = 1f
    }

    private fun stopSyncRotation() {
        syncRotation?.cancel()
        syncRotation = null
        binding.btnQuickSync.rotation = 0f
    }

    private fun updateSyncRotation() {
        val button = binding.btnQuickSync
        if (!syncing || !showSyncShortcut || !ViewCompat.isAttachedToWindow(button) ||
            !button.hasWindowFocus() || button.windowVisibility != View.VISIBLE || !motionEnabled()) {
            if (syncRotation != null) stopSyncRotation()
            return
        }
        if (syncRotation != null) return
        // Only actual in-flight synchronization rotates the icon. Detaching or
        // reaching either terminal outcome stops it immediately. The existing
        // success/error message is owned by the activity.
        syncRotation = ObjectAnimator.ofFloat(button, View.ROTATION, 0f, 360f).apply {
            interpolator = android.view.animation.LinearInterpolator()
            duration = 900L
            repeatCount = ValueAnimator.INFINITE
            start()
        }
    }

    private fun resetModeTitleAnimation() {
        binding.statusTitle.animate().cancel()
        binding.statusTitle.alpha = 1f
        binding.statusTitle.scaleX = 1f
        binding.statusTitle.scaleY = 1f
    }

    private fun motionEnabled(): Boolean =
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) ValueAnimator.areAnimatorsEnabled()
        else runCatching {
            Settings.Global.getFloat(context.contentResolver, Settings.Global.ANIMATOR_DURATION_SCALE, 1f) > 0f
        }.getOrDefault(false)

    private fun modeTitlePressBackground(): StateListDrawable {
        fun shape() = GradientDrawable().apply {
            shape = GradientDrawable.RECTANGLE
            cornerRadius = 24f * context.resources.displayMetrics.density
            setColor(colorModeIdle)
        }
        // Static feedback also works with animations disabled. Non-clickable titles never
        // acquire pressed state; the empty default leaves the normal title transparent.
        return StateListDrawable().apply {
            addState(intArrayOf(android.R.attr.state_pressed), shape())
            addState(intArrayOf(android.R.attr.state_focused), shape())
            addState(intArrayOf(), android.graphics.drawable.ColorDrawable(android.graphics.Color.TRANSPARENT))
        }
    }

    private fun updateModeButtons() {
        fun button(view: MaterialButton, mode: TunnelState.Mode) {
            val control = HomeModeControl(running && routeReadable, modePending, effectiveMode == mode)
            // Explicit tint wins over Material's disabled tint: the selected
            // control stays visually strongest even though a second tap is a no-op.
            view.isEnabled = control.canSwitch
            view.isSelected = control.selected
            view.backgroundTintList = ColorStateList.valueOf(if (control.selected) colorModeSelected else colorModeIdle)
            view.setTextColor(if (control.selected) colorModeSelectedText else colorTextSecondary)
            view.strokeWidth = 0
            view.alpha = if (control.canSwitch || control.selected) 1f else 0.55f
            ViewCompat.setStateDescription(view, context.getString(
                if (control.selected) R.string.home_mode_selected else R.string.home_mode_not_selected
            ))
        }
        button(binding.homeModeRule, TunnelState.Mode.Rule)
        button(binding.homeModeGlobal, TunnelState.Mode.Global)
    }

    suspend fun setModePending(pending: Boolean) = withContext(Dispatchers.Main) {
        if (modePending != pending) {
            modePending = pending
            if (pending) clearHomeGlobe(clearRegions = false)
            updateModeButtons()
            renderHero()
        }
    }

    // A changed core mode and selected leaf are painted together. No
    // transient “Choose node” frame while only the mode is being refreshed.
    suspend fun applyHomeRoute(mode: TunnelState.Mode?, name: String?, ms: Int?, deadline: Long,
                               pending: Boolean, observedIp: String? = null, region: String? = null) = withContext(Dispatchers.Main) {
        val confirmedMode = mode.takeIf { running }
        val readable = confirmedMode != null
        val rerender = effectiveMode != confirmedMode || routeReadable != readable || modePending != pending
        effectiveMode = confirmedMode
        routeReadable = readable
        modePending = pending
        val nextRegion = region.takeIf { !pending && (confirmedMode == TunnelState.Mode.Rule || confirmedMode == TunnelState.Mode.Global) }
        if (globeCurrentRegion != nextRegion || homeNode != name || rerender) {
            globeCurrentRegion = nextRegion
            globePulse.clear()
            binding.statusIcon.clearTraffic()
        }
        renderGlobe()
        if ((confirmedMode != TunnelState.Mode.Rule && confirmedMode != TunnelState.Mode.Global) || name.isNullOrBlank()) {
            resetHomeNode()
        } else {
            homeNode = name
            homeNodeIp = observedIp.takeIf { !pending }
            val fresh = ms != null && android.os.SystemClock.elapsedRealtime() < deadline
            nodeDeadline = if (fresh) deadline else 0L
            homeNodeDelay = ms.takeIf { fresh }
            renderHomeNode()
        }
        if (rerender) {
            updateModeButtons()
            renderHero()
        }
    }

    // A busy profile lock or activity resume does not establish a new mode.
    // Keep the last confirmed display for the same UUID, but lock mode taps.
    suspend fun markHomeRouteUnconfirmed(pending: Boolean = modePending) = withContext(Dispatchers.Main) {
        clearHomeGlobe(clearRegions = false)
        clearHomeExitIp()
        if (routeReadable || modePending != pending) {
            routeReadable = false
            modePending = pending
            updateModeButtons()
            renderHero()
        }
    }

    suspend fun setMode(mode: TunnelState.Mode?) =
        applyHomeRoute(mode, null, null, 0L, pending = false)

    private fun resetHomeNode() {
        homeNode = null
        homeNodeDelay = null
        homeNodeIp = null
        nodeDeadline = 0L
        renderHomeNode()
    }

    val canDetectExitIp: Boolean
        get() = running && routeReadable && !modePending && targetRunning == null &&
            !toggleRequested && proxyScope == HomeProxyScope.Tun

    fun clearHomeExitIp() {
        if (homeNodeIp == null) return
        homeNodeIp = null
        renderHomeNode()
    }

    private fun renderHomeNode() {
        val name = homeNode
        val title = binding.homeNodeTitle
        val plan = binding.homeNodePlan
        val delay = binding.homeNodeDelay
        val ip = binding.homeNodeIp
        val rawIp = homeNodeIp?.takeIf { name != null }
        val ipLabel = rawIp?.let { context.getString(R.string.home_observed_ip, it) }
        ip.setTextIfChanged(rawIp)
        ip.setVisibilityIfChanged(if (rawIp == null) View.GONE else View.VISIBLE)
        val directLatency = homeNodeDelay.takeIf { name != null }
        delay.setTextIfChanged(directLatency?.let { context.getString(R.string.home_node_delay_ms, it) })
        delay.setVisibilityIfChanged(if (directLatency == null) View.GONE else View.VISIBLE)
        if (name == null) {
            val label = context.getString(R.string.home_choose_node)
            title.setTextIfChanged(label)
            plan.setTextIfChanged(null)
            plan.setVisibilityIfChanged(View.GONE)
            binding.cardProxy.setDescriptionIfChanged(label)
            return
        }
        val width = binding.homeNodeHeadline.availableTitleWidthPx.takeIf { it > 0 }?.toFloat()
            ?: (title.width - title.compoundPaddingLeft - title.compoundPaddingRight).toFloat()
        val presentation = HomeProxyCardTitle.present(homeRoutePrefix, name, width, measure = { title.paint.measureText(it) })
        // The visual title prefers the unabridged node. Middle ellipsis on its
        // own line preserves the final route identifier on narrow windows.
        title.setTextIfChanged(presentation.primary)
        plan.setTextIfChanged(presentation.secondary)
        plan.setVisibilityIfChanged(if (presentation.secondary == null) View.GONE else View.VISIBLE)
        val fullTitle = HomeProxyCardTitle.full(homeRoutePrefix, name)
        val description = if (directLatency != null) {
            context.getString(R.string.home_node_delay_description, fullTitle, directLatency)
        } else fullTitle
        binding.cardProxy.setDescriptionIfChanged(listOfNotNull(description, ipLabel).joinToString(" · "))
    }

    suspend fun setProfileCard(
        profileName: String?,
        subtitle: String?,
        expiryText: String?,
        expiryColor: Int?,
        flowInfo: String?,
        flowDescription: String?,
        flowPercentText: String?,
        flowPercentDescription: String?,
        flowProgress: Int,
    ) {
        withContext(Dispatchers.Main) {
            val card = ProfileCardPresentation(
                profileName?.takeIf { it.isNotBlank() }
                    ?: context.getString(if (hasActiveProfile) R.string.profile else R.string.home_no_active_subscription),
                subtitle?.takeIf(String::isNotBlank)
                    ?: if (!hasActiveProfile && profileName.isNullOrBlank())
                        context.getString(R.string.home_open_subscriptions_hint) else null,
                expiryText?.takeIf(String::isNotBlank),
                expiryColor ?: colorTextSecondary, flowInfo, flowDescription, flowPercentText,
                flowPercentDescription, flowProgress.coerceIn(0, 1000),
            )
            val previous = lastProfileCard
            if (previous == card) return@withContext
            lastProfileCard = card
            binding.profileTitle.setTextIfChanged(card.title)
            // Management is one focus target, while add/sync are independent.
            // Speak the complete title, details and expiry even if visual text wraps.
            binding.homeProfileOpenRow.setDescriptionIfChanged(
                listOfNotNull(card.title, card.detail, card.expiry).joinToString(", ")
            )
            binding.profileSubtitle.setTextIfChanged(card.detail)
            binding.profileSubtitle.visibility = if (card.detail == null) View.GONE else View.VISIBLE
            binding.profileExpiry.setTextIfChanged(card.expiry)
            if (previous?.expiryColor != card.expiryColor)
                binding.profileExpiry.setTextColor(card.expiryColor)
            binding.profileExpiry.visibility = if (card.expiry == null) View.GONE else View.VISIBLE

            val showFlow = !card.flowInfo.isNullOrBlank()
            binding.hasFlowInfo = showFlow
            if (showFlow) {
                binding.profileFlowInfo.setTextIfChanged(card.flowInfo)
                binding.profileFlowInfo.setDescriptionIfChanged(card.flowDescription)
                binding.profileFlowPercent.setTextIfChanged(card.percent)
                binding.profileFlowPercent.setDescriptionIfChanged(card.percentDescription)
                if (previous == null || previous.progress != card.progress || previous.flowInfo.isNullOrBlank()) {
                    binding.profileFlowProgressBar.progress = card.progress
                    val indicatorColor = when {
                        card.progress >= 850 -> colorError
                        card.progress >= 600 -> colorWarning
                        else -> colorSuccess
                    }
                    binding.profileFlowProgressBar.setIndicatorColor(indicatorColor)
                }
            }
        }
    }

    private fun nextStatusMode(): TunnelState.Mode? = HomeModeControl.nextMode(
        current = effectiveMode,
        ready = loaded && running && routeReadable && proxyScope == HomeProxyScope.Tun && targetRunning == null && !toggleRequested,
        pending = modePending,
    )

    private fun onStatusModeClicked() {
        when (nextStatusMode()) {
            TunnelState.Mode.Rule -> request(Request.ModeRule)
            TunnelState.Mode.Global -> request(Request.ModeGlobal)
            else -> Unit
        }
    }

    fun onPowerClicked() {
        val state = HomeConnectionState.resolve(loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning)
        if (state.powerActionEnabled(toggleRequested)) onHeroClicked()
    }

    fun onSetupClicked() {
        val state = HomeConnectionState.resolve(loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning)
        if (state.showsSetupAction && state.primaryActionEnabled()) onHeroClicked()
    }

    fun onFirstSetupImportClicked() {
        val state = HomeConnectionState.resolve(loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning)
        if (state.isFirstSetup(noSavedProfiles) && state.primaryActionEnabled(toggleRequested))
            request(Request.AddSubscription)
    }

    private fun onHeroClicked() {
        val action = heroAction ?: return
        // Suppress a second tap before the activity's first request is handled.
        if (action == Request.Connect || action == Request.Disconnect) {
            if (toggleRequested) return
            toggleRequested = true
            renderHero()
            if (!requests.trySend(action).isSuccess) {
                toggleRequested = false
                renderHero()
            }
            return
        }
        request(action)
    }

    fun request(request: Request) {
        val modeRequest = request == Request.ModeRule || request == Request.ModeGlobal
        if (modeRequest) {
            val desired = if (request == Request.ModeRule) TunnelState.Mode.Rule else TunnelState.Mode.Global
            if (!HomeModeControl(running && routeReadable, modePending, effectiveMode == desired).canSwitch) return
        }
        if (requests.trySend(request).isSuccess && modeRequest) {
            modePending = true
            updateModeButtons()
            renderHero()
        }
    }

    init {
        binding.self = this
        binding.executePendingBindings()
        binding.statusTitle.background = modeTitlePressBackground()
        binding.statusTitle.setOnClickListener { onStatusModeClicked() }
        binding.homeTrafficRanking.setHistoryActions(
            onClear = { command ->
                if (pendingHistoryClear != null) false
                else {
                    pendingHistoryClear = command
                    requests.trySend(Request.ClearTrafficHistory).isSuccess.also {
                        if (!it) pendingHistoryClear = null
                    }
                }
            },
            onRefresh = { request(Request.RefreshTrafficHistory) },
        )
        binding.homeHeader.limitReadableWidth()
        binding.homeReadableBody.limitReadableWidth()
        // Unlike node summaries, the subscription row also owns the leading
        // icon and sometimes a management chevron. renderHero reserves these.
        binding.homeProfileSummary.primaryTextWidthDp = 112f
        binding.homeNodeSummary.primaryTextWidthDp = 128f
        binding.btnQuickSync.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) {
                syncFocusObserver = v.viewTreeObserver.also {
                    it.addOnWindowFocusChangeListener(syncWindowFocusListener)
                }
                updateSyncRotation()
            }
            override fun onViewDetachedFromWindow(v: View) {
                syncFocusObserver?.takeIf { it.isAlive }?.removeOnWindowFocusChangeListener(syncWindowFocusListener)
                syncFocusObserver = null
                stopSyncRotation()
            }
        })
        binding.statusIcon.addOnAttachStateChangeListener(object : View.OnAttachStateChangeListener {
            override fun onViewAttachedToWindow(v: View) = Unit
            override fun onViewDetachedFromWindow(v: View) {
                resetPowerAnimation()
                resetModeTitleAnimation()
            }
        })
        binding.homeNodeHeadline.addOnLayoutChangeListener { _, left, _, right, _, oldLeft, _, oldRight, _ ->
            if (right - left != oldRight - oldLeft) renderHomeNode()
        }
        renderHero()
    }
}
