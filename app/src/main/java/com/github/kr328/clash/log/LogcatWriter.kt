package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.util.logsDir
import java.io.BufferedWriter
import java.io.File

/** Managed capture segments rotate; legacy files remain untouched. */
class LogcatWriter(context: Context) : AutoCloseable {
    private val directory = context.logsDir
    private var sequence = 0
    private lateinit var active: File
    private var bytesWritten = 0L
    private var writer = openSegment()

    private fun openSegment(): BufferedWriter {
        do {
            active = directory.resolve(LogFile.generateManaged(System.currentTimeMillis(), sequence++).fileName)
        } while (!active.createNewFile())
        bytesWritten = 0L
        try {
            pruneManaged()
            return active.bufferedWriter(Charsets.UTF_8)
        } catch (error: Exception) {
            active.delete()
            throw error
        }
    }

    private fun pruneManaged() {
        val previous = directory.listFiles().orEmpty().filter {
            it.isFile && it != active && LogFile.isManaged(it.name)
        }.sortedWith(compareByDescending<File> { it.lastModified() }.thenByDescending { it.name })
        // Active + seven previous bounded capture files. Never delete pre-journal history.
        previous.drop(MAX_FILES - 1).forEach { if (!it.delete()) throw java.io.IOException("Capture rotation failed") }
    }

    override fun close() {
        writer.close()
    }

    fun appendMessage(message: LogMessage) {
        // A record's own newline is escaped; do not write partially parseable lines.
        val line = "%d:%s:%s\n".format(message.time.time, message.level.name,
            message.message.replace("\r", "\\r").replace("\n", "\\n"))
        val bytes = line.toByteArray(Charsets.UTF_8).size
        if (bytesWritten > 0 && bytesWritten + bytes > MAX_BYTES) {
            writer.close()
            writer = openSegment()
        }
        writer.append(line)
        bytesWritten += bytes
    }

    fun flush() = writer.flush()

    companion object {
        const val MAX_BYTES = 512 * 1024L
        const val MAX_FILES = 8
    }
}
