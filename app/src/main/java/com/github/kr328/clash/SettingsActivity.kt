package com.github.kr328.clash

import android.os.Bundle
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.SettingsDesign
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
        val design = SettingsDesign(this, restoredAdvanced)

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                }
                design.requests.onReceive {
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
                        SettingsDesign.Request.OpenTools ->
                            startActivity(ToolsActivity::class.intent)
                        SettingsDesign.Request.OpenLogs ->
                            startActivity(LogsActivity::class.intent)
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
