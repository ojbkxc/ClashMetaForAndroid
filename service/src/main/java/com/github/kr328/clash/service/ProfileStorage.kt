package com.github.kr328.clash.service

import java.io.File
import java.io.IOException

/** Install a validated directory on the same filesystem without copying it a second time. */
object ProfileStorage {
    /**
     * Prepare the private validation directory. For a forced remote refresh the
     * primary configuration is always downloaded before native validation.
     * Avoid reading and writing that old file only to immediately replace it.
     * All other files (including cached provider data) are still independent
     * copies, never hard links into the currently running, rollback-safe tree.
     */
    fun stage(staged: File, source: File?, replacePrimary: Boolean) {
        if (staged.exists() && !staged.deleteRecursively()) throw IOException("subscription:storage")
        if (!staged.mkdirs()) throw IOException("subscription:storage")
        if (source == null) return
        if (!source.isDirectory) throw IOException("subscription:storage")
        val children = source.listFiles() ?: throw IOException("subscription:storage")
        for (child in children) {
            if (replacePrimary && child.name == "config.yaml" && child.isFile) continue
            if (!child.copyRecursively(staged.resolve(child.name), overwrite = true)) {
                throw IOException("subscription:storage")
            }
        }
    }

    /**
     * A subscription was last refreshed when its primary config was installed,
     * not when a cached rule/proxy provider happened to update. This matches the
     * scheduler's clock and requires one stat regardless of the provider count.
     */
    fun subscriptionUpdatedAt(profileDir: File): Long =
        profileDir.resolve("config.yaml").lastModified().takeIf { it > 0 } ?: -1L

    suspend fun replace(staged: File, destination: File, persist: suspend () -> Unit) {
        require(staged.isDirectory)
        val dir = requireNotNull(destination.parentFile)
        if (!dir.isDirectory && !dir.mkdirs()) throw IOException("Missing profile directory")
        val backup = File(dir, ".${destination.name}.previous")
        if (backup.exists()) {
            if (!destination.exists()) {
                if (!backup.renameTo(destination)) throw IOException("Cannot restore previous profile")
            } else if (!backup.deleteRecursively()) {
                throw IOException("Cannot prepare profile backup")
            }
        }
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
