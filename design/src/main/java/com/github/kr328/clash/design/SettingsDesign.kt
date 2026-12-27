package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.databinding.DesignSettingsBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.limitReadableWidth
import com.github.kr328.clash.design.util.root

class SettingsDesign(context: Context, advancedInitiallyExpanded: Boolean = false) : Design<SettingsDesign.Request>(context) {
    enum class Request {
        StartApp,
        CheckUpdate,
        ViewSyncLog,
        DiagnoseConnection,
        OpenHelp,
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
        binding.settingsReadableBody.limitReadableWidth()
        listOf(binding.generalHeading, binding.networkHeading, binding.maintenanceHeading).forEach {
            ViewCompat.setAccessibilityHeading(it, true)
        }
        applyAdvancedVisibility()
    }

    fun toggleAdvanced() {
        advancedExpanded = !advancedExpanded
        applyAdvancedVisibility()
    }

    private fun applyAdvancedVisibility() {
        binding.advancedGroup.visibility = if (advancedExpanded) View.VISIBLE else View.GONE
        binding.advancedToggle.title = context.getText(
            if (advancedExpanded) R.string.settings_simple_collapse else R.string.settings_simple_expand
        )
        binding.advancedToggle.setDisclosure(advancedExpanded)
    }

    fun request(request: Request) {
        requests.trySend(request)
    }
}