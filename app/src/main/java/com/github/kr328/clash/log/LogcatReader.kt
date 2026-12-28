package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.util.logsDir
import java.io.BufferedReader
import java.io.FileReader
import java.io.File
import java.io.RandomAccessFile
import java.util.*

class LogcatReader(private val path: File) : AutoCloseable {
    constructor(context: Context, file: LogFile) : this(context.logsDir.resolve(file.fileName))
    private val reader = BufferedReader(FileReader(path))

    override fun close() {
        reader.close()
    }

    fun readAll(): List<LogMessage> = parse(reader.lineSequence()).toList()

    /** Unified timeline reads a bounded recent core window, not an entire history file. */
    fun readTail(maxBytes: Int = 128 * 1024): List<LogMessage> = RandomAccessFile(path, "r").use { file ->
        val start = (file.length() - maxBytes).coerceAtLeast(0L)
        file.seek(start)
        val bytes = ByteArray((file.length() - start).coerceAtMost(maxBytes.toLong()).coerceAtLeast(0L).toInt())
        file.readFully(bytes)
        val text = bytes.toString(Charsets.UTF_8)
        val complete = if (text.endsWith('\n')) text else text.substringBeforeLast('\n', "")
        parse((if (start > 0) complete.substringAfter('\n', "") else complete).lineSequence()).toList().takeLast(1024)
    }

    /** Stream every complete, persisted record in this file, up to its size at open. */
    fun forEachRetainedMessage(maxBytes: Long = Long.MAX_VALUE, consume: (LogMessage) -> Unit): Long = RandomAccessFile(path, "r").use { file ->
        val end = file.length()
        if (end > maxBytes) throw CoreExportSizeLimitException()
        val lines = sequence {
            while (file.filePointer < end) {
                val raw = file.readLine() ?: break
                val next = file.filePointer
                if (next > end) break
                file.seek(next - 1)
                val complete = file.read() == '\n'.code
                file.seek(next)
                if (!complete) break
                yield(raw.toByteArray(Charsets.ISO_8859_1).toString(Charsets.UTF_8))
            }
        }
        parse(lines, markUnframed = true).forEach(consume)
        end
    }

    private fun parse(lines: Sequence<String>, markUnframed: Boolean = false): Sequence<LogMessage> {
        var lastTime = Date(0)
        return lines
            .map { it.trim() }
            .filter { it.isNotBlank() && !it.startsWith("#") }
            .map { it.split(":", limit = 3) }
            .map {
                val timestamp = it[0].toLongOrNull()?.takeIf { it >= 0 }
                val framed = it.size == 3 && timestamp != null
                val time = if (framed) Date(requireNotNull(timestamp)) else if (markUnframed) Date(0) else timestamp?.let { Date(it) } ?: lastTime
                val logMessage = if (framed) {
                    LogMessage(
                        time = time,
                        level = runCatching { LogMessage.Level.valueOf(it[1]) }.getOrDefault(LogMessage.Level.Warning),
                        message = LogPrivacy.redact(it[2])
                    )
                } else {
                    LogMessage(
                        time = time,
                        level = LogMessage.Level.Warning, // or any default level
                        message = LogPrivacy.redact((if (markUnframed) "[UNFRAMED: time unknown] " else "") + it.joinToString(":"))
                    )
                }
                if (framed || !markUnframed) lastTime = time
                logMessage
            }
    }
}