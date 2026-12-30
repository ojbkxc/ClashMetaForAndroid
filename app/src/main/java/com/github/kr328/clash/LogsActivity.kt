package com.github.kr328.clash

import android.content.Context
import android.content.Intent
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.setFileName
import com.github.kr328.clash.design.LogsDesign
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.util.logsDir
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext

class LogsActivity : BaseActivity<LogsDesign>() {

    override suspend fun main() {
        val design = LogsDesign(this)

        setContentDesign(design)

        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart -> {
                            val files = withContext(Dispatchers.IO) {
                                loadFiles()
                            }

                            design.patchLogs(files)
                        }
                        else -> Unit
                    }
                }
                design.requests.onReceive {
                    when (it) {
                        LogsDesign.Request.OpenDiagnostics -> startActivity(diagnostics())
                        LogsDesign.Request.DeleteAll -> {
                            if (LogcatService.busy) {
                                design.showToast(R.string.log_stop_before_delete, ToastDuration.Long)
                                return@onReceive
                            }
                            if (design.requestDeleteAll()) {
                                val deleted = withContext(Dispatchers.IO) { deleteAllLogs() }
                                if (!deleted) design.showToast(R.string.log_delete_failed, ToastDuration.Long)
                                events.trySend(Event.ActivityStart)
                            }
                        }
                        is LogsDesign.Request.OpenFile -> {
                            startActivity(LogcatActivity::class.intent.setFileName(it.file.fileName))
                        }
                    }
                }
            }
        }
    }

    private fun loadFiles(): List<LogFile> = savedLogs(this).sortedByDescending { it.date.time }.toList()

    companion object {
        private fun savedLogs(context: Context) = context.logsDir.listFiles().orEmpty().asSequence()
            .filter { it.isFile }.mapNotNull { LogFile.parseFromFileName(it.name) }

        private fun diagnostics() = LogcatActivity::class.intent.putExtra(LogcatActivity.EXTRA_DIAGNOSTICS, true)

        fun destination(context: Context): Intent =
            if (savedLogs(context).any()) LogsActivity::class.intent else diagnostics()
    }

    private fun deleteAllLogs(): Boolean = logsDir.deleteRecursively()
}