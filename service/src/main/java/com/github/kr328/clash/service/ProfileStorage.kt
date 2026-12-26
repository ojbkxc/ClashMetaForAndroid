package com.github.kr328.clash.service

import java.io.File
import java.io.IOException

/** Install a validated directory on the same filesystem without copying it a second time. */
object ProfileStorage {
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
