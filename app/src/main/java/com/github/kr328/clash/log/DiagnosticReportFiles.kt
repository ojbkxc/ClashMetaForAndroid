package com.github.kr328.clash.log

import java.io.File
import java.io.IOException
import java.util.UUID

/** A report is staged outside the provider root until the full export succeeds.
 * No automatic pruning of published files: a chosen share target may still be reading one.
 * Explicit Clear logs deletes app-owned report copies; other apps' copies are not ours. */
internal object DiagnosticReportFiles {
    private const val STAGING = "diagnostic-staging"
    private const val SHARED = "diagnostic-exports"
    private val lock = Any()
    private var generation = 0L

    class Prepared internal constructor(val directory: File, val file: File, internal val generation: Long) : AutoCloseable {
        override fun close() { directory.deleteRecursively() }
    }

    fun prepare(cache: File, build: Int): Prepared = synchronized(lock) {
        val staging = cache.resolve(STAGING)
        if (!staging.isDirectory && !staging.mkdirs()) throw IOException("Cannot prepare diagnostics")
        val id = UUID.randomUUID().toString()
        val directory = staging.resolve(id)
        if (!directory.mkdir()) throw IOException("Cannot create diagnostic snapshot")
        val output = directory.resolve("clash-diagnostics-$build-${System.currentTimeMillis()}-${id.take(8)}.txt")
        Prepared(directory, output, generation)
    }

    fun ensureCurrent(report: Prepared) = synchronized(lock) {
        if (report.generation != generation || !report.file.isFile) throw IOException("Diagnostic report no longer available")
    }

    /** Only the already-sanitized completed TXT, never a raw capture or staging directory. */
    fun publishForShare(cache: File, report: Prepared): File = synchronized(lock) {
        ensureCurrent(report)
        val shared = cache.resolve(SHARED)
        if (!shared.isDirectory && !shared.mkdirs()) throw IOException("Cannot prepare diagnostic share")
        val output = shared.resolve(report.file.name)
        if (output.exists() || !report.file.renameTo(output)) throw IOException("Cannot prepare diagnostic share")
        output
    }

    fun clear(cache: File): Boolean = synchronized(lock) {
        generation++
        // A snapshot still being produced will fail ensureCurrent, so a stale report can't be published.
        val staging = cache.resolve(STAGING).deleteRecursively()
        val shared = cache.resolve(SHARED).deleteRecursively()
        staging && shared
    }
}
