package com.github.kr328.clash

import android.os.Bundle
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.SettingsDesign
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.store.ServiceStore
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.withContext
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select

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
                    if (it == Event.ActivityStart && Clash.isRust) {
                        design.showRootCleanup(withContext(Dispatchers.IO) {
                            ServiceStore(this@SettingsActivity).run {
                                rootCleanupPending.isNotEmpty() || rootTransparentProxy || rootLockBackground || rootDnsHijack
                            }
                        })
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
                        SettingsDesign.Request.OpenExitIp ->
                            ExitIpDialog.show(this@SettingsActivity)
                        SettingsDesign.Request.StartOverride ->
                            startActivity(OverrideSettingsActivity::class.intent)
                        SettingsDesign.Request.StartMetaFeature ->
                            startActivity(MetaFeatureSettingsActivity::class.intent)
                        SettingsDesign.Request.OpenConnections ->
                            startActivity(ConnectionsActivity::class.intent)
                        SettingsDesign.Request.OpenLogs -> {
                            val destination = withContext(Dispatchers.IO) {
                                LogsActivity.destination(this@SettingsActivity)
                            }
                            if (activityStarted && !isFinishing && !isDestroyed) startActivity(destination)
                        }
                        SettingsDesign.Request.StartRoot ->
                            startActivity(RootSettingsActivity::class.intent)
                    }
                }
            }
        }
    }

    private companion object {
        const val STATE_ADVANCED_EXPANDED = "settings.advanced_expanded"
    }
}
