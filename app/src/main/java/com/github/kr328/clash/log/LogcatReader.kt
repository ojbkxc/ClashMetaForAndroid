package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.util.logsDir
import java.io.File
import java.io.RandomAccessFile
import java.io.IOException
import java.util.*

class LogcatReader(private val path: File) : AutoCloseable {
    constructor(context: Context, file: LogFile) : this(context.logsDir.resolve(file.fileName))
    // Each operation opens its own fixed-length snapshot; no extra reader
    // (and no unbounded readLine) is held while streaming legacy records.
    override fun close() = Unit

    fun readAll(): List<LogMessage> = buildList {
        forEachRetainedMessage { add(it) }
    }

    /** Unified timeline reads a bounded recent core window, not an entire history file. */
    fun readTail(maxBytes: Int = 128 * 1024): List<LogMessage> = RandomAccessFile(path, "r").use { file ->
        require(maxBytes >= 0)
        val end = file.length()
        val start = (end - maxBytes).coerceAtLeast(0L)
        // A byte window can begin exactly at a record boundary. Only discard
        // the first row when the previous byte proves it is a fragment.
        val startsOnBoundary = start == 0L || run {
            file.seek(start - 1)
            file.read() == '\n'.code
        }
        file.seek(start)
        val lines = completeLines(file, end, discardFirst = !startsOnBoundary)
        parse(lines, markUnframed = true).toList().takeLast(1024)
    }

    /** Stream every complete persisted record up to the file size at open.
     * A pathological legacy line is replaced with a fixed omission marker;
     * no raw prefix leaks and subsequent complete lines remain readable. */
    fun forEachRetainedMessage(
        maxBytes: Long = Long.MAX_VALUE,
        checkActive: () -> Unit = {},
        consume: (LogMessage) -> Unit,
    ): Long = RandomAccessFile(path, "r").use { file ->
        val end = file.length()
        if (end > maxBytes) throw CoreExportSizeLimitException()
        parse(completeLines(file, end, checkActive = checkActive), markUnframed = true).forEach(consume)
        end
    }

    private fun completeLines(
        file: RandomAccessFile,
        end: Long,
        discardFirst: Boolean = false,
        checkActive: () -> Unit = {},
    ): Sequence<String> = sequence {
        val chunk = ByteArray(8192)
        val line = ByteArray(MAX_RECORD_BYTES)
        var size = 0
        var oversized = false
        var skip = discardFirst
        while (file.filePointer < end) {
            checkActive()
            val count = file.read(chunk, 0, (end - file.filePointer).coerceAtMost(chunk.size.toLong()).toInt())
            if (count <= 0) throw IOException("Core capture changed while reading retained snapshot")
            for (index in 0 until count) {
                val byte = chunk[index]
                if (byte == '\n'.code.toByte()) {
                    if (!skip) {
                        if (oversized) yield(OVERSIZED_RECORD)
                        else {
                            // CRLF is normal framing. Embedded CR is not a
                            // separate record boundary; sanitize after decode.
                            val length = if (size > 0 && line[size - 1] == '\r'.code.toByte()) size - 1 else size
                            yield(String(line, 0, length, Charsets.UTF_8).replace("\r", "\\r"))
                        }
                    }
                    size = 0
                    oversized = false
                    skip = false
                } else if (!skip && !oversized) {
                    if (size == line.size) oversized = true
                    else line[size++] = byte
                }
            }
        }
        // Do not emit even an omission marker for a torn last fragment.
    }

    companion object {
        // Active capture accepts at most 16,384 UTF-16 code units plus a
        // small timestamp/level header. 4 bytes per unit is conservative;
        // retain every legitimate active record while bounding old files.
        private const val MAX_RECORD_BYTES = 16_384 * 4 + 256
        private const val OVERSIZED_RECORD = "[Oversized legacy core record omitted]"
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
                        message = CoreLogPrivacy.redact(it[2])
                    )
                } else {
                    LogMessage(
                        time = time,
                        level = LogMessage.Level.Warning, // or any default level
                        message = CoreLogPrivacy.redact((if (markUnframed) "[UNFRAMED: time unknown] " else "") + it.joinToString(":"))
                    )
                }
                if (framed || !markUnframed) lastTime = time
                logMessage
            }
    }
}