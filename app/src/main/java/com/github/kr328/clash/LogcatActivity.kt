package com.github.kr328.clash

import android.content.ComponentName
import android.content.ClipData
import android.content.Intent
import android.content.Context
import android.content.ServiceConnection
import android.net.Uri
import android.os.IBinder
import android.widget.Toast
import androidx.activity.result.contract.ActivityResultContracts
import androidx.core.content.FileProvider
import com.github.kr328.clash.common.log.Log
import com.github.kr328.clash.common.log.DiagnosticJournal
import com.github.kr328.clash.log.DiagnosticNetworkSummary
import com.github.kr328.clash.log.CoreDiagnosticExport
import com.github.kr328.clash.log.DiagnosticReportFiles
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
import com.github.kr328.clash.log.LogcatWriter
import com.github.kr328.clash.remote.StatusClient
import com.github.kr328.clash.log.DiagnosticCapturePolicy
import kotlinx.coroutines.Job
import kotlinx.coroutines.launch
import com.github.kr328.clash.util.logsDir
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.isActive
import kotlinx.coroutines.currentCoroutineContext
import kotlinx.coroutines.ensureActive
import com.github.kr328.clash.v2board.SyncLog
import com.github.kr328.clash.common.log.LogPrivacy
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.suspendCancellableCoroutine
import kotlinx.coroutines.withTimeoutOrNull
import kotlinx.coroutines.selects.select
import kotlinx.coroutines.withContext
import java.io.OutputStreamWriter
import java.io.File
import java.io.IOException
import kotlin.coroutines.resume
import com.github.kr328.clash.design.R

class LogcatActivity : BaseActivity<LogcatDesign>() {
    private var conn: ServiceConnection? = null
    private var capture: LogcatService? = null
    private var captureJob: Job? = null
    private var attempted = false
    private var captureDeadline = 0L

    override suspend fun main() {
        if (intent.getBooleanExtra(EXTRA_DIAGNOSTICS, false)) return mainDiagnostic()
        val fileName = intent?.fileName

        if (fileName != null) {
            val file = LogFile.parseFromFileName(fileName) ?: return showInvalid()

            return mainLocalFile(file)
        }

        return mainDiagnostic()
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
                val crashes = DiagnosticJournal.exceptionDetails().map { detail ->
                    val summary = detail.summary.lineSequence().take(4).joinToString("\n")
                    LogMessage(LogMessage.Level.Error,
                        "[${detail.source.name}] ${detail.process} build=${detail.versionCode ?: "?"}\n$summary", Date(detail.time))
                }
                stamp = nextStamp
                (appEvents + coreEvents + crashes).sortedBy { it.time.time }.takeLast(4096)
            }
            if (updated != null) {
                latest = updated
                design.patchMessages(latest, -1, -1)
            }
        }

        refresh()
        if (activityStarted) ensureCapture(design)
        while (isActive) {
            select<Unit> {
                events.onReceive {
                    when (it) {
                        Event.ActivityStart, Event.ClashStart -> {
                            attempted = false
                            ensureCapture(design)
                            refresh()
                        }
                        Event.ClashStop -> {
                            releaseCapture()
                            design.setCaptureStatus(LogcatDesign.CaptureStatus.NotReady)
                            refresh()
                        }
                        else -> Unit
                    }
                }
                if (activityStarted) ticker.onReceive {
                    capture?.let { service ->
                        if (service.captureEnded || (!service.captureActive && android.os.SystemClock.elapsedRealtime() >= captureDeadline)) {
                            releaseCapture()
                            attempted = true
                            design.setCaptureStatus(LogcatDesign.CaptureStatus.Unavailable)
                        } else design.setCaptureStatus(if (service.captureActive)
                            LogcatDesign.CaptureStatus.Live else LogcatDesign.CaptureStatus.Connecting)
                    }
                    if (capture == null && !attempted) ensureCapture(design)
                    refresh()
                }
                design.requests.onReceive {
                    when (it) {
                        LogcatDesign.Request.Close -> finish()
                        LogcatDesign.Request.SyncDetails -> startActivity(SyncLogActivity::class.intent)
                        LogcatDesign.Request.ClearAll -> {
                            val cleared = withContext(Dispatchers.IO) {
                                val native = StatusClient(this@LogcatActivity).clearNetworkDiagnostics()
                                val app = DiagnosticJournal.clearRetained()
                                val core = LogcatWriter.clearRetained(this@LogcatActivity)
                                val sync = runCatching { SyncLog.clearAsync().get() }.isSuccess
                                val reports = DiagnosticReportFiles.clear(cacheDir)
                                native && app && core && sync && reports
                            }
                            stamp = null
                            design.resetAfterClear()
                            refresh()
                            design.showToast(if (cleared) R.string.sync_log_cleared else R.string.log_clear_failed,
                                ToastDuration.Short)
                        }
                        LogcatDesign.Request.Export, LogcatDesign.Request.ShareReport -> {
                            val share = it == LogcatDesign.Request.ShareReport
                            try {
                                // Freeze the report before leaving this page for the file picker/chooser.
                                // No new capture or proxy operation is initiated here.
                                val report = prepareDiagnosticReport()
                                try {
                                    if (share) {
                                        val file = withContext(Dispatchers.IO) {
                                            DiagnosticReportFiles.publishForShare(cacheDir, report)
                                        }
                                        val uri = FileProvider.getUriForFile(this@LogcatActivity,
                                            "$packageName.diagnostics.fileprovider", file)
                                        val send = Intent(Intent.ACTION_SEND).apply {
                                            type = "text/plain"
                                            putExtra(Intent.EXTRA_STREAM, uri)
                                            clipData = ClipData.newUri(contentResolver, "diagnostics", uri)
                                            addFlags(Intent.FLAG_GRANT_READ_URI_PERMISSION)
                                        }
                                        startActivity(Intent.createChooser(send, getString(R.string.diag_share_file)))
                                    } else {
                                        val output = startActivityForResult(ActivityResultContracts.CreateDocument("text/plain"), report.file.name)
                                        if (output != null) {
                                            withContext(Dispatchers.IO) {
                                                DiagnosticReportFiles.ensureCurrent(report)
                                                val ctx = currentCoroutineContext()
                                                contentResolver.openOutputStream(output, "wt")?.use { dest ->
                                                    report.file.inputStream().use { input ->
                                                        val buffer = ByteArray(32 * 1024)
                                                        while (true) {
                                                            ctx.ensureActive()
                                                            val size = input.read(buffer)
                                                            if (size < 0) break
                                                            dest.write(buffer, 0, size)
                                                        }
                                                        dest.flush()
                                                    }
                                                } ?: throw IOException("Cannot open export output")
                                                // Clear in another diagnostic activity cannot make us report an old copy as successful.
                                                DiagnosticReportFiles.ensureCurrent(report)
                                            }
                                            design.showToast(R.string.file_exported, ToastDuration.Short)
                                        }
                                    }
                                } finally {
                                    withContext(kotlinx.coroutines.NonCancellable + Dispatchers.IO) { report.close() }
                                }
                            } catch (cancelled: CancellationException) {
                                throw cancelled
                            } catch (_: Exception) {
                                design.showToast(R.string.diag_export_failed, ToastDuration.Long)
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
                    if (LogcatService.busy) {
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

    private fun ensureCapture(design: LogcatDesign) {
        if (!DiagnosticCapturePolicy.canAttempt(activityStarted, attempted, capture != null,
                captureJob?.isActive == true)) return
        attempted = true
        captureJob = launch {
            // Read actual service readiness rather than the VPN setting or a
            // guessed startup flag. Do not start the proxy/VPN from this page.
            val ready = withContext(Dispatchers.IO) { StatusClient(this@LogcatActivity).currentStatus() != null }
            if (!activityStarted) return@launch
            if (!ready) {
                design.setCaptureStatus(LogcatDesign.CaptureStatus.NotReady)
                return@launch
            }
            design.setCaptureStatus(LogcatDesign.CaptureStatus.Connecting)
            val service = withTimeoutOrNull(5000L) { bindLogcatService() }
            if (!activityStarted || service == null || service.captureEnded) {
                releaseBinding()
                if (activityStarted) design.setCaptureStatus(LogcatDesign.CaptureStatus.Unavailable)
                return@launch
            }
            capture = service
            captureDeadline = android.os.SystemClock.elapsedRealtime() + 8000L
            design.setCaptureStatus(if (service.captureActive)
                LogcatDesign.CaptureStatus.Live else LogcatDesign.CaptureStatus.Connecting)
        }
    }

    private fun releaseBinding() {
        conn?.let { runCatching { unbindService(it) } }
        conn = null
        capture = null
        captureDeadline = 0L
    }

    private fun releaseCapture() {
        captureJob?.cancel()
        captureJob = null
        releaseBinding()
    }

    override fun onStop() {
        releaseCapture()
        attempted = false
        super.onStop()
    }

    override fun onDestroy() {
        releaseCapture()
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

    /** Export is intentionally independent of the paused/filtered/recent UI timeline. */
    private suspend fun prepareDiagnosticReport(): DiagnosticReportFiles.Prepared {
        // Register the private directory before writing so callers can always dispose it, including on cancellation.
        val report = DiagnosticReportFiles.prepare(cacheDir, BuildConfig.VERSION_CODE)
        try {
            writeAllRetainedDiagnostics(report.file, report.directory)
            DiagnosticReportFiles.ensureCurrent(report)
            return report
        } catch (error: Throwable) {
            withContext(kotlinx.coroutines.NonCancellable + Dispatchers.IO) { report.close() }
            throw error
        }
    }

    private suspend fun writeAllRetainedDiagnostics(output: File, directory: File) = withModelProgressBar {
        configure { isIndeterminate = true }
        withContext(Dispatchers.IO) {
            val startedAt = Date()
            val journal = DiagnosticJournal.readRetainedOrNull()
                ?: throw IOException("Cannot read retained app diagnostics")
            val core = LogcatWriter.snapshotRetained(this@LogcatActivity, directory)
            val coverage = CoreDiagnosticExport.coverage(core)
            // SyncLog reads behind its queued writes. The UI's 100-entry memory window is not used.
            val sync = SyncLog.readAsync().get()
            val crashes = DiagnosticJournal.exceptionDetails()
            val coroutine = currentCoroutineContext()
            val orderedCore = CoreDiagnosticExport.orderedOrNull(core) { coroutine.ensureActive() }
            val networkSummary = DiagnosticNetworkSummary(journal)
            orderedCore?.forEach { record ->
                coroutine.ensureActive()
                networkSummary.observeCore(record.message.message, record.message.time.time, record.capture)
            }
            LogcatFilter(OutputStreamWriter(output.outputStream(), Charsets.UTF_8), this@LogcatActivity, includeDate = true).use { out ->
                out.writeHeader(startedAt)
                out.appendLine("# Format: UTF-8 TXT · share or attach this complete file rather than pasting text.")
                out.appendLine("# Sources are retained snapshots read during export, not a single simultaneous network measurement.")
                out.appendLine("# No network actions requested during export; queued/rotated/cleared records may be absent.")
                out.appendLine("# All retained application diagnostics (rotated/cleared records cannot be recovered)")
                out.appendLine("# App ${BuildConfig.VERSION_NAME} (${BuildConfig.VERSION_CODE}) · Android SDK ${android.os.Build.VERSION.SDK_INT}")
                out.appendLine(coverage.line())
                out.appendLine("# Core rotation: ${LogcatWriter.MAX_FILES} managed files, ${LogcatWriter.MAX_BYTES} bytes per file (older legacy files retained).")
                out.appendLine("# Only complete records are exported; an incomplete final fragment is omitted, and a footer confirms report generation completed.")
                out.appendLine("# Oversized legacy core records are replaced by a fixed omission marker, without exposing their contents.")
                networkSummary.journalLines().forEach { out.appendLine(it) }
                if (orderedCore != null) {
                    networkSummary.coreLines().forEach { out.appendLine(it) }
                    out.appendLine("# Core summary precedes raw records; final completion marker confirms export reached the end.")
                } else {
                    out.appendLine("# Large retained history: streaming by capture file, original timestamps preserved; core summary follows raw records.")
                }
                out.appendLine("# Crash and handled exceptions (class and stack frames only): ${crashes.size}")
                for (detail in crashes) {
                    coroutine.ensureActive()
                    out.appendLine("# [${detail.source.name}] ${Date(detail.time)} process=${detail.process} build=${detail.versionCode ?: "?"}")
                    out.appendLine(detail.summary)
                }
                out.appendLine("# Application events: ${journal.size}")
                for (entry in journal) {
                    coroutine.ensureActive()
                    val level = when (entry.level) {
                        DiagnosticJournal.Level.INFO -> LogMessage.Level.Info
                        DiagnosticJournal.Level.WARNING -> LogMessage.Level.Warning
                        DiagnosticJournal.Level.ERROR -> LogMessage.Level.Error
                    }
                    out.writeMessage(LogMessage(level, DiagnosticEventText.describe(entry), Date(entry.time)))
                }
                out.appendLine("# Core capture files: ${core.size}")
                if (orderedCore != null) {
                    out.appendLine("# Core records: ${orderedCore.size} (ordered by original timestamp, capture file on each row)")
                    orderedCore.forEach { record ->
                        coroutine.ensureActive()
                        out.writeMessage(record.message.copy(message = "[CORE] [${record.capture}] ${record.message.message}"))
                    }
                } else {
                    for ((parsed, file) in core) {
                        coroutine.ensureActive()
                        out.appendLine("# [CORE] ${parsed.fileName}")
                        LogcatReader(file).use { reader ->
                            reader.forEachRetainedMessage(checkActive = { coroutine.ensureActive() }) { message ->
                                coroutine.ensureActive()
                                networkSummary.observeCore(message.message, message.time.time, parsed.fileName)
                                out.writeMessage(message.copy(message = "[CORE] ${message.message}"))
                            }
                        }
                    }
                    networkSummary.coreLines().forEach { out.appendLine(it) }
                }
                out.appendLine("# Subscription sync details")
                sync.lineSequence().forEach { line ->
                    coroutine.ensureActive()
                    if (line.isNotBlank()) out.appendLine(LogPrivacy.redact(line))
                }
                out.appendLine("# End of retained application diagnostics")
            }
        }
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