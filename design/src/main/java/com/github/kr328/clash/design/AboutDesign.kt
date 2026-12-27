package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.preference.clickable
import com.github.kr328.clash.design.preference.tips
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root

/** Version and legal information only. No update checks, tutorials or resource browser. */
class AboutDesign(context: Context, versionLabel: String) : Design<AboutDesign.Request>(context) {
    enum class Request { Privacy, License, Notices, Source }

    private val binding = DesignSettingsCommonBinding.inflate(context.layoutInflater, context.root, false)
    override val root: View get() = binding.root

    init {
        binding.surface = surface
        binding.activityBarLayout.applyFrom(context)
        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)
        val screen = groupedSettingsPage(context, R.string.about) {
            section(R.string.version)
            tips(R.string.version) { text = versionLabel }

            section(R.string.settings_about_legal)
            clickable(title = R.string.settings_about_privacy) {
                clicked { requests.trySend(Request.Privacy) }
            }
            clickable(title = R.string.settings_about_license) {
                clicked { requests.trySend(Request.License) }
            }
            clickable(title = R.string.settings_about_notices) {
                clicked { requests.trySend(Request.Notices) }
            }
            // A source-code access link is distinct from optional external documentation.
            clickable(title = R.string.settings_about_source) {
                clicked { requests.trySend(Request.Source) }
            }
        }
        binding.content.addView(screen.root)
    }
}
