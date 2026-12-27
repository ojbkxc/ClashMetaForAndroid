package com.github.kr328.clash

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.net.Uri
import android.os.IBinder
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import com.github.kr328.clash.common.compat.startForegroundServiceCompat
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.log.DiagnosticJournal
import java.util.Date
import com.github.kr328.clash.common.util.fileName
import com.github.kr328.clash.common.util.intent
import com.github.kr328.clash.common.util.ticker
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.LogcatDesign
import com.github.kr328.clash.design.dialog.withModelProgressBar
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.design.ui.ToastDuration
import com.github.kr328.clash.design.util.showExceptionToast
import com.github.kr328.clash.log.LogcatFilter
import com.github.kr328.clash.log.DiagnosticEventText
import com.github.kr328.clash.log.LogcatReader
import com.github.kr328.clash.util.logsDir
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import java.io.OutputStreamWriter
import kotlin.coroutines.resume
import com.github.kr328.clash.design.R

class LogcatActivity : BaseActivity<LogcatDesign>() {
    private var conn: ServiceConnection? = null

    override suspend fun main() {
        if (intent.getBooleanExtra(EXTRA_DIAGNOSTICS, false)) return mainDiagnostic()
        val fileName = intent?.fileName

        if (fileName != null) {
            val file = LogFile.parseFromFileName(fileName) ?: return showInvalid()

            return mainLocalFile(file)
        }

        return mainStreaming()
    }

    private suspend fun mainDiagnostic() {
        val design = LogcatDesign(this, streaming = true, diagnostic = true)
        setContentDesign(design)
        val ticker = ticker(1000)
        var stamp: List<Any>? = null
        var latest = emptyList<LogMessage>()

        suspend fun refresh() {
            val updated = withContext(Dispatchers.IO) {
                val core = logsDir.listFiles().orEmpty().filter { it.isFile }
                    .mapNotNull { file -> LogFile.parseFromFileName(file.name)?.let { it to file } }
                    .sortedByDescending { it.first.date.time }.take(2)
                val nextStamp: List<Any> = DiagnosticJournal.stamp() + core.map { (parsed, file) ->
                    Triple(parsed.fileName, file.lastModified(), file.length())
                }
                if (stamp == nextStamp) return@withContext null
                val journal = DiagnosticJournal.snapshotOrNull() ?: return@withContext null
                val appEvents = journal.map { entry ->
                    val level = when (entry.level) {
                        DiagnosticJournal.Level.INFO -> LogMessage.Level.Info
                        DiagnosticJournal.Level.WARNING -> LogMessage.Level.Warning
                        DiagnosticJournal.Level.ERROR -> LogMessage.Level.Error
                    }
                    LogMessage(level, DiagnosticEventText.describe(entry), Date(entry.time))
                }
                val coreEvents = core.flatMap { (parsed, _) ->
                    runCatching { LogcatReader(this@LogcatActivity, parsed).use { it.readTail() } }.getOrDefault(emptyList())
                        .map { it.copy(message = "[CORE] ${it.message}") }
                }
                stamp = nextStamp
                (appEvents + coreEvents).sortedBy { it.time.time }.takeLast(4096)
            }
            if (updated != null) {
                latest = updated
                design.patchMessages(latest, -1, -1)
            }
        }

        refresh()
        while (isActive) {
            select<Unit> {
                events.onReceive { if (it == Event.ActivityStart) refresh() }
                if (activityStarted) ticker.onReceive { refresh() }
                design.requests.onReceive {
                    when (it) {
                        LogcatDesign.Request.Close -> finish()
                        LogcatDesign.Request.Export -> {
                            val snapshot = latest
                            val output = startActivityForResult(ActivityResultContracts.CreateDocument("text/plain"), "clash-diagnostics.txt")
                            if (output != null) {
                                try {
                                    withContext(Dispatchers.IO) {
                                        writeLogTo(snapshot, LogFile.generate(), output, includeDate = true)
                                    }
                                    design.showToast(R.string.file_exported, ToastDuration.Short)
                                } catch (cancelled: CancellationException) {
                                    throw cancelled
                                } catch (error: Exception) {
                                    design.showExceptionToast(error)
                                }
                            }
                        }
                        else -> Unit
                    }
                }
            }
        }
    }

    private suspend fun mainLocalFile(file: LogFile) {
        val messages = try {
            withContext(Dispatchers.IO) { LogcatReader(this@LogcatActivity, file).use { it.readAll() } }
        } catch (cancelled: CancellationException) {
            throw cancelled
        } catch (e: Exception) {
            Log.e("Fail to read log file ${file.fileName}: ${e.message}")
            return showInvalid()
        }

        val design = LogcatDesign(this, false)

        setContentDesign(design)

        design.patchMessages(messages, 0, messages.size)

        while (isActive) {
            when (design.requests.receive()) {
                LogcatDesign.Request.Delete -> {
                    if (LogcatService.running) {
                        design.showToast(R.string.log_stop_before_delete, ToastDuration.Long)
                        continue
                    }
                    val deleted = withContext(Dispatchers.IO) {
                        logsDir.resolve(file.fileName).delete()
                    }
                    if (deleted) finish() else design.showToast(R.string.log_delete_failed, ToastDuration.Long)
                }
                LogcatDesign.Request.Export -> {
                    val output = startActivityForResult(
                        ActivityResultContracts.CreateDocument("text/plain"),
                        file.fileName
                    )

                    if (output != null) {
                        try {
                            withContext(Dispatchers.IO) {
                                writeLogTo(messages, file, output)
                            }

                            design.showToast(R.string.file_exported, ToastDuration.Long)
                        } catch (e: Exception) {
                            design.showExceptionToast(e)
                        }
                    }
                }
                else -> Unit
            }
        }
    }

    private suspend fun mainStreaming() {
        val design = LogcatDesign(this, true)

        setContentDesign(design)

        val existingCapture = LogcatService.running
        val started = runCatching { startForegroundServiceCompat(LogcatService::class.intent) }.isSuccess
        if (!started) {
            design.showToast(R.string.log_capture_unavailable, ToastDuration.Long)
            finish()
            return
        }

        val logcat = withTimeoutOrNull(5000L) { bindLogcatService() }
        if (logcat == null) {
            if (!existingCapture) stopService(LogcatService::class.intent)
            design.showToast(R.string.log_capture_unavailable, ToastDuration.Long)
            finish()
            return
        }
        val ticker = ticker(500)
        var generation = -1L

        while (isActive) {
            select<Unit> {
                events.onReceive {

                }
                design.requests.onReceive {
                    when (it) {
                        LogcatDesign.Request.Close -> {
                            stopService(LogcatService::class.intent)
                            finish()
                        }
                        else -> Unit
                    }
                }
                if (activityStarted) {
                    ticker.onReceive {
                        if (!LogcatService.running || logcat.captureEnded) {
                            design.showToast(R.string.log_capture_unavailable, ToastDuration.Long)
                            finish()
                            return@onReceive
                        }
                        val snapshot = logcat.snapshot(generation) ?: return@onReceive

                        design.patchMessages(snapshot.messages, snapshot.removed, snapshot.appended)
                        generation = snapshot.generation

                    }
                }
            }
        }
    }

    override fun onDestroy() {
        conn?.let { runCatching { unbindService(it) } }
        conn = null

        super.onDestroy()
    }

    private suspend fun bindLogcatService(): LogcatService? =
        suspendCancellableCoroutine { ctx ->
            val connection = object : ServiceConnection {
                override fun onServiceConnected(name: ComponentName?, service: IBinder?) {
                    if (ctx.isActive) ctx.resume(service?.queryLocalInterface("") as? LogcatService)
                }
                override fun onServiceDisconnected(name: ComponentName?) {
                    if (ctx.isActive) ctx.resume(null)
                }
                override fun onBindingDied(name: ComponentName?) {
                    if (ctx.isActive) ctx.resume(null)
                }
                override fun onNullBinding(name: ComponentName?) {
                    if (ctx.isActive) ctx.resume(null)
                }
            }
            val bound = runCatching { bindService(LogcatService::class.intent, connection, Context.BIND_AUTO_CREATE) }.getOrDefault(false)
            if (!bound) ctx.resume(null) else conn = connection
            // onDestroy runs on the UI thread and releases the registered connection.
        }

    @Suppress("BlockingMethodInNonBlockingContext")
    private suspend fun writeLogTo(messages: List<LogMessage>, file: LogFile, uri: Uri, includeDate: Boolean = false) {
        LogcatFilter(OutputStreamWriter(contentResolver.openOutputStream(uri) ?: error("Cannot open export output")), this, includeDate).use {
            withContext(Dispatchers.Main) {
                withModelProgressBar {
                    configure {
                        isIndeterminate = true
                        max = messages.size
                    }

                    withContext(Dispatchers.IO) {
                        it.writeHeader(file.date)

                        messages.forEachIndexed { idx, msg ->
                            configure {
                                isIndeterminate = false
                                progress = idx
                            }

                            it.writeMessage(msg)
                        }
                    }
                }
            }
        }
    }

    private fun showInvalid() {
        Toast.makeText(this, R.string.invalid_log_file, Toast.LENGTH_LONG).show()
        finish()
    }
    companion object {
        const val EXTRA_DIAGNOSTICS = "com.github.kr328.clash.EXTRA_DIAGNOSTICS"
    }
}