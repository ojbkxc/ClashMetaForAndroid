package com.github.kr328.clash.v2board

import android.content.Context
import com.github.kr328.clash.common.log.LogPrivacy
import java.io.File
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale
import java.util.concurrent.CopyOnWriteArrayList
import java.util.concurrent.Executors

object SyncLog {
    data class Entry(val time: Long, val message: String)

    private val entries = java.util.ArrayDeque<Entry>()
    private val fileFormatter by lazy { SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.getDefault()) }
    private val listeners = CopyOnWriteArrayList<() -> Unit>()
    private val ioExecutor = Executors.newSingleThreadExecutor { r ->
        Thread(r, "sync-log-io").apply { isDaemon = true }
    }
    private val urlPattern = Regex("""(?i)https?://[^\s]+""")
    private val maskedHost = Regex("""https?://(?:[a-zA-Z0-9]?\*{3}\.)*[a-zA-Z0-9]?\*{3}""")
    private val emailPattern = Regex("""[\w.%+_-]{1,128}@[\w.-]+""")
    private val tokenPattern = Regex("""(?i)\b(token|auth_data|authorization)\s*[:=]\s*(?:bearer\s+)?[^\s,;]+""")
    private const val MAX_ENTRIES = 100
    private const val MAX_LOG_FILE_BYTES = 256L * 1024L
    private const val KEEP_LOG_FILE_BYTES = 128 * 1024

    @Volatile
    private var logFile: File? = null
    @Volatile private var legacyExternalLog: File? = null

    fun init(context: Context) {
        logFile = File(context.filesDir, "sync_log.txt")
        legacyExternalLog = context.getExternalFilesDir(null)?.resolve("sync_log.txt")
    }

    fun redact(message: String): String {
        val masked = urlPattern.replace(message) {
            if (maskedHost.matches(it.value)) it.value else maskUrl(it.value)
        }
        return LogPrivacy.redactSecrets(tokenPattern.replace(emailPattern.replace(masked, "***@***")) { "${it.groupValues[1]}=***" })
    }

    fun add(message: String) {
        val entry = Entry(System.currentTimeMillis(), redact(message.take(2048)))
        synchronized(entries) {
            if (entries.size == MAX_ENTRIES) entries.removeFirst()
            entries.addLast(entry)
            ioExecutor.execute { appendToFile(entry) }
        }
        listeners.forEach { it() }
    }

    fun getAll(): List<Entry> = synchronized(entries) { entries.toList() }

    fun getFormatted(): String {
        val snapshot = getAll()
        if (snapshot.isEmpty()) return ""
        val formatter = SimpleDateFormat("HH:mm:ss", Locale.getDefault())
        return snapshot.joinToString("\n") { entry ->
            "[${formatter.format(Date(entry.time))}] ${entry.message}"
        }
    }

    // Queue reads behind pending writes so refresh and clear cannot race append.
    fun readAsync(): java.util.concurrent.Future<String> = ioExecutor.submit<String> {
        val file = logFile?.takeIf { it.isFile } ?: return@submit getFormatted()
        java.io.RandomAccessFile(file, "r").use { input ->
            val start = (input.length() - MAX_LOG_FILE_BYTES).coerceAtLeast(0)
            input.seek(start)
            val bytes = ByteArray((input.length() - start).coerceIn(0L, MAX_LOG_FILE_BYTES).toInt())
            input.readFully(bytes)
            val text = bytes.toString(Charsets.UTF_8)
            redact(if (start == 0L) text else text.substringAfter('\n', ""))
        }
    }

    fun clearAsync(): java.util.concurrent.Future<*> {
        val result = synchronized(entries) {
            entries.clear()
            ioExecutor.submit {
                logFile?.takeIf { it.exists() }?.writeText("")
                legacyExternalLog?.takeIf { it.isFile }?.let {
                    if (!it.delete()) throw java.io.IOException("Cannot clear legacy sync log")
                }
            }
        }
        listeners.forEach { it() }
        return result
    }

    /**
     * 域名脱敏: https://cdn.lxseek.link → https://c***.l***.***
     */
    fun maskUrl(url: String): String {
        return try {
            val uri = java.net.URI(url)
            val host = uri.host ?: return "***"
            val parts = host.split(".")
            if (parts.size >= 2) {
                val masked = parts.joinToString(".") { part ->
                    if (part.length <= 2) "***" else "${part.first()}***"
                }
                "${uri.scheme}://$masked"
            } else {
                "${uri.scheme}://***"
            }
        } catch (_: Exception) {
            "***"
        }
    }

    fun addListener(listener: () -> Unit) {
        listeners.add(listener)
    }

    fun removeListener(listener: () -> Unit) {
        listeners.remove(listener)
    }

    private fun appendToFile(entry: Entry) {
        try {
            val file = logFile ?: return
            val line = "[${fileFormatter.format(Date(entry.time))}] ${entry.message}\n"
            file.appendText(line)
            if (file.length() > MAX_LOG_FILE_BYTES) {
                val bytes = ByteArray(KEEP_LOG_FILE_BYTES)
                java.io.RandomAccessFile(file, "r").use { input ->
                    input.seek(input.length() - bytes.size)
                    input.readFully(bytes)
                }
                val start = bytes.indexOf('\n'.code.toByte()) + 1
                file.outputStream().use { it.write(bytes, start, bytes.size - start) }
            }
        } catch (_: Exception) {}
    }
}
