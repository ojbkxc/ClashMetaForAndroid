package com.github.kr328.clash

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
                        LogsDesign.Request.OpenDiagnostics -> startActivity(
                            LogcatActivity::class.intent.putExtra(LogcatActivity.EXTRA_DIAGNOSTICS, true)
                        )
                        LogsDesign.Request.StartLogcat -> {
                            startActivity(LogcatActivity::class.intent)

                        }
                        LogsDesign.Request.DeleteAll -> {
                            if (LogcatService.running) {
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

    private fun loadFiles(): List<LogFile> {
        val list = cacheDir.resolve("logs").listFiles()?.filter { it.isFile } ?: emptyList()

        return list.mapNotNull { LogFile.parseFromFileName(it.name) }.sortedByDescending { it.date.time }
    }

    private fun deleteAllLogs(): Boolean = logsDir.deleteRecursively()
}