package com.github.kr328.clash.service

import android.content.Context
import android.os.SystemClock
import com.github.kr328.clash.core.Clash
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.importedDir
import java.util.UUID

/** No share URI or credential is retained; only one short-lived confirmation capability. */
internal class NodeShare(private val context: Context, private val store: ServiceStore) {
    private data class Ticket(
        val profile: UUID, val group: String, val id: String,
        val nativeGeneration: String, val nonce: String, val expires: Long,
    )
    private var pending: Ticket? = null

    private suspend fun eligibleProfile(): UUID? {
        if (StatusProvider.currentProfile == null) return null
        val active = store.activeProfile ?: return null
        val profile = ImportedDao().queryByUUID(active) ?: return null
        return active.takeIf { profile.type == Profile.Type.File }
    }

    suspend fun query(group: String, id: String): String = ProfileProcessor.edit {
        pending = null
        val profile = eligibleProfile() ?: return@edit ""
        val generation = Clash.queryNodeShare(context.importedDir.resolve(profile.toString()), group, id)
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
        val uri = Clash.exportNodeShare(context.importedDir.resolve(ticket.profile.toString()),
            group, id, ticket.nativeGeneration)
        uri.takeIf { it.isNotBlank() && eligibleProfile() == ticket.profile }
    }
}
