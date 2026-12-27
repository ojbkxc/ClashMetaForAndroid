package com.github.kr328.clash

import android.content.ClipData
import android.content.ClipboardManager
import android.content.Context
import com.github.kr328.clash.design.SyncLogDesign
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.delay
import kotlinx.coroutines.CancellationException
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
                val text = try {
                    SyncLog.readAsync().get()
                } catch (cancelled: CancellationException) {
                    throw cancelled
                } catch (_: Exception) {
                    SyncLog.getFormatted()
                }
                text to text.lineSequence().count { it.isNotBlank() }
            }
            visibleLineCount = lines
            design.setLogContent(content)
        }

        val changes = Channel<Unit>(Channel.CONFLATED)
        val listener: () -> Unit = { changes.trySend(Unit); Unit }
        // Register before the first read to avoid a missed write between snapshot and registration.
        SyncLog.addListener(listener)
        try {
            loadLogs()
            while (isActive) {
                select<Unit> {
                    events.onReceive {
                        if (it == Event.ActivityStart) {
                            changes.tryReceive()
                            loadLogs()
                        }
                    }
                    if (activityStarted) changes.onReceive {
                        // Coalesce a login/sync burst; a write during the queued read
                        // signals another pass, rather than silently losing updates.
                        delay(150L)
                        changes.tryReceive()
                        if (activityStarted) loadLogs()
                    }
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
        } finally {
            SyncLog.removeListener(listener)
            changes.close()
        }
    }
}
