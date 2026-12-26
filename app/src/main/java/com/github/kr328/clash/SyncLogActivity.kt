package com.github.kr328.clash

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import com.github.kr328.clash.design.SyncLogDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.v2board.SyncLog
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import java.io.File
import com.github.kr328.clash.design.R as DesignR

class SyncLogActivity : BaseActivity<SyncLogDesign>() {
    override suspend fun main() {
        val design = SyncLogDesign(this)
        setContentDesign(design)

        val logFile = File(getExternalFilesDir(null), "sync_log.txt")

        suspend fun loadLogs() {
            val content = withContext(Dispatchers.IO) {
                if (logFile.exists()) {
                    try {
                        logFile.readText()
                    } catch (e: Exception) {
                        "Failed to read log file: ${e.message}"
                    }
                } else {
                    SyncLog.getFormatted()
                }
            }
            design.setLogContent(logFile.absolutePath, content)
        }

        loadLogs()

        while (isActive) {
            select<Unit> {
                events.onReceive {
                }
                design.requests.onReceive {
                    when (it) {
                        SyncLogDesign.Request.Refresh -> loadLogs()
                        SyncLogDesign.Request.Clear -> {
                            withContext(Dispatchers.IO) {
                                SyncLog.clear()
                                if (logFile.exists()) {
                                    runCatching { logFile.writeText("") }
                                }
                            }
                            loadLogs()
                            design.showToast(DesignR.string.sync_log_cleared, ToastDuration.Short)
                        }
                        SyncLogDesign.Request.Copy -> {
                            val clipboard = getSystemService(Context.CLIPBOARD_SERVICE) as ClipboardManager
                            clipboard.setPrimaryClip(
                                ClipData.newPlainText("sync_log", design.currentLogText())
                            )
                            design.showToast(DesignR.string.sync_log_copied, ToastDuration.Short)
                        }
                    }
                }
            }
        }
    }
}
