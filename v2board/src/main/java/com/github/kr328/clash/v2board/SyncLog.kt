package com.github.kr328.clash.v2board

import android.content.Context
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
    private const val MAX_ENTRIES = 100
    private const val MAX_LOG_FILE_BYTES = 256L * 1024L
    private const val KEEP_LOG_FILE_BYTES = 128 * 1024

    @Volatile
    private var logFile: File? = null

    fun init(context: Context) {
        logFile = File(context.getExternalFilesDir(null), "sync_log.txt")
    }

    fun add(message: String) {
        val entry = Entry(System.currentTimeMillis(), message)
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
        logFile?.takeIf { it.exists() }?.readText() ?: getFormatted()
    }

    fun clearAsync(): java.util.concurrent.Future<*> {
        val result = synchronized(entries) {
            entries.clear()
            ioExecutor.submit {
                logFile?.takeIf { it.exists() }?.writeText("")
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
                val bytes = file.readBytes()
                if (bytes.size > KEEP_LOG_FILE_BYTES) {
                    val start = bytes.size - KEEP_LOG_FILE_BYTES
                    val newlineIndex = (start until bytes.size).firstOrNull { bytes[it] == '\n'.code.toByte() }
                    val sliceStart = if (newlineIndex != null && newlineIndex + 1 < bytes.size) newlineIndex + 1 else start
                    file.writeBytes(bytes.copyOfRange(sliceStart, bytes.size))
                }
            }
        } catch (_: Exception) {}
    }
}
