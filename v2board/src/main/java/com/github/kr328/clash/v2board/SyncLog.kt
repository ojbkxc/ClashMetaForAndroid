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

    private val entries = CopyOnWriteArrayList<Entry>()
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
        entries.add(entry)
        while (entries.size > MAX_ENTRIES) {
            runCatching { entries.removeAt(0) }
        }
        ioExecutor.execute {
            appendToFile(entry)
        }
        listeners.forEach { it() }
    }

    fun getAll(): List<Entry> = entries.toList()

    fun getFormatted(): String {
        if (entries.isEmpty()) return ""
        val formatter = SimpleDateFormat("HH:mm:ss", Locale.getDefault())
        return entries.joinToString("\n") { entry ->
            "[${formatter.format(Date(entry.time))}] ${entry.message}"
        }
    }

    fun clear() {
        entries.clear()
        ioExecutor.execute {
            runCatching {
                val file = logFile ?: return@execute
                if (file.exists()) {
                    file.writeText("")
                }
            }
        }
        listeners.forEach { it() }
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
            val dateFormat = SimpleDateFormat("yyyy-MM-dd HH:mm:ss", Locale.getDefault())
            val line = "[${dateFormat.format(Date(entry.time))}] ${entry.message}\n"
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
