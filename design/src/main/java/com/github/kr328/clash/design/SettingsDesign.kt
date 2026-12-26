package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsBinding
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

class SettingsDesign(context: Context) : Design<SettingsDesign.Request>(context) {
    enum class Request {
        StartApp,
        CheckUpdate,
        ViewSyncLog,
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

    init {
        binding.self = this

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)
    }

    fun toggleAdvanced() {
        val expand = binding.advancedGroup.visibility != View.VISIBLE
        binding.advancedGroup.visibility = if (expand) View.VISIBLE else View.GONE
        binding.advancedToggle.setText(if (expand) R.string.hide_advanced else R.string.show_advanced)
    }

    fun request(request: Request) {
        requests.trySend(request)
    }
}