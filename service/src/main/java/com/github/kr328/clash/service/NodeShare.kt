package com.github.kr328.clash.service

import android.content.Context
import android.os.SystemClock
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.route.LocalPurposeRoutes
import com.github.kr328.clash.service.util.importedDir
import java.util.UUID

/** Cloning a URL subscription retains its source even when its draft becomes
 * File. Such a copy must not unlock local-file node export implicitly. */
internal fun isLocalNodeShareProfile(type: Profile.Type, source: String): Boolean =
    type == Profile.Type.File && source.isBlank()

/** No share URI or credential is retained; only one short-lived confirmation capability. */
internal class NodeShare(private val context: Context, private val store: ServiceStore) {
    private data class ReadyFile(val id: UUID, val generation: Long)
    private data class Ticket(
        val profile: ReadyFile, val group: String, val id: String,
        val nativeGeneration: String, val nonce: String, val expires: Long,
    )
    private var pending: Ticket? = null

    private suspend fun eligibleProfile(): ReadyFile? {
        val generation = StatusProvider.readyGeneration() ?: return null
        val active = store.activeProfile ?: return null
        if (!LocalPurposeRoutes.isLoadedProfile(active)) return null
        val profile = ImportedDao().queryByUUID(active) ?: return null
        if (!isLocalNodeShareProfile(profile.type, profile.source) ||
            StatusProvider.readyGeneration() != generation) return null
        return ReadyFile(active, generation)
    }

    suspend fun query(group: String, id: String): String = ProfileProcessor.edit {
        pending = null
        val profile = eligibleProfile() ?: return@edit ""
        val generation = Clash.queryNodeShare(context.importedDir.resolve(profile.id.toString()), group, id)
        if (generation.isBlank() || eligibleProfile() != profile) return@edit ""
        val nonce = UUID.randomUUID().toString()
        pending = Ticket(profile, group, id, generation, nonce, SystemClock.elapsedRealtime() + 60_000)
        nonce
    }

    suspend fun export(group: String, id: String, nonce: String): String? = ProfileProcessor.edit {
        val ticket = pending
        pending = null
        if (ticket == null || ticket.nonce != nonce || ticket.group != group || ticket.id != id ||
            SystemClock.elapsedRealtime() > ticket.expires || eligibleProfile() != ticket.profile) return@edit null
        val uri = Clash.exportNodeShare(context.importedDir.resolve(ticket.profile.id.toString()),
            group, id, ticket.nativeGeneration)
        uri.takeIf { it.isNotBlank() && eligibleProfile() == ticket.profile }
    }
}
