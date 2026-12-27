package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.view.View
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.util.trafficCompactDownload
import com.github.kr328.clash.core.util.trafficCompactUpload
import com.github.kr328.clash.design.databinding.DesignMainBinding
import com.github.kr328.clash.design.model.HomeConnectionState
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor
import com.github.kr328.clash.design.util.root
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext

class MainDesign(context: Context) : Design<MainDesign.Request>(context) {
    enum class Request {
        ToggleStatus,
        OpenProxy,
        OpenProfiles,
        OpenSettings,
        OpenV2BoardLogin,
        SyncSubscription,
        AddSubscription,
    }

    private val binding = DesignMainBinding
        .inflate(context.layoutInflater, context.root, false)

    private data class ProfileSummary(
        val name: String?,
        val plan: String?,
        val expiry: String?,
        val expiryColor: Int?,
    )

    private var heroAction: Request? = null
    private var toggleRequested = false
    private var lastHero: Pair<HomeConnectionState, ProfileSummary?>? = null
    private var loaded = false
    private var running = false
    private var loggedIn = false
    private var hasActiveProfile = false
    private var syncing = false
    private var targetRunning: Boolean? = null
    private var summary: ProfileSummary? = null
    private var lastTraffic: Long? = null

    private val colorPrimary = context.resolveThemedColor(com.google.android.material.R.attr.colorPrimary)
    private val colorTextPrimary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val colorTextSecondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val colorSuccess = context.getColorCompat(R.color.color_success)
    private val colorWarning = context.getColorCompat(R.color.color_warning)
    private val colorError = context.getColorCompat(R.color.color_error)

    override val root: View
        get() = binding.root

    suspend fun setAccountInfo(loggedIn: Boolean, displayName: String?, balanceFen: Int) {
        withContext(Dispatchers.Main) {
            binding.accountLabel.text = if (loggedIn && !displayName.isNullOrBlank()) {
                displayName
            } else {
                context.getString(R.string.home_login_account)
            }
            if (loggedIn) {
                binding.accountBalance.text = String.format(java.util.Locale.US, "¥%.2f", balanceFen / 100.0)
                binding.accountBalance.setTextColor(
                    if (balanceFen > 0) colorPrimary else colorTextSecondary
                )
                binding.accountBalance.visibility = View.VISIBLE
            } else {
                binding.accountBalance.visibility = View.GONE
            }
        }
    }

    suspend fun setHeroState(
        running: Boolean,
        loggedIn: Boolean,
        hasActiveProfile: Boolean,
        profileName: String?,
        planName: String?,
        expiryText: String?,
        expiryColor: Int?,
        connectionSettled: Boolean,
    ) {
        withContext(Dispatchers.Main) {
            loaded = true
            this@MainDesign.running = running
            this@MainDesign.loggedIn = loggedIn
            this@MainDesign.hasActiveProfile = hasActiveProfile
            if (connectionSettled) {
                toggleRequested = false
                targetRunning = null
            }
            summary = ProfileSummary(profileName, planName, expiryText, expiryColor)
            binding.clashRunning = running
            binding.homeLoaded = true
            if (!running && lastTraffic != null) {
                lastTraffic = null
                binding.trafficUpload.text = ""
                binding.trafficDownload.text = ""
            }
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

    suspend fun setConnectionTarget(targetRunning: Boolean?) {
        withContext(Dispatchers.Main) {
            toggleRequested = false
            this@MainDesign.targetRunning = targetRunning
            renderHero()
        }
    }

    private fun renderHero() {
        val state = HomeConnectionState.resolve(
            loaded, running, hasActiveProfile, loggedIn, syncing, targetRunning
        )
        // Login can change while the service stays connected; update these independently
        // of the hero text/profile cache. Loading does not expose stale account actions.
        binding.showAccountEntry = state.showAccountShortcut
        binding.showQuickSync = state.showSyncShortcut(loggedIn)
        val profile = summary
        val presentation = state to profile
        if (presentation == lastHero) return
        lastHero = presentation

        heroAction = when (state) {
            HomeConnectionState.SignIn -> Request.OpenV2BoardLogin
            HomeConnectionState.GetRoutes -> Request.SyncSubscription
            HomeConnectionState.Ready, HomeConnectionState.Connected -> Request.ToggleStatus
            else -> null
        }

        val title = when (state) {
            HomeConnectionState.Loading -> R.string.home_loading
            HomeConnectionState.SignIn -> R.string.home_first_subscription
            HomeConnectionState.GetRoutes -> R.string.home_routes_title
            HomeConnectionState.Syncing -> R.string.home_syncing_routes
            HomeConnectionState.Ready -> R.string.home_local_ready
            HomeConnectionState.Connecting -> R.string.home_connecting
            HomeConnectionState.Connected -> R.string.home_service_on
            HomeConnectionState.Disconnecting -> R.string.home_disconnecting
        }

        val profileLabel = profile?.plan?.takeIf(String::isNotBlank)
            ?: profile?.name?.takeIf(String::isNotBlank)
        val subtitle = when (state) {
            HomeConnectionState.SignIn -> context.getString(R.string.home_first_subscription_hint)
            HomeConnectionState.GetRoutes, HomeConnectionState.Syncing -> context.getString(R.string.home_routes_hint)
            HomeConnectionState.Ready -> listOfNotNull(
                profileLabel,
                profile?.expiry?.takeIf(String::isNotBlank),
            ).joinToString(" · ")
            HomeConnectionState.Connected -> profileLabel.orEmpty()
            else -> profileLabel.orEmpty()
        }

        val cta = when (state) {
            HomeConnectionState.SignIn -> R.string.home_onboarding_cta
            HomeConnectionState.GetRoutes -> R.string.home_routes_cta
            HomeConnectionState.Ready -> R.string.home_connect_cta
            HomeConnectionState.Connected -> R.string.home_disconnect_cta
            else -> null
        }
        val icon = when (state) {
            HomeConnectionState.SignIn -> R.drawable.ic_baseline_person
            HomeConnectionState.GetRoutes, HomeConnectionState.Syncing,
            HomeConnectionState.Loading -> R.drawable.ic_baseline_sync
            HomeConnectionState.Connected, HomeConnectionState.Disconnecting -> R.drawable.ic_outline_flash
            else -> R.drawable.ic_baseline_play_arrow
        }

        val expiry = profile?.expiry?.takeIf { running && it.isNotBlank() }

        with(binding) {
            statusIcon.setImageResource(icon)
            statusIcon.imageTintList = ColorStateList.valueOf(if (running) colorSuccess else colorTextPrimary)
            statusTitle.setText(title)
            statusSubtitle.text = subtitle
            statusSubtitle.visibility = if (subtitle.isEmpty()) View.GONE else View.VISIBLE
            statusSubtitle.setTextColor(
                if (state == HomeConnectionState.Ready) profile?.expiryColor ?: colorTextSecondary
                else colorTextSecondary
            )
            statusActionPill.visibility = if (cta == null) View.GONE else View.VISIBLE
            if (cta != null) statusActionPill.setText(cta)
            statusExpiry.text = expiry.orEmpty()
            statusExpiry.setTextColor(profile?.expiryColor ?: colorTextSecondary)
            statusExpiry.visibility = if (expiry == null) View.GONE else View.VISIBLE
        }
    }

    suspend fun setForwarded(value: Long) {
        withContext(Dispatchers.Main) {
            if (binding.clashRunning && lastTraffic != value) {
                lastTraffic = value
                binding.trafficUpload.text = value.trafficCompactUpload()
                binding.trafficDownload.text = value.trafficCompactDownload()
            }
        }
    }

    // Only display the mode returned by the service. A missing/undecodable
    // result must never be presented as Rule mode.
    suspend fun setMode(mode: TunnelState.Mode?) {
        withContext(Dispatchers.Main) {
            binding.proxySubtitle.setText(when (mode) {
                TunnelState.Mode.Rule -> R.string.home_mode_rule_explanation
                TunnelState.Mode.Global -> R.string.home_mode_global_explanation
                TunnelState.Mode.Direct -> R.string.home_mode_direct_explanation
                TunnelState.Mode.Script -> R.string.home_mode_script_explanation
                null -> R.string.home_mode_unavailable
            })
        }
    }

    suspend fun setProfileCard(
        profileName: String?,
        subtitle: String?,
        flowInfo: String?,
        flowPercentText: String?,
        flowProgress: Int,
    ) {
        withContext(Dispatchers.Main) {
            binding.profileTitle.text = profileName?.takeIf { it.isNotBlank() }
                ?: context.getString(if (hasActiveProfile) R.string.profile else R.string.home_no_active_subscription)
            val detail = subtitle?.takeIf(String::isNotBlank)
                ?: if (!hasActiveProfile && profileName.isNullOrBlank()) {
                    context.getString(R.string.home_open_subscriptions_hint)
                } else null
            binding.profileSubtitle.text = detail
            binding.profileSubtitle.visibility = if (detail == null) View.GONE else View.VISIBLE

            val showFlow = !flowInfo.isNullOrBlank()
            binding.hasFlowInfo = showFlow
            if (showFlow) {
                binding.profileFlowInfo.text = flowInfo
                binding.profileFlowPercent.text = flowPercentText ?: ""
                binding.profileFlowProgressBar.progress = flowProgress.coerceIn(0, 1000)
                val indicatorColor = when {
                    flowProgress >= 850 -> colorError
                    flowProgress >= 600 -> colorWarning
                    else -> colorSuccess
                }
                binding.profileFlowProgressBar.setIndicatorColor(indicatorColor)
            }
        }
    }

    fun onHeroClicked() {
        val action = heroAction ?: return
        // Suppress a second tap before the activity's first request is handled.
        if (action == Request.ToggleStatus) {
            if (toggleRequested) return
            toggleRequested = true
        }
        request(action)
    }

    fun request(request: Request) {
        requests.trySend(request)
    }

    private fun Context.getColorCompat(resId: Int): Int {
        return androidx.core.content.ContextCompat.getColor(this, resId)
    }

    init {
        binding.self = this
        binding.executePendingBindings()
        renderHero()
    }
}
