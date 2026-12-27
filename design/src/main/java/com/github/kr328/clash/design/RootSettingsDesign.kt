package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.widget.LinearLayout
import com.github.kr328.clash.common.compat.getDrawableCompat
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.databinding.PreferenceSwitchBinding
import com.github.kr328.clash.design.model.RootCleanupPolicy
import com.github.kr328.clash.design.preference.ClickablePreference
import com.github.kr328.clash.design.preference.PreferenceScreen
import com.github.kr328.clash.design.preference.TipsPreference
import com.github.kr328.clash.design.preference.bindSwitchAccessibility
import com.github.kr328.clash.design.preference.clickable
import com.github.kr328.clash.design.preference.tips
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

class RootSettingsDesign(
    context: Context,
    initialState: State,
) : Design<RootSettingsDesign.Request>(context) {
    enum class Feature { TransparentProxy, LockBackground, DnsHijack }

    data class State(
        val authorized: Boolean,
        val enabled: Set<Feature>,
        val cleanupPending: Set<Feature> = emptySet(),
        val proxyRunning: Boolean = false,
    ) {
        fun nextEnabled(feature: Feature): Boolean = RootCleanupPolicy.nextEnabled(feature in enabled, feature in cleanupPending)
    }

    sealed interface Request {
        data class SetFeature(val feature: Feature, val enabled: Boolean) : Request
        data object ClearAllRules : Request
        data object RequestRoot : Request
    }

    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)
    private val switches = mutableMapOf<Feature, PreferenceSwitchBinding>()
    private val summaries = mutableMapOf<Feature, Int>()
    private lateinit var permission: ClickablePreference
    private lateinit var clearAll: ClickablePreference
    private lateinit var sessionNote: TipsPreference
    private var state = initialState
    private var busy = false

    override val root: View
        get() = binding.root

    init {
        binding.surface = surface
        binding.activityBarLayout.applyFrom(context)
        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val screen = groupedSettingsPage(context, R.string.nested_root_intro) {
            section(R.string.nested_root_session)
            sessionNote = tips(R.string.root_session_external)
            permission = clickable(
                icon = R.drawable.ic_baseline_sync,
                title = R.string.root_request_permission,
                summary = R.string.root_session_permission_summary,
            ) {
                clicked { submit(Request.RequestRoot) }
            }

            section(R.string.nested_root_features)
            addFeature(Feature.TransparentProxy, R.drawable.ic_baseline_vpn_lock,
                R.string.root_transparent_proxy, R.string.root_transparent_proxy_summary)
            tips(R.string.root_hotspot_scope)
            addFeature(Feature.LockBackground, R.drawable.ic_baseline_restore,
                R.string.root_lock_background, R.string.root_lock_background_summary)
            addFeature(Feature.DnsHijack, R.drawable.ic_baseline_dns,
                R.string.root_dns_hijack, R.string.root_dns_hijack_summary)

            section(R.string.nested_cleanup)
            clearAll = clickable(
                icon = R.drawable.ic_baseline_clear_all,
                title = R.string.clear_all_root_rules,
                summary = R.string.clear_all_root_rules_summary,
            ) {
                clicked { submit(Request.ClearAllRules) }
            }
        }

        binding.content.addView(screen.root)
        updateState(initialState)
    }

    private fun PreferenceScreen.addFeature(feature: Feature, icon: Int, title: Int, summary: Int) {
        val row = PreferenceSwitchBinding.inflate(context.layoutInflater, root, false)
        row.iconView.background = context.getDrawableCompat(icon)
        row.iconView.visibility = View.VISIBLE
        row.bindSwitchAccessibility()
        row.titleView.setText(title)
        row.summaryView.setText(summary)
        row.root.setOnClickListener {
            // These are intent controls: do not flip the switch until the operation is accepted.
            submit(Request.SetFeature(feature, state.nextEnabled(feature)))
        }
        switches[feature] = row
        summaries[feature] = summary
        root.addView(row.root, LinearLayout.LayoutParams(
            LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT,
        ))
    }

    private fun submit(request: Request) {
        if (busy || (request != Request.RequestRoot && !state.authorized)) return
        if (request is Request.SetFeature && request.enabled) return
        busy = true
        render()
        if (!requests.trySend(request).isSuccess) updateState(state)
    }

    fun updateState(state: State) {
        busy = false
        refreshState(state)
    }

    fun refreshState(state: State) {
        this.state = state
        render()
    }

    private fun render() {
        val authorized = state.authorized
        sessionNote.text = context.getString(
            when {
                busy -> R.string.settings_simple_root_busy
                state.cleanupPending.isNotEmpty() -> if (authorized) R.string.root_cleanup_retry else R.string.root_cleanup_reauthorize
                state.enabled.isNotEmpty() && !state.proxyRunning -> R.string.root_disconnect_cleanup_hint
                authorized -> R.string.root_session_active
                else -> R.string.root_session_external
            }
        )
        permission.view.visibility = if (authorized) View.GONE else View.VISIBLE
        permission.enabled = !busy
        clearAll.enabled = authorized && !busy
        switches.forEach { (feature, row) ->
            val pending = feature in state.cleanupPending
            val saved = feature in state.enabled
            row.switchView.isChecked = saved
            row.summaryView.setText(when {
                pending -> R.string.root_cleanup_retry_feature
                saved -> summaries.getValue(feature)
                else -> R.string.root_new_enable_unavailable
            })
            val enabled = RootCleanupPolicy.canInteract(authorized, busy, saved, pending)
            row.root.isEnabled = enabled
            row.root.isFocusable = enabled
            row.root.isClickable = enabled
            row.root.alpha = if (enabled) 1f else 0.45f
        }
    }
}
