package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.util.*

/** Honest entry while the platform has no verified optional execution host.
 * A missing host is not an empty market. No download or execution is triggered. */
class PluginCenterDesign(context: Context) : Design<Unit>(context) {
    private val binding = DesignSettingsCommonBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root

    init {
        binding.surface = surface
        binding.activityBarLayout.applyFrom(context)
        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)
        val screen = groupedSettingsPage(context) {
            section(R.string.plugin_host_unavailable)
            value(context.getString(R.string.plugin_host_unavailable_detail))
        }
        binding.content.addView(screen.root)
    }
}
