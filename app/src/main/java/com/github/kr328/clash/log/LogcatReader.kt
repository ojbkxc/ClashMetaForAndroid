package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.util.logsDir
import java.io.BufferedReader
import java.io.FileReader
import java.io.RandomAccessFile
import java.util.*

class LogcatReader(context: Context, file: LogFile) : AutoCloseable {
    private val path = context.logsDir.resolve(file.fileName)
    private val reader = BufferedReader(FileReader(path))

    override fun close() {
        reader.close()
    }

    fun readAll(): List<LogMessage> = parse(reader.lineSequence())

    /** Unified timeline reads a bounded recent core window, not an entire history file. */
    fun readTail(maxBytes: Int = 128 * 1024): List<LogMessage> = RandomAccessFile(path, "r").use { file ->
        val start = (file.length() - maxBytes).coerceAtLeast(0L)
        file.seek(start)
        val bytes = ByteArray((file.length() - start).coerceAtMost(maxBytes.toLong()).coerceAtLeast(0L).toInt())
        file.readFully(bytes)
        val text = bytes.toString(Charsets.UTF_8)
        val complete = if (text.endsWith('\n')) text else text.substringBeforeLast('\n', "")
        parse((if (start > 0) complete.substringAfter('\n', "") else complete).lineSequence()).takeLast(1024)
    }

    private fun parse(lines: Sequence<String>): List<LogMessage> {
        var lastTime = Date(0)
        return lines
            .map { it.trim() }
            .filter { it.isNotBlank() && !it.startsWith("#") }
            .map { it.split(":", limit = 3) }
            .map {
                val time = it[0].toLongOrNull()?.let { Date(it) } ?: lastTime
                val logMessage = if (it.size == 3 && it[0].toLongOrNull() != null) {
                    LogMessage(
                        time = time,
                        level = runCatching { LogMessage.Level.valueOf(it[1]) }.getOrDefault(LogMessage.Level.Warning),
                        message = LogPrivacy.redact(it[2])
                    )
                } else {
                    LogMessage(
                        time = time,
                        level = LogMessage.Level.Warning, // or any default level
                        message = LogPrivacy.redact(it.joinToString(":"))
                    )
                }
                lastTime = time
                logMessage
            }
            .toList()
    }
}