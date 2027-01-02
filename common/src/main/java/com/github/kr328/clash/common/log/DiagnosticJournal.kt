package com.github.kr328.clash.common.log

import java.io.File
import java.io.RandomAccessFile
import java.nio.charset.StandardCharsets
import java.util.concurrent.ArrayBlockingQueue
import java.util.concurrent.ThreadPoolExecutor
import java.util.concurrent.TimeUnit

/** Private, bounded app-event journal. Never accepts arbitrary strings or request payloads. */
object DiagnosticJournal {
    enum class Source { APP, ACCOUNT, SUBSCRIPTION, PROFILE, PROXY, TUN, NETWORK, ROOT, UPDATE, CRASH, CORE }
    enum class Level { INFO, WARNING, ERROR }
    enum class Event {
        PROCESS_STARTED, SIGN_IN_STARTED, SIGN_IN_SUCCEEDED, SIGN_IN_FAILED, SIGN_OUT,
        PANEL_EVENT, SUBSCRIPTION_REQUEST, SUBSCRIPTION_UPDATED, SUBSCRIPTION_FAILED,
        PROFILE_IMPORT, PROFILE_UPDATE, PROFILE_DELETE, PROFILE_ACTIVATED, PROFILE_FAILED,
        START_REQUEST, STOP_REQUEST, SERVICE_READY, SERVICE_STOPPED, SERVICE_FAILED,
        VPN_PERMISSION_REQUIRED, NETWORK_PATH_CHANGED, DNS_CHANGED,
        NETWORK_PATH_TYPE, NETWORK_PATH_LOST, NETWORK_PATH_RESTORED, NETWORK_VALIDATION_CHANGED, NETWORK_BLOCKED_CHANGED,
        ROOT_REQUEST, ROOT_APPLY, ROOT_CLEANUP,
        UPDATE_CHECK, UPDATE_CHECK_RESULT, UPDATE_FAILED, UPDATE_INSTALL,
        CRASH_DETECTED, CAPTURE_STARTED, CAPTURE_STOPPED, CAPTURE_FAILED, QUEUE_OVERFLOW,
        UPDATE_PRIMARY_HTTP, UPDATE_LIST_HTTP, UPDATE_BACKUP_HTTP,
        UPDATE_CHECK_FAILED, UPDATE_DIALOG_FAILED, UPDATE_DIALOG_SHOWN,
        UPDATE_DOWNLOAD_FAILED, UPDATE_VERIFY_FAILED, UPDATE_INSTALL_FAILED,
        UPDATE_INSTALLED_BUILD, UPDATE_TARGET_BUILD, UPDATE_DECISION, UPDATE_PATH_RETRY, UPDATE_TRANSPORT_FAILURE,
        TUN_STAGE,
        PROFILE_LOAD_SUPERSEDED,
        NETWORK_OBSERVE_REGISTRATION, NETWORK_PATH_OBSERVED, NETWORK_PATH_VALIDATION_STATE, NETWORK_PATH_BLOCKED_STATE,
        PURPOSE_ROUTE_STAGE, ACCOUNT_WEBVIEW_STATUS, PROFILE_SELECTION_STALE
    }
    private fun validDetail(event: Event, value: Int): Boolean = when (event) {
        Event.UPDATE_INSTALLED_BUILD, Event.UPDATE_TARGET_BUILD -> value in 1..2_100_000_000
        Event.PROFILE_FAILED -> value in 0..999 || ProfileLoadFailure.fromDetail(value) != null
        Event.TUN_STAGE -> TunDiagnosticStage.fromCode(value) != null
        Event.PURPOSE_ROUTE_STAGE -> value in 1..11
        Event.ACCOUNT_WEBVIEW_STATUS -> value in 0..8
        Event.NETWORK_PATH_TYPE -> value in 0..3
        Event.NETWORK_OBSERVE_REGISTRATION, Event.NETWORK_PATH_OBSERVED -> value in 0..1
        Event.NETWORK_PATH_VALIDATION_STATE, Event.NETWORK_PATH_BLOCKED_STATE ->
            value in 0..32 && value % 10 in 0..2
        Event.NETWORK_PATH_LOST -> false
        Event.NETWORK_VALIDATION_CHANGED, Event.NETWORK_BLOCKED_CHANGED ->
            value in 0..31 && value % 10 in 0..1
        else -> value in 0..999
    }
    private val releaseTagPattern = Regex("""v[1-9]\d{0,8}(?:\.(?:0|[1-9]\d{0,8})){2,3}""")
    data class Entry(val time: Long, val source: Source, val level: Level, val event: Event,
                     val detail: Int? = null, val releaseTag: String? = null) {
        fun line(): String = "$time|${source.name}|${level.name}|${event.name}|${detail ?: ""}" +
            (releaseTag?.takeIf { event == Event.UPDATE_TARGET_BUILD && source == Source.UPDATE && releaseTagPattern.matches(it) }
                ?.let { "|$it" } ?: "")
        companion object {
            fun parse(line: String): Entry? {
                val parts = line.split('|', limit = 6)
                if (parts.size !in 5..6) return null
                return runCatching {
                    val event = Event.valueOf(parts[3])
                    val detail = if (parts[4].isEmpty()) null else
                        (parts[4].toInt().takeIf { validDetail(event, it) } ?: return null)
                    val source = Source.valueOf(parts[1])
                    val level = Level.valueOf(parts[2])
                    if (event == Event.PROFILE_FAILED && ProfileLoadFailure.fromDetail(detail) != null &&
                        (source != Source.PROFILE || level != Level.ERROR)) return null
                    val tag = if (parts.size == 6) parts[5].takeIf {
                        event == Event.UPDATE_TARGET_BUILD && source == Source.UPDATE && releaseTagPattern.matches(it)
                    } ?: return null else null
                    Entry(parts[0].toLong().takeIf { it >= 0 } ?: return null, source,
                        level, event, detail, tag)
                }.getOrNull()
            }
        }
    }
    private const val MAX_BYTES = 128 * 1024L
    private val ioLock = Any()
    private val drops = java.util.concurrent.atomic.AtomicInteger()
    private val executor = ThreadPoolExecutor(1, 1, 0L, TimeUnit.MILLISECONDS,
        ArrayBlockingQueue(256), { r -> Thread(r, "diagnostics-io").apply { isDaemon = true } },
        { _, _ -> drops.incrementAndGet() })
    @Volatile private var directory: File? = null
    @Volatile private var process = "app"
    @Volatile private var buildCode: Int? = null
    fun init(filesDir: File, background: Boolean, versionCode: Int? = null) {
        directory = filesDir.resolve("app-diagnostics")
        process = if (background) "service" else "app"
        buildCode = versionCode
    }
    data class CrashDetail(val time: Long, val process: String, val versionCode: Int?, val summary: String, val source: Source = Source.CRASH)

    /** Crash reporting is best effort and never intercepts Android's normal crash path.
     * The structured marker and a bounded class/frame-only stack are written separately. */
    fun recordCrash(error: Throwable) {
        runCatching {
            val time = System.currentTimeMillis()
            val code = when (error) {
                is OutOfMemoryError -> 1
                is SecurityException -> 2
                is java.io.IOException -> 3
                is IllegalStateException -> 4
                is NullPointerException -> 5
                else -> 0
            }
            val entry = Entry(time, Source.CRASH, Level.ERROR, Event.CRASH_DETECTED, code)
            locked { dir ->
                if (time <= clearedAt(dir)) return@locked
                val temporary = dir.resolve("$process.crash.tmp")
                temporary.writeText(entry.line() + "\n", StandardCharsets.UTF_8)
                if (!temporary.renameTo(dir.resolve("$process.crash"))) temporary.delete()
                // The fixed marker survives even if the bounded stack capture fails.
                writeExceptionDetail(dir, "crash", entry.time, error)
            }
        }
    }

    private fun writeExceptionDetail(dir: File, kind: String, time: Long, error: Throwable) {
        val detail = File.createTempFile("$process.$kind-", ".tmp", dir)
        try {
            detail.writeText("$time|${buildCode ?: -1}\n" + CrashSummary.format(error), StandardCharsets.UTF_8)
            detail.renameTo(dir.resolve("$process.$kind-detail"))
        } finally { detail.delete() }
    }

    /** Retain one nonfatal update exception per process without replacing the crash record. */
    fun recordUpdateException(error: Throwable, event: Event = Event.UPDATE_FAILED) {
        // Retain existing generic event for compatibility, but allow only fixed update-failure stages.
        val stage = if (event in setOf(Event.UPDATE_CHECK_FAILED, Event.UPDATE_DIALOG_FAILED,
                Event.UPDATE_DOWNLOAD_FAILED, Event.UPDATE_VERIFY_FAILED, Event.UPDATE_INSTALL_FAILED)) event
            else Event.UPDATE_FAILED
        record(Source.UPDATE, stage, Level.WARNING)
        runCatching {
            val time = System.currentTimeMillis()
            locked { dir ->
                if (time > clearedAt(dir)) writeExceptionDetail(dir, "update", time, error)
            }
        }
    }

    /** Capture only class/frame information for genuine service or profile failures. */
    fun recordServiceException(source: Source, error: Throwable, profileFailure: ProfileLoadFailure? = null) {
        val kind = when (source) {
            Source.TUN -> "tun"
            Source.PROXY -> "proxy"
            Source.PROFILE -> "profile"
            else -> return
        }
        record(source, if (source == Source.PROFILE) Event.PROFILE_FAILED else Event.SERVICE_FAILED, Level.ERROR,
            profileFailure?.takeIf { source == Source.PROFILE }?.detail)
        runCatching {
            val time = System.currentTimeMillis()
            locked { dir ->
                if (time > clearedAt(dir)) writeExceptionDetail(dir, kind, time, error)
            }
        }
    }

    fun record(source: Source, event: Event, level: Level = Level.INFO, detail: Int? = null) {
        enqueue(Entry(System.currentTimeMillis(), source, level, event, detail?.takeIf { validDetail(event, it) }))
    }

    fun recordReleaseTarget(tag: String, build: Int?) {
        enqueue(Entry(System.currentTimeMillis(), Source.UPDATE, Level.INFO, Event.UPDATE_TARGET_BUILD,
            build?.takeIf { validDetail(Event.UPDATE_TARGET_BUILD, it) },
            tag.takeIf(releaseTagPattern::matches)))
    }

    private fun enqueue(entry: Entry) {
        if (directory == null) return
        executor.execute {
            runCatching {
                locked { dir ->
                    if (entry.time <= clearedAt(dir)) return@locked
                    val count = drops.getAndSet(0)
                    if (count > 0) append(dir, Entry(entry.time, Source.APP, Level.WARNING, Event.QUEUE_OVERFLOW, count.coerceAtMost(999)))
                    append(dir, entry)
                }
            }
        }
    }
    private fun <T> locked(block: (File) -> T): T? = synchronized(ioLock) {
        val dir = directory ?: return@synchronized null
        if (!dir.isDirectory && !dir.mkdirs() && !dir.isDirectory) return@synchronized null
        RandomAccessFile(dir.resolve("journal.lock"), "rw").use { lock ->
            lock.channel.lock().use { block(dir) }
        }
    }
    private fun files(dir: File): List<File> = listOf("app", "service").flatMap {
        listOf(dir.resolve("$it.old"), dir.resolve("$it.current"), dir.resolve("$it.crash"))
    }
    private val detailSources = listOf("crash" to Source.CRASH, "update" to Source.UPDATE,
        "tun" to Source.TUN, "proxy" to Source.PROXY, "profile" to Source.PROFILE)

    private fun detailFiles(dir: File): List<File> = listOf("app", "service").flatMap { owner ->
        detailSources.map { (kind, _) -> dir.resolve("$owner.$kind-detail") }
    }

    private fun clearedAt(dir: File): Long =
        dir.resolve("cleared-at").takeIf(File::isFile)?.readText()?.trim()?.toLongOrNull() ?: -1L

    /** Clear only files owned by this journal. The persisted cutoff rejects queued writes from either process. */
    fun clearRetained(): Boolean = runCatching {
        locked { dir ->
            val cutoff = maxOf(System.currentTimeMillis(), clearedAt(dir))
            val marker = dir.resolve("cleared-at")
            val temp = dir.resolve("cleared-at.tmp")
            temp.writeText(cutoff.toString())
            if (!temp.renameTo(marker)) throw java.io.IOException("Unable to reset journal cutoff")
            drops.set(0)
            val targets = files(dir) + detailFiles(dir) + listOf("app", "service").map { dir.resolve("$it.crash.tmp") }
            targets.map { !it.exists() || it.delete() }.all { it }
        } == true
    }.getOrDefault(false)

    private fun append(dir: File, entry: Entry) {
        val file = dir.resolve("$process.current")
        val bytes = (entry.line() + "\n").toByteArray(StandardCharsets.UTF_8)
        if (file.length() + bytes.size > MAX_BYTES) {
            val old = dir.resolve("$process.old")
            if (old.exists() && !old.delete()) return
            if (file.exists() && !file.renameTo(old)) return
        }
        file.appendBytes(bytes)
    }
    /** Cheap metadata only; read/parse records on a change. */
    fun stamp(): List<Pair<Long, Long>> = directory?.let { dir ->
        (files(dir) + detailFiles(dir) + dir.resolve("cleared-at"))
            .map { f -> f.lastModified() to f.length() }
    }.orEmpty()

    /** Read only our fixed private crash records, no system logcat. */
    fun crashDetails(): List<CrashDetail> = exceptionDetails().filter { it.source == Source.CRASH }

    fun exceptionDetails(): List<CrashDetail> = directory?.let { dir ->
        listOf("app", "service").flatMap { owner -> detailSources.map { (kind, source) -> Triple(owner, kind, source) } }
            .mapNotNull { (owner, kind, source) ->
            runCatching {
                val file = dir.resolve("$owner.$kind-detail")
                if (!file.isFile || file.length() !in 1..(64 * 1024L)) return@runCatching null
                val text = file.readText(Charsets.UTF_8)
                val header = text.substringBefore('\n').split('|', limit = 2)
                if (header.size != 2) return@runCatching null
                val time = header[0].toLongOrNull()?.takeIf { it >= 0 && it > clearedAt(dir) } ?: return@runCatching null
                val code = header[1].toIntOrNull()?.takeIf { it >= 0 }
                val summary = text.substringAfter('\n', "").lineSequence().filter { line ->
                    line.startsWith("Exception: ") || line.startsWith("Caused by: ") || line.startsWith("  at ")
                }.take(100).joinToString("\n") { LogPrivacy.redact(it) }
                if (summary.isBlank()) null else CrashDetail(time, owner, code, summary, source)
            }.getOrNull()
        }.sortedBy { it.time }
    }.orEmpty()
    fun snapshot(): List<Entry> = snapshotOrNull().orEmpty()

    fun snapshotOrNull(): List<Entry>? = readRetainedOrNull()?.takeLast(4096)

    /** Export is independent of the timeline window; the on-disk rotation remains bounded. */
    fun readRetainedOrNull(): List<Entry>? = runCatching {
        locked { dir ->
            val cutoff = clearedAt(dir)
            files(dir).filter(File::isFile).flatMap { file ->
                RandomAccessFile(file, "r").use { reader ->
                    val start = (reader.length() - MAX_BYTES).coerceAtLeast(0L)
                    reader.seek(start)
                    if (start > 0) reader.readLine()
                    val result = mutableListOf<Entry>()
                    while (true) {
                        val line = reader.readLine() ?: break
                        // Crash marker/abrupt shutdown can leave a partial final line.
                        // Only complete newline-terminated records enter the timeline.
                        val end = reader.filePointer
                        if (end > 0L) {
                            reader.seek(end - 1)
                            val complete = reader.read() == '\n'.code
                            reader.seek(end)
                            if (!complete) break
                        }
                        Entry.parse(line)?.takeIf { it.time > cutoff }?.let(result::add)
                    }
                    result
                }
            }.sortedBy { it.time }
        }
    }.getOrNull()
}
