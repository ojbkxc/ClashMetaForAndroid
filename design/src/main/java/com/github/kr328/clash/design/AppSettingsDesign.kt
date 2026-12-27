package com.github.kr328.clash.design

import android.content.Context
import android.content.pm.PackageManager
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
        OpenGitHub,
        OpenLanguageSettings,
        CheckUpdate,
    }

    private val binding = DesignSettingsCommonBinding
        .inflate(context.layoutInflater, context.root, false)

    override val root: View
        get() = binding.root

    init {
        binding.surface = surface

        binding.activityBarLayout.applyFrom(context)

        binding.scrollRoot.bindAppBarElevation(binding.activityBarLayout)

        val currentVersion = try {
            context.packageManager.getPackageInfo(context.packageName, 0).versionName ?: ""
        } catch (e: PackageManager.NameNotFoundException) {
            ""
        }

        val screen = groupedSettingsPage(context, R.string.settings_simple_app_intro) {
            section(R.string.interface_)

            selectableList(
                value = uiStore::darkMode,
                values = DarkMode.values(),
                valuesText = arrayOf(
                    R.string.follow_system_android_10,
                    R.string.always_light,
                    R.string.always_dark
                ),
                icon = R.drawable.ic_baseline_brightness_4,
                title = R.string.dark_mode
            ) {
                listener = OnChangedListener {
                    requests.trySend(Request.ReCreateAllActivities)
                }
            }

            clickable(
                title = R.string.settings_simple_language,
                summary = if (Build.VERSION.SDK_INT >= 33)
                    R.string.settings_simple_language_app else R.string.settings_simple_language_device,
            ) {
                clicked { requests.trySend(Request.OpenLanguageSettings) }
            }

            advanced {
                section(R.string.behavior)

                switch(
                    value = behavior::autoRestart,
                    icon = R.drawable.ic_baseline_restore,
                    title = R.string.auto_restart,
                    summary = R.string.allow_clash_auto_restart,
                )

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

                section(R.string.about)

                clickable(
                    icon = R.drawable.ic_github,
                    title = R.string.about,
                    summary = "github.com/ojbkxc/ClashMetaForAndroid"
                ) {
                    clicked {
                        requests.trySend(Request.OpenGitHub)
                    }
                }

                clickable(
                    icon = R.drawable.ic_baseline_info,
                    title = R.string.version,
                    summary = currentVersion
                ) {
                    clicked {
                        requests.trySend(Request.CheckUpdate)
                    }
                }
            }
        }

        binding.content.addView(screen.root)
    }
}