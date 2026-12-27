package com.github.kr328.clash

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import com.github.kr328.clash.design.SyncLogDesign
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.v2board.SyncLog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import com.github.kr328.clash.design.R as DesignR

class SyncLogActivity : BaseActivity<SyncLogDesign>() {
    override suspend fun main() {
        val design = SyncLogDesign(this)
        setContentDesign(design)

        var visibleLineCount = 0

        suspend fun loadLogs() {
            val (content, lines) = withContext(Dispatchers.IO) {
                val text = runCatching { SyncLog.readAsync().get() }.getOrElse { SyncLog.getFormatted() }
                text to text.lineSequence().count { it.isNotBlank() }
            }
            visibleLineCount = lines
            design.setLogContent(content)
        }

        loadLogs()
        val refreshTicker = ticker(1500)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    if (it == Event.ActivityStart) loadLogs()
                }
                if (activityStarted) refreshTicker.onReceive { loadLogs() }
                design.requests.onReceive {
                    when (it) {
                        SyncLogDesign.Request.Refresh -> loadLogs()
                        SyncLogDesign.Request.Clear -> {
                            val cleared = withContext(Dispatchers.IO) {
                                runCatching { SyncLog.clearAsync().get() }.isSuccess
                            }
                            loadLogs()
                            design.showToast(
                                if (cleared) DesignR.string.sync_log_cleared else DesignR.string.log_clear_failed,
                                ToastDuration.Short
                            )
                        }
                        SyncLogDesign.Request.Copy -> {
                            val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            clipboard.setPrimaryClip(
                                ClipData.newPlainText(getString(DesignR.string.ph_sync_copy), getString(
                                    DesignR.string.ph_sync_summary, BuildConfig.VERSION_NAME,
                                    android.os.Build.VERSION.SDK_INT, visibleLineCount,
                                ))
                            )
                            design.showToast(DesignR.string.ph_sync_ready, ToastDuration.Short)
                        }
                    }
                }
            }
        }
    }
}
