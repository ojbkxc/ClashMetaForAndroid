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

class SettingsDesign(
    context: Context,
    advancedInitiallyExpanded: Boolean = false,
    private val rust: Boolean = false,
) : Design<SettingsDesign.Request>(context) {
    enum class Request {
        StartApp,
        OpenAbout,
        StartNetwork,
        StartOverride,
        StartMetaFeature,
        OpenLogs,
        OpenPlugins,
        StartRoot,
    }

    private val binding = DesignSettingsBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    var advancedExpanded: Boolean = !rust && advancedInitiallyExpanded
        private set

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)
        binding.settingsReadableBody.limitReadableWidth()
        listOf(binding.generalHeading, binding.networkHeading, binding.maintenanceHeading).forEach {
            ViewCompat.setAccessibilityHeading(it, true)
        }
        binding.pluginsEntry.visibility = if (rust) View.VISIBLE else View.GONE
        if (rust) {
            binding.advancedToggle.visibility = View.GONE
            binding.networkHeading.visibility = View.GONE
            binding.overrideEntry.visibility = View.GONE
            binding.metaEntry.visibility = View.GONE
        }
        applyAdvancedVisibility()
    }

    fun showRootCleanup(needed: Boolean) {
        if (!rust) return
        binding.advancedGroup.visibility = if (needed) View.VISIBLE else View.GONE
        binding.rootEntry.title = context.getText(R.string.settings_root_cleanup)
    }

    fun setSummaries(appSummary: CharSequence, networkSummary: CharSequence, aboutSummary: CharSequence) {
        binding.appEntry.summary = appSummary
        binding.networkEntry.summary = networkSummary
        binding.aboutEntry.summary = aboutSummary
    }

    fun toggleAdvanced() {
        if (rust) return
        advancedExpanded = !advancedExpanded
        applyAdvancedVisibility(animate = true)
    }

    private fun applyAdvancedVisibility(animate: Boolean = false) {
        binding.advancedGroup.visibility = if (advancedExpanded) View.VISIBLE else View.GONE
        binding.advancedToggle.title = context.getText(
            if (advancedExpanded) R.string.settings_simple_collapse else R.string.settings_simple_expand
        )
        binding.advancedToggle.setDisclosure(advancedExpanded, animate)
    }

    fun request(request: Request) {
        if (request == Request.OpenPlugins && !rust) return
        if (rust && (request == Request.StartOverride || request == Request.StartMetaFeature)) return
        requests.trySend(request)
    }
}