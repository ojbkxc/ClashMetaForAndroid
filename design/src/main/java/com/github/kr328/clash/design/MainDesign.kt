package com.github.kr328.clash.design

import android.content.Context
import android.content.res.ColorStateList
import android.graphics.drawable.GradientDrawable
import android.view.View
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.util.trafficCompactDownload
import com.github.kr328.clash.core.util.trafficCompactUpload
import com.github.kr328.clash.design.databinding.DesignMainBinding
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

    private var heroAction = Request.ToggleStatus
    private var lastTraffic: Long? = null

    private val colorPrimary = context.resolveThemedColor(com.google.android.material.R.attr.colorPrimary)
    private val colorCardBg = context.resolveThemedColor(R.attr.colorCardBackground)
    private val colorCardStroke = context.resolveThemedColor(R.attr.colorCardStroke)
    private val colorTextPrimary = context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface)
    private val colorTextSecondary = context.resolveThemedColor(R.attr.colorTextSecondary)
    private val colorButtonBg = context.resolveThemedColor(R.attr.colorPrimaryButtonBg)
    private val colorButtonText = context.resolveThemedColor(R.attr.colorPrimaryButtonText)
    private val colorSuccess = context.getColorCompat(R.color.color_success)
    private val colorWarning = context.getColorCompat(R.color.color_warning)
    private val colorError = context.getColorCompat(R.color.color_error)

    override val root: View
        get() = binding.root

    suspend fun setAccountInfo(loggedIn: Boolean, displayName: String?, balanceFen: Int) {
        withContext(Dispatchers.Main) {
            binding.isLoggedIn = loggedIn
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
                binding.balancePill.visibility = View.VISIBLE
            } else {
                binding.balancePill.visibility = View.GONE
            }
        }
    }

    suspend fun setClashRunning(running: Boolean) {
        withContext(Dispatchers.Main) {
            binding.clashRunning = running
            if (!running) {
                lastTraffic = null
                binding.trafficUpload.text = ""
                binding.trafficDownload.text = ""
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
    ) {
        withContext(Dispatchers.Main) {
            binding.clashRunning = running
            heroAction = when {
                running || hasActiveProfile -> Request.ToggleStatus
                loggedIn -> Request.SyncSubscription
                else -> Request.OpenV2BoardLogin
            }

            val dp1 = context.resources.displayMetrics.density
            val pillRadius = 999f * dp1

            when {
                running -> {
                    binding.cardStatus.setCardBackgroundColor(colorCardBg)
                    binding.cardStatus.strokeWidth = dp1.toInt().coerceAtLeast(1)
                    binding.cardStatus.strokeColor = colorCardStroke
                    binding.statusIcon.setImageResource(R.drawable.ic_outline_flash)
                    binding.statusIcon.imageTintList = ColorStateList.valueOf(colorSuccess)
                    binding.statusTitle.text = context.getString(R.string.home_connected)
                    binding.statusTitle.setTextColor(colorTextPrimary)

                    val sub = listOfNotNull(
                        planName?.takeIf { it.isNotBlank() },
                        profileName?.takeIf { it.isNotBlank() },
                    ).firstOrNull() ?: context.getString(R.string.home_tap_to_disconnect)
                    binding.statusSubtitle.text = sub
                    binding.statusSubtitle.setTextColor(colorTextSecondary)

                    binding.statusActionPill.text = context.getString(R.string.home_disconnect_cta)
                    binding.statusActionPill.setTextColor(colorButtonText)
                    binding.statusActionPill.background = GradientDrawable().apply {
                        cornerRadius = pillRadius
                        setColor(colorButtonBg)
                    }

                    if (!expiryText.isNullOrBlank()) {
                        binding.statusExpiry.text = expiryText
                        binding.statusExpiry.setTextColor(expiryColor ?: colorTextSecondary)
                        binding.statusExpiry.visibility = View.VISIBLE
                    } else {
                        binding.statusExpiry.text = ""
                        binding.statusExpiry.setTextColor(colorTextSecondary)
                        binding.statusExpiry.visibility = View.GONE
                    }
                }
                heroAction != Request.ToggleStatus -> {
                    binding.cardStatus.setCardBackgroundColor(colorCardBg)
                    binding.cardStatus.strokeWidth = dp1.toInt().coerceAtLeast(1)
                    binding.cardStatus.strokeColor = colorCardStroke
                    binding.statusIcon.setImageResource(R.drawable.ic_baseline_person)
                    binding.statusIcon.imageTintList = ColorStateList.valueOf(colorTextPrimary)
                    binding.statusTitle.text = context.getString(
                        if (loggedIn) R.string.home_routes_title else R.string.home_onboarding_title
                    )
                    binding.statusTitle.setTextColor(colorTextPrimary)
                    binding.statusSubtitle.text = context.getString(
                        if (loggedIn) R.string.home_routes_hint else R.string.home_onboarding_subtitle
                    )
                    binding.statusSubtitle.setTextColor(colorTextSecondary)

                    binding.statusActionPill.text = context.getString(
                        if (loggedIn) R.string.home_routes_cta else R.string.home_onboarding_cta
                    )
                    binding.statusActionPill.setTextColor(colorButtonText)
                    binding.statusActionPill.background = GradientDrawable().apply {
                        cornerRadius = pillRadius
                        setColor(colorButtonBg)
                    }

                    binding.statusExpiry.visibility = View.GONE
                    binding.statusExpiry.setTextColor(colorTextSecondary)
                }
                else -> {
                    binding.cardStatus.setCardBackgroundColor(colorCardBg)
                    binding.cardStatus.strokeWidth = dp1.toInt().coerceAtLeast(1)
                    binding.cardStatus.strokeColor = colorCardStroke
                    binding.statusIcon.setImageResource(R.drawable.ic_baseline_play_arrow)
                    binding.statusIcon.imageTintList = ColorStateList.valueOf(colorTextPrimary)
                    binding.statusTitle.text = context.getString(R.string.home_tap_to_connect)
                    binding.statusTitle.setTextColor(colorTextPrimary)

                    val sub = buildString {
                        val label = planName?.takeIf { it.isNotBlank() }
                            ?: profileName?.takeIf { it.isNotBlank() }
                            ?: context.getString(R.string.home_disconnected)
                        append(label)
                        if (!expiryText.isNullOrBlank()) {
                            append(" · ")
                            append(expiryText)
                        }
                    }
                    binding.statusSubtitle.text = sub
                    binding.statusSubtitle.setTextColor(expiryColor ?: colorTextSecondary)

                    binding.statusActionPill.text = context.getString(R.string.home_connect_cta)
                    binding.statusActionPill.setTextColor(colorButtonText)
                    binding.statusActionPill.background = GradientDrawable().apply {
                        cornerRadius = pillRadius
                        setColor(colorButtonBg)
                    }

                    binding.statusExpiry.visibility = View.GONE
                    binding.statusExpiry.setTextColor(colorTextSecondary)
                }
            }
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

    suspend fun setMode(mode: TunnelState.Mode) {
        withContext(Dispatchers.Main) {
            val modeText = when (mode) {
                TunnelState.Mode.Direct -> context.getString(R.string.direct_mode)
                TunnelState.Mode.Global -> context.getString(R.string.global_mode)
                TunnelState.Mode.Rule -> context.getString(R.string.rule_mode)
                else -> context.getString(R.string.rule_mode)
            }
            binding.proxySubtitle.text = context.getString(R.string.home_select_node_hint, modeText)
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
                ?: context.getString(R.string.home_no_subscription)
            binding.profileSubtitle.text = subtitle?.takeIf { it.isNotBlank() }
                ?: context.getString(R.string.home_no_subscription_hint)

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
        request(heroAction)
    }

    fun request(request: Request) {
        requests.trySend(request)
    }

    private fun Context.getColorCompat(resId: Int): Int {
        return androidx.core.content.ContextCompat.getColor(this, resId)
    }

    init {
        binding.self = this
    }
}
