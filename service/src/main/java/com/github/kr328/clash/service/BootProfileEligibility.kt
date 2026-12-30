package com.github.kr328.clash.service

import android.content.Context
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir

/** Offline admission only. Full validation and tunnel setup still belong to
 * ConfigurationModule; never fetch, substitute or activate a profile at boot. */
suspend fun hasBootEligibleProfile(context: Context): Boolean = ProfileProcessor.edit {
    val id = ServiceStore(context).activeProfile ?: return@edit false
    val imported = ImportedDao().queryByUUID(id) ?: return@edit false
    val dir = context.importedDir.resolve(id.toString())
    if (ProfileStorage.hasUnresolvedBackup(dir)) return@edit false
    val config = dir.resolve("config.yaml")
    bootProfileUsable(config.isFile && config.length() > 0L, imported.expire, System.currentTimeMillis())
}
