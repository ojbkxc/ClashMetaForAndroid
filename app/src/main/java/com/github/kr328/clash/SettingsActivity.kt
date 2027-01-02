package com.github.kr328.clash

import android.os.Bundle
import com.github.kr328.clash.common.util.componentName
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.SettingsDesign
import com.github.kr328.clash.design.model.AppScopeLabels
import com.github.kr328.clash.design.model.DarkMode
import com.github.kr328.clash.service.store.ServiceStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class SettingsActivity : BaseActivity<SettingsDesign>() {
    private var restoredAdvanced = false

    override fun onCreate(savedInstanceState: Bundle?) {
        restoredAdvanced = savedInstanceState?.getBoolean(STATE_ADVANCED_EXPANDED) ?: false
        super.onCreate(savedInstanceState)
    }

    override fun onSaveInstanceState(outState: Bundle) {
        outState.putBoolean(STATE_ADVANCED_EXPANDED, design?.advancedExpanded ?: restoredAdvanced)
        super.onSaveInstanceState(outState)
    }

    override suspend fun main() {
        val design = SettingsDesign(this, restoredAdvanced, Clash.isRust)

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    if (it == Event.ActivityStart) {
                        val snapshot = withContext(Dispatchers.IO) { readSummaries() }
                        design.setSummaries(snapshot.app, snapshot.network, snapshot.about)
                        if (Clash.isRust) design.showRootCleanup(snapshot.rootCleanupNeeded)
                    }
                }
                design.requests.onReceive {
                    if (!activityStarted || isFinishing || isDestroyed) return@onReceive
                    when (it) {
                        SettingsDesign.Request.StartApp ->
                            startActivity(AppSettingsActivity::class.intent)
                        SettingsDesign.Request.OpenAbout ->
                            startActivity(AboutActivity::class.intent)
                        SettingsDesign.Request.StartNetwork ->
                            startActivity(NetworkSettingsActivity::class.intent)
                        SettingsDesign.Request.StartOverride ->
                            startActivity(OverrideSettingsActivity::class.intent)
                        SettingsDesign.Request.StartMetaFeature ->
                            startActivity(MetaFeatureSettingsActivity::class.intent)
                        SettingsDesign.Request.OpenLogs -> {
                            val destination = withContext(Dispatchers.IO) {
                                LogsActivity.destination(this@SettingsActivity)
                            }
                            if (activityStarted && !isFinishing && !isDestroyed) startActivity(destination)
                        }
                        SettingsDesign.Request.OpenPlugins ->
                            if (Clash.isRust) startActivity(PluginCenterActivity::class.intent)
                        SettingsDesign.Request.StartRoot ->
                            startActivity(RootSettingsActivity::class.intent)
                    }
                }
            }
        }
    }

    private data class SettingsSummaries(
        val app: CharSequence,
        val network: CharSequence,
        val about: CharSequence,
        val rootCleanupNeeded: Boolean,
    )

    private fun readSummaries(): SettingsSummaries {
        val store = ServiceStore(this)
        val darkLabel = getString(when (uiStore.darkMode) {
            DarkMode.Auto -> DesignR.string.follow_system_android_10
            DarkMode.ForceLight -> DesignR.string.always_light
            DarkMode.ForceDark -> DesignR.string.always_dark
        })
        val bootEnabled = try {
            isBootRestoreEnabled(packageManager.getComponentEnabledSetting(RestartReceiver::class.componentName))
        } catch (_: Exception) {
            false
        }
        val appSummary = if (bootEnabled) {
            getString(DesignR.string.settings_summary_pair, darkLabel, getString(DesignR.string.settings_boot_restart))
        } else {
            darkLabel
        }
        val scopeLabel = getString(AppScopeLabels.title(store.accessControlMode))
        val ipv6Label = getString(
            if (store.allowIpv6) DesignR.string.settings_summary_ipv6_on
            else DesignR.string.settings_summary_ipv6_off
        )
        val networkSummary = getString(DesignR.string.settings_summary_pair, scopeLabel, ipv6Label)
        val engineLabel = getString(
            if (Clash.isRust) DesignR.string.settings_summary_engine_rust
            else DesignR.string.settings_summary_engine_go
        )
        val aboutSummary = getString(DesignR.string.settings_summary_pair, "v${BuildConfig.VERSION_NAME}", engineLabel)
        val cleanupNeeded = store.run {
            rootCleanupPending.isNotEmpty() || rootTransparentProxy || rootLockBackground || rootDnsHijack
        }
        return SettingsSummaries(appSummary, networkSummary, aboutSummary, cleanupNeeded)
    }

    private companion object {
        const val STATE_ADVANCED_EXPANDED = "settings.advanced_expanded"
    }
}
