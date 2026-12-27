package com.github.kr328.clash

import android.content.ActivityNotFoundException
import android.content.Intent
import android.widget.Toast
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.design.R as DesignR
import com.github.kr328.clash.design.HelpDesign
import kotlinx.coroutines.isActive

class HelpActivity : BaseActivity<HelpDesign>() {
    override suspend fun main() {
        val design = HelpDesign(
            this,
            openProfiles = { startActivity(ProfilesActivity::class.intent) },
            openSync = { startActivity(SyncLogActivity::class.intent) },
            openLogs = { startActivity(LogsActivity::class.intent) },
        ) {
            try {
                startActivity(Intent(Intent.ACTION_VIEW).setData(it))
            } catch (_: ActivityNotFoundException) {
                Toast.makeText(this, DesignR.string.ph_link_unavailable, Toast.LENGTH_SHORT).show()
            }
        }

        setContentDesign(design)

        while (isActive) {
            events.receive()
        }
    }
}