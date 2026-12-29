package com.github.kr328.clash.design

import android.content.Context
import android.view.View
import android.view.Gravity
import android.widget.ImageView
import android.widget.LinearLayout
import kotlin.math.roundToInt
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.preference.clickable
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
        val screen = groupedSettingsPage(context) {
            section(R.string.version)
            value(versionLabel)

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
        val density = context.resources.displayMetrics.density
        screen.root.addView(ImageView(context).apply {
            setImageResource(R.drawable.ic_brand_mark)
            scaleType = ImageView.ScaleType.FIT_CENTER
            importantForAccessibility = View.IMPORTANT_FOR_ACCESSIBILITY_NO
        }, 0, LinearLayout.LayoutParams((64 * density).roundToInt(), (64 * density).roundToInt()).apply {
            gravity = Gravity.CENTER_HORIZONTAL
            topMargin = (12 * density).roundToInt()
            bottomMargin = (4 * density).roundToInt()
        })
        binding.content.addView(screen.root)
    }
}
