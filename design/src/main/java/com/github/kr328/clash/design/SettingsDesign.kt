package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

class SettingsDesign(context: Context, advancedInitiallyExpanded: Boolean = false) : Design<SettingsDesign.Request>(context) {
    enum class Request {
        StartApp,
        CheckUpdate,
        ViewSyncLog,
        DiagnoseConnection,
        StartNetwork,
        StartOverride,
        StartMetaFeature,
        OpenProviders,
        OpenLogs,
        StartRoot,
    }

    private val binding = DesignSettingsBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    var advancedExpanded: Boolean = advancedInitiallyExpanded
        private set

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)
        applyAdvancedVisibility()
    }

    fun toggleAdvanced() {
        advancedExpanded = !advancedExpanded
        applyAdvancedVisibility()
    }

    private fun applyAdvancedVisibility() {
        binding.advancedGroup.visibility = if (advancedExpanded) View.VISIBLE else View.GONE
        binding.advancedToggle.title = context.getText(
            if (advancedExpanded) R.string.settings_collapse_advanced else R.string.settings_expand_advanced
        )
        binding.advancedToggle.setDisclosure(advancedExpanded)
    }

    fun request(request: Request) {
        requests.trySend(request)
    }
}