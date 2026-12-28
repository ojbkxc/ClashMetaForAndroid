package com.github.kr328.clash.log

import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import java.io.File
import java.io.IOException
import java.io.RandomAccessFile

internal class CoreExportSizeLimitException : IOException("Chronological core export exceeds bounded memory window")

/** For normal managed capture rotation (8 x 512 KiB), order across file boundaries.
 * Older legacy history can be unbounded: signal streaming fallback, never discard it. */
internal object CoreDiagnosticExport {
    private const val MAX_BYTES = 8 * 1024 * 1024L
    // Protect against a huge number of tiny legacy lines even within byte limit.
    private const val MAX_RECORDS = 65536

    data class Record(val capture: String, val message: LogMessage)

    data class Coverage(val files: Int, val managed: Int, val bytes: Long, val incompleteTails: Int) {
        fun line() = "# Core retained coverage: files=$files managed=$managed bytes=$bytes incomplete_tail_files=$incompleteTails"
    }

    /** The snapshot's byte count includes framing and any incomplete final fragment;
     * only complete, newline-terminated records reach the parser. */
    fun coverage(files: List<Pair<LogFile, File>>): Coverage {
        var bytes = 0L
        var incomplete = 0
        for ((_, file) in files) {
            RandomAccessFile(file, "r").use { input ->
                val size = input.length()
                bytes += size
                if (size > 0) {
                    input.seek(size - 1)
                    if (input.read() != '\n'.code) incomplete++
                }
            }
        }
        return Coverage(files.size, files.count { LogFile.isManaged(it.first.fileName) }, bytes, incomplete)
    }

    fun orderedOrNull(
        files: List<Pair<LogFile, File>>,
        checkActive: () -> Unit = {},
    ): List<Record>? {
        var estimated = 0L
        for ((_, file) in files) {
            checkActive()
            val size = file.length()
            if (size > MAX_BYTES - estimated) return null
            estimated += size
        }
        var remaining = MAX_BYTES
        val records = ArrayList<Record>()
        return try {
            for ((parsed, file) in files) {
                checkActive()
                remaining -= LogcatReader(file).use { reader ->
                    reader.forEachRetainedMessage(remaining, checkActive) { message ->
                        checkActive()
                        if (records.size >= MAX_RECORDS) throw CoreExportSizeLimitException()
                        records.add(Record(parsed.fileName, message))
                    }
                }
            }
            // Stable ties preserve the original file/record order. Replay may
            // have older timestamps than records captured before it.
            records.sortBy { it.message.time.time }
            records
        } catch (_: CoreExportSizeLimitException) {
            null
        }
    }
}
