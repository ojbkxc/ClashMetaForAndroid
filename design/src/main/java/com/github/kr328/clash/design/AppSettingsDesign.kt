package com.github.kr328.clash.design

import android.content.Context
import android.os.Build
import android.view.View
import com.github.kr328.clash.design.databinding.DesignSettingsCommonBinding
import com.github.kr328.clash.design.model.Behavior
import com.github.kr328.clash.design.model.DarkMode
import com.github.kr328.clash.design.preference.*
import com.github.kr328.clash.design.store.UiStore
import com.github.kr328.clash.design.util.applyFrom
import com.github.kr328.clash.design.util.bindAppBarElevation
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.root
import com.github.kr328.clash.service.store.ServiceStore

class AppSettingsDesign(
    context: Context,
    uiStore: UiStore,
    srvStore: ServiceStore,
    behavior: Behavior,
    running: Boolean,
    onHideIconChange: (hide: Boolean) -> Unit,
) : Design<AppSettingsDesign.Request>(context) {
    enum class Request {
        ReCreateAllActivities,
        OpenLanguageSettings,
    }

    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    init {
        binding.surface = surface

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val screen = groupedSettingsPage(context) {
            section(R.string.settings_simple_appearance)

            selectableList(
                value = uiStore::darkMode,
                values = DarkMode.values(),
                valuesText = arrayOf(
                    R.string.follow_system_android_10,
                    R.string.always_light,
                    R.string.always_dark
                ),
                icon = R.drawable.ic_settings_appearance_line,
                title = R.string.dark_mode
            ) {
                listener = OnChangedListener {
                    requests.trySend(Request.ReCreateAllActivities)
                }
            }

            clickable(
                icon = R.drawable.ic_settings_globe_line,
                title = R.string.settings_simple_language,
                summary = if (Build.VERSION.SDK_INT >= 33)
                    R.string.settings_simple_language_app else R.string.settings_simple_language_device,
            ) {
                clicked { requests.trySend(Request.OpenLanguageSettings) }
            }

            section(R.string.behavior)

            switch(
                value = behavior::autoRestart,
                icon = R.drawable.ic_baseline_restore,
                title = R.string.settings_boot_restart,
                summary = R.string.settings_boot_restart_summary,
            )

            advanced(R.string.settings_icons_notifications) {
                section(R.string.interface_)

                switch(
                    value = uiStore::hideAppIcon,
                    icon = R.drawable.ic_baseline_hide,
                    title = R.string.hide_app_icon_title,
                    summary = R.string.hide_app_icon_desc,
                ) {
                    listener = OnChangedListener {
                        onHideIconChange(uiStore::hideAppIcon.get())
                    }
                }

                switch(
                    value = uiStore::hideFromRecents,
                    icon = R.drawable.ic_baseline_stack,
                    title = R.string.hide_from_recents_title,
                    summary = R.string.hide_from_recents_desc,
                ) {
                    listener = OnChangedListener {
                        requests.trySend(Request.ReCreateAllActivities)
                    }
                }

                section(R.string.service)

                switch(
                    value = srvStore::dynamicNotification,
                    icon = R.drawable.ic_baseline_domain,
                    title = R.string.show_traffic,
                    summary = R.string.show_traffic_summary
                ) {
                    enabled = !running
                }

            }
        }

        binding.content.addView(screen.root)
    }
}