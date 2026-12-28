package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.util.logsDir
import java.io.BufferedWriter
import java.io.File
import java.io.IOException

/** Managed capture segments rotate; legacy files remain untouched. */
class LogcatWriter(context: Context) : AutoCloseable {
    private val directory = context.logsDir
    private var sequence = 0
    private lateinit var active: File
    private var bytesWritten = 0L
    private lateinit var writer: BufferedWriter

    init {
        synchronized(ioLock) {
            writer = openSegment()
            current = this
        }
    }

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

    override fun close() = synchronized(ioLock) {
        try { writer.close() } finally { if (current === this) current = null }
    }

    fun appendMessage(message: LogMessage) = synchronized(ioLock) {
        if (message.time.time <= clearCutoff) return@synchronized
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

    fun flush() = synchronized(ioLock) { writer.flush() }

    companion object {
        private val ioLock = Any()
        private var current: LogcatWriter? = null
        @Volatile var clearCutoff = -1L
            private set

        /** Flush already-accepted records and pin managed captures under the rotation lock.
         * The legacy captures have no active writer; keep them as read-only references to
         * avoid making an unbounded second copy. A missing legacy file fails the report. */
        internal fun snapshotRetained(context: Context, snapshotDirectory: File): List<Pair<LogFile, File>> = synchronized(ioLock) {
            current?.writer?.flush()
            val directory = context.logsDir
            val files = if (!directory.exists()) emptyArray() else
                directory.listFiles() ?: throw IOException("Cannot list core captures")
            files.filter { it.isFile }.mapNotNull { source ->
                val parsed = LogFile.parseFromFileName(source.name) ?: return@mapNotNull null
                // No symlink/path traversal even on old externally-created fixtures.
                if (source.canonicalFile != directory.canonicalFile.resolve(source.name)) {
                    throw IOException("Unexpected core capture location")
                }
                val pinned = if (LogFile.isManaged(source.name)) {
                    source.copyTo(snapshotDirectory.resolve(source.name), overwrite = false)
                } else source
                parsed to pinned
            }.sortedWith(compareBy<Pair<LogFile, File>> { it.first.date.time }.thenBy { it.first.fileName })
        }

        /** Keep the live writer usable; delete only recognized capture files. */
        fun clearRetained(context: Context): Boolean = synchronized(ioLock) {
            runCatching {
                clearCutoff = maxOf(clearCutoff, System.currentTimeMillis())
                val live = current
                if (live != null) {
                    live.writer.close()
                    live.writer = live.active.bufferedWriter(Charsets.UTF_8)
                    live.bytesWritten = 0L
                }
                val directory = context.logsDir
                val files = if (!directory.exists()) emptyArray()
                    else directory.listFiles() ?: throw java.io.IOException("Cannot list core logs")
                files.filter { it.isFile && it != live?.active && LogFile.parseFromFileName(it.name) != null }
                    .map { it.delete() }.all { it }
            }.getOrDefault(false)
        }

        const val MAX_BYTES = 512 * 1024L
        const val MAX_FILES = 8
    }
}
