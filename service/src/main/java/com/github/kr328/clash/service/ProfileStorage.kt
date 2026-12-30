package com.github.kr328.clash.service

import java.io.File
import java.io.IOException

/** Install a validated directory on the same filesystem without copying it a second time. */
object ProfileStorage {
    private const val MAX_PREVIOUS_CONVERTED_BYTES = 16L * 1024L * 1024L
    private val CONVERTED_PREFIX = "{\"mode\":\"rule\",\"proxies\":[".toByteArray(Charsets.UTF_8)
    /**
     * Prepare the private validation directory. For a forced remote refresh the
     * primary configuration is always downloaded before native validation.
     * Skip the obsolete primary except for bounded same-source migration evidence.
     * All other files (including cached provider data) are still independent
     * copies, never hard links into the currently running, rollback-safe tree.
     */
    fun stage(staged: File, source: File?, replacePrimary: Boolean, previousPrimary: File? = null) {
        if (staged.exists() && !staged.deleteRecursively()) throw IOException("subscription:storage")
        if (!staged.mkdirs()) throw IOException("subscription:storage")
        if (source != null) {
            if (!source.isDirectory) throw IOException("subscription:storage")
            val children = source.listFiles() ?: throw IOException("subscription:storage")
            for (child in children) {
                if (replacePrimary && child.name == "config.yaml" && child.isFile) continue
                if (!child.copyRecursively(staged.resolve(child.name), overwrite = true)) {
                    throw IOException("subscription:storage")
                }
            }
        }
        // Only a caller that confirmed identical source/type/profile may offer
        // its installed converted config. This bounded, independent old copy
        // gives the native converter a chance to preserve an exact existing
        // generated WebSocket UA and therefore 200043's saved route identity.
        // Native files outside the converter's compact JSON shape stay skipped.
        if (replacePrimary && previousPrimary != null &&
            previousPrimary.isFile && previousPrimary.length() in 1..MAX_PREVIOUS_CONVERTED_BYTES) {
            previousPrimary.inputStream().use { input ->
                val prefix = ByteArray(CONVERTED_PREFIX.size)
                var count = 0
                while (count < prefix.size) {
                    val read = input.read(prefix, count, prefix.size - count)
                    if (read <= 0) break
                    count += read
                }
                if (count == prefix.size && prefix.contentEquals(CONVERTED_PREFIX)) {
                    staged.resolve("config.yaml").outputStream().use { output ->
                        output.write(prefix)
                        var size = prefix.size.toLong()
                        val buffer = ByteArray(64 * 1024)
                        while (true) {
                            val read = input.read(buffer)
                            if (read < 0) break
                            size += read
                            if (size > MAX_PREVIOUS_CONVERTED_BYTES) throw IOException("subscription:storage")
                            output.write(buffer, 0, read)
                        }
                    }
                }
            }
        }
    }

    private fun previous(destination: File): File =
        File(requireNotNull(destination.parentFile), ".${destination.name}.previous")

    /** A backup found outside this call is not proof of a committed Room row.
     * It may predate the second rename, or the process may have died between
     * the second rename and persistence. With no transaction record there is
     * no authority to choose either directory. Callers hold the profile edit lock.
     */
    fun hasUnresolvedBackup(destination: File): Boolean = previous(destination).exists()

    fun requireSettled(destination: File) {
        if (hasUnresolvedBackup(destination)) throw IOException("subscription:storage:recovery")
    }

    /**
     * A subscription was last refreshed when its primary config was installed,
     * not when a cached rule/proxy provider happened to update. This matches the
     * scheduler's clock without walking provider files; unknown interrupted
     * installs do not advertise a successful update time.
     */
    fun subscriptionUpdatedAt(profileDir: File): Long =
        if (hasUnresolvedBackup(profileDir)) -1L
        else profileDir.resolve("config.yaml").lastModified().takeIf { it > 0 } ?: -1L

    suspend fun replace(staged: File, destination: File, persist: suspend () -> Unit) {
        require(staged.isDirectory)
        val dir = requireNotNull(destination.parentFile)
        if (!dir.isDirectory && !dir.mkdirs()) throw IOException("Missing profile directory")
        val backup = previous(destination)
        requireSettled(destination)
        val hadPrevious = destination.exists()
        if (hadPrevious && !destination.renameTo(backup)) throw IOException("Cannot back up profile")
        var installed = false
        try {
            if (!staged.renameTo(destination)) throw IOException("Cannot install validated profile")
            installed = true
            persist()
        } catch (failure: Throwable) {
            if (installed && !destination.renameTo(staged)) {
                throw IOException("Cannot roll back profile", failure)
            }
            if (hadPrevious && !backup.renameTo(destination)) {
                throw IOException("Cannot restore previous profile", failure)
            }
            throw failure
        }
        if (hadPrevious) backup.deleteRecursively()
    }
}
