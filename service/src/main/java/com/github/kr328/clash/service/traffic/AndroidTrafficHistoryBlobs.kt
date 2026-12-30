package com.github.kr328.clash.service.traffic

import android.util.AtomicFile
import java.io.ByteArrayOutputStream
import java.io.File
import java.io.FileNotFoundException
import java.io.IOException

/** Candidate only; not instantiated by any production service. Root MUST be
 * app-private noBackupFilesDir child dedicated to this store, with a single
 * service writer. Do not serve via SAF or diagnostics. Future native portable
 * stores should use the same reviewed schema, not run a duplicate recorder.
 */
private class AndroidTrafficHistoryBlobs(private val directory: File) : TrafficHistoryBlobs {
    companion object {
        private const val MAX_GLOBAL_BYTES = 16L * 1024 * 1024
        private const val MAX_FILES = 128
    }
    private fun path(scope: TrafficHistoryScope): File {
        if (!directory.isDirectory && !directory.mkdirs()) throw IOException("traffic-history-unavailable")
        val file = File(directory, "${scope.engine.name.lowercase(java.util.Locale.ROOT)}-${scope.profileId}.trh")
        if (directory.canonicalFile != directory.absoluteFile ||
            listOf(file, File(file.path + ".bak"), File(file.path + ".new")).any {
                it.canonicalFile != it.absoluteFile
            }) throw IOException("traffic-history-unavailable")
        return file
    }
    override fun read(scope: TrafficHistoryScope): ByteArray? {
        val file = path(scope)
        val backup = File(file.path + ".bak")
        if (!file.exists() && !backup.exists()) {
            if (File(file.path + ".new").exists()) throw IOException("traffic-history-unavailable")
            return null
        }
        val atomic = AtomicFile(file)
        return try {
            atomic.openRead().use { input ->
                val output = ByteArrayOutputStream()
                val buffer = ByteArray(16 * 1024)
                var total = 0
                while (true) {
                    val n = input.read(buffer)
                    if (n < 0) break
                    total += n
                    if (total > TrafficHistoryStore.MAX_BLOB_BYTES) throw IOException("traffic-history-unavailable")
                    output.write(buffer, 0, n)
                }
                output.toByteArray()
            }
        } catch (_: FileNotFoundException) { throw IOException("traffic-history-unavailable") }
    }
    override fun replace(scope: TrafficHistoryScope, bytes: ByteArray) {
        val file = path(scope)
        if (bytes.size !in 1..TrafficHistoryStore.MAX_BLOB_BYTES) throw IOException("traffic-history-unavailable")
        val files = directory.listFiles() ?: throw IOException("traffic-history-unavailable")
        if (files.size >= MAX_FILES && !file.exists()) throw IOException("traffic-history-unavailable")
        var total = 0L
        for (entry in files) {
            if (!entry.isFile || entry.canonicalFile != entry.absoluteFile) throw IOException("traffic-history-unavailable")
            val size = entry.length()
            if (size > MAX_GLOBAL_BYTES - total) throw IOException("traffic-history-unavailable")
            total += size
        }
        // Include both existing old bytes and peak replacement, not just final usage.
        if (bytes.size > MAX_GLOBAL_BYTES - total) throw IOException("traffic-history-unavailable")
        val atomic = AtomicFile(file)
        val stream = atomic.startWrite()
        try {
            stream.write(bytes)
            stream.fd.sync()
            atomic.finishWrite(stream)
        } catch (_: IOException) {
            atomic.failWrite(stream)
            throw IOException("traffic-history-unavailable")
        }
        // Android implementations of AtomicFile can resume a prior backup;
        // verify exact committed bytes, don't report success on a logged rename error.
        if (read(scope)?.contentEquals(bytes) != true) throw IOException("traffic-history-unavailable")
    }
    override fun delete(scope: TrafficHistoryScope): Boolean {
        val file = path(scope)
        val targets = listOf(file, File(file.path + ".bak"), File(file.path + ".new"))
        // Never remove directories, symlinks, or the shared stable lock inode.
        if (targets.any { it.exists() && !it.isFile }) return false
        AtomicFile(file).delete()
        return targets.none { it.exists() }
    }

}

/** Single process-lifetime service-owned authority. Never called by an Activity
 * or independently by an engine; lock excludes a second process writer.
 * Entire app remains unwired until actual service ownership/foreground tests. */
internal object AndroidTrafficHistoryAuthority {
    private var path: File? = null
    private var lock: TrafficHistoryFileLease? = null
    private var store: TrafficHistoryStore? = null

    @Synchronized
    fun acquire(canonicalPrivateDirectory: File): TrafficHistoryStore? {
        if (path != null) return store.takeIf { canonicalPrivateDirectory == path }
        val held = TrafficHistoryFileLease.tryAcquire(canonicalPrivateDirectory) ?: return null
        path = canonicalPrivateDirectory
        lock = held // retain process-lifetime stable-inode lock; don't unlink file
        return TrafficHistoryStore(AndroidTrafficHistoryBlobs(canonicalPrivateDirectory)).also { store = it }
    }
}
