package com.github.kr328.clash.service

import android.content.Context
import com.github.kr328.clash.service.data.Database
import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.ImportedDao
import com.github.kr328.clash.service.data.Pending
import com.github.kr328.clash.service.data.PendingDao
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.service.remote.HomeRegionRead
import com.github.kr328.clash.service.remote.IFetchObserver
import com.github.kr328.clash.service.remote.IProfileManager
import com.github.kr328.clash.service.store.ServiceStore
import com.github.kr328.clash.service.util.directoryLastModified
import com.github.kr328.clash.service.util.generateProfileUUID
import com.github.kr328.clash.service.util.importedDir
import com.github.kr328.clash.service.util.pendingDir
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import java.io.FileNotFoundException
import java.util.*

class ProfileManager(private val context: Context) : IProfileManager,
    CoroutineScope by CoroutineScope(Dispatchers.IO) {
    private val store = ServiceStore(context)

    init {
        launch {
            Database.database //.init

            ProfileReceiver.rescheduleAll(context)
        }
    }

    override suspend fun create(type: Profile.Type, name: String, source: String): UUID = ProfileProcessor.edit {
        val uuid = generateProfileUUID()
        val pending = Pending(
            uuid = uuid,
            name = name,
            type = type,
            source = source,
            interval = 0,
            upload = 0,
            total = 0,
            download = 0,
            expire = 0,
        )

        PendingDao().insert(pending)

        context.pendingDir.resolve(uuid.toString()).apply {
            deleteRecursively()
            mkdirs()

            @Suppress("BlockingMethodInNonBlockingContext")
            resolve("config.yaml").createNewFile()
            resolve("providers").mkdir()
        }

        uuid
    }

    override suspend fun clone(uuid: UUID): UUID = ProfileProcessor.edit {
        val newUUID = generateProfileUUID()

        val imported = ImportedDao().queryByUUID(uuid)
            ?: throw FileNotFoundException("profile $uuid not found")

        val pending = Pending(
            uuid = newUUID,
            name = imported.name,
            type = Profile.Type.File,
            source = imported.source,
            interval = imported.interval,
            upload = imported.upload,
            total = imported.total,
            download = imported.download,
            expire = imported.expire,
        )

        cloneImportedFiles(uuid, newUUID)

        PendingDao().insert(pending)

        newUUID
    }

    override suspend fun patch(uuid: UUID, name: String, source: String, interval: Long): Unit = ProfileProcessor.edit {
        val pending = PendingDao().queryByUUID(uuid)

        if (pending == null) {
            val imported = ImportedDao().queryByUUID(uuid)
                ?: throw FileNotFoundException("profile $uuid not found")

            cloneImportedFiles(uuid)

            PendingDao().insert(
                Pending(
                    uuid = imported.uuid,
                    name = name,
                    type = imported.type,
                    source = source,
                    interval = interval,
                    upload = 0,
                    total = 0,
                    download = 0,
                    expire = 0,
                )
            )
        } else {
            val newPending = pending.copy(
                name = name,
                source = source,
                interval = interval,
                upload = 0,
                total = 0,
                download = 0,
                expire = 0,
            )

            PendingDao().update(newPending)
        }
    }

    override suspend fun installUrl(existing: UUID?, expectedSource: String, name: String, source: String, interval: Long): UUID {
        val uuid = ProfileProcessor.installUrl(context, existing, expectedSource, name, source, interval)
        scheduleUpdate(uuid, false)
        return uuid
    }

    override suspend fun installAccountUrl(existing: UUID?, expectedSource: String, name: String, source: String,
                                           interval: Long, generation: String): UUID {
        val uuid = ProfileProcessor.installUrl(context, existing, expectedSource, name, source, interval,
            accountGeneration = generation)
        scheduleUpdate(uuid, false)
        return uuid
    }

    override suspend fun setAccountActiveIfCurrent(uuid: UUID, expected: UUID?, generation: String): Boolean =
        ProfileProcessor.activeIfCurrent(context, uuid, expected, generation)

    override suspend fun setActiveIfCurrent(uuid: UUID, expected: UUID?): Boolean =
        ProfileProcessor.activeIfCurrent(context, uuid, expected)

    override suspend fun update(uuid: UUID) {
        // ProfileWorker already refreshes traffic and expiry with the validated profile.
        // A second GET used to overwrite fresh data and discard unsaved edits.
        scheduleUpdate(uuid, true)
    }

    override suspend fun commit(uuid: UUID, callback: IFetchObserver?) {
        ProfileProcessor.apply(context, uuid, callback)

        scheduleUpdate(uuid, false)
    }

    override suspend fun release(uuid: UUID) {
        ProfileProcessor.release(context, uuid)
    }

    override suspend fun delete(uuid: UUID) {
        ImportedDao().queryByUUID(uuid)?.also {
            ProfileReceiver.cancelNext(context, it)
        }

        ProfileProcessor.delete(context, uuid)
    }

    override suspend fun queryByUUID(uuid: UUID): Profile? {
        return resolveProfile(uuid, ImportedDao().queryByUUID(uuid), PendingDao().queryByUUID(uuid), store.activeProfile)
    }

    override suspend fun queryAll(): List<Profile> = withContext(Dispatchers.IO) {
        // Preserve creation order, overlay edits, and append uncommitted profiles last.
        val imported = ImportedDao().queryAll().associateBy { it.uuid }
        val pending = PendingDao().queryAll().associateBy { it.uuid }
        val active = store.activeProfile
        (imported.keys + pending.keys).mapNotNull { uuid ->
            resolveProfile(uuid, imported[uuid], pending[uuid], active)
        }
    }

    // The connection gate only needs existence. Avoid loading subscription
    // data and walking every provider file just to compute the update time.
    override suspend fun hasActiveImportedProfile(): Boolean {
        val active = store.activeProfile ?: return false
        return ImportedDao().exists(active)
    }

    override suspend fun queryActive(): Profile? {
        val active = store.activeProfile ?: return null
        val imported = ImportedDao().queryByUUID(active) ?: return null
        // Connection status must reflect the installed configuration, not a pending edit.
        return resolveProfile(active, imported, null, active)
    }

    // UI receives only unique region IDs, not raw config names or credentials.
    // No provider fetch, no loading/validation of a core, and no network action.
    // This read runs on the service IO dispatcher, refuses a busy profile lock,
    // and requires the same active UUID before and after the static projection.
    override suspend fun queryHomeRegions(expectedProfile: UUID, expectedUpdatedAt: Long): String = withContext(Dispatchers.IO) {
        if (expectedUpdatedAt <= 0 || store.activeProfile != expectedProfile) return@withContext ""
        val imported = ImportedDao().queryByUUID(expectedProfile) ?: return@withContext ""
        fun current() = store.activeProfile == expectedProfile &&
            resolveUpdatedAt(expectedProfile, false, imported.type) == expectedUpdatedAt
        ProfileProcessor.tryRead {
            if (store.activeProfile != expectedProfile) return@tryRead ""
            val dir = context.importedDir.resolve(expectedProfile.toString())
            if (ProfileStorage.hasUnresolvedBackup(dir)) return@tryRead ""
            if (runCatching { dir.canonicalFile != dir.absoluteFile }.getOrDefault(true)) return@tryRead ""
            if (!current()) return@tryRead ""
            val names = com.github.kr328.clash.core.Clash.queryHomeRegionNames(dir) ?: return@tryRead ""
            val regions = com.github.kr328.clash.common.region.RouteRegionCatalog.homeRegionIds(names)
                ?: return@tryRead ""
            if (!current()) "" else regions.joinToString(prefix = "[", postfix = "]") { "\"$it\"" }
        } ?: HomeRegionRead.BUSY
    }

    override suspend fun setActive(profile: Profile) {
        ProfileProcessor.active(context, profile.uuid)
    }

    private fun resolveProfile(uuid: UUID, imported: Imported?, pending: Pending?, active: UUID?): Profile? {
        val name = pending?.name ?: imported?.name ?: return null
        val type = pending?.type ?: imported?.type ?: return null
        val source = pending?.source ?: imported?.source ?: return null
        val interval = pending?.interval ?: imported?.interval ?: return null
        val upload = pending?.upload ?: imported?.upload ?: return null
        val download = pending?.download ?: imported?.download ?: return null
        val total = pending?.total ?: imported?.total ?: return null
        val expire = pending?.expire ?: imported?.expire ?: return null

        return Profile(
            uuid,
            name,
            type,
            source,
            active != null && imported?.uuid == active,
            interval,
            upload,
            download,
            total,
            expire,
            resolveUpdatedAt(uuid, pending != null, type),
            imported != null,
            pending != null
        )
    }

    private fun resolveUpdatedAt(uuid: UUID, pending: Boolean, type: Profile.Type): Long {
        val root = if (pending) context.pendingDir else context.importedDir
        val profileDir = root.resolve(uuid.toString())
        if (!pending && type != Profile.Type.File) return ProfileStorage.subscriptionUpdatedAt(profileDir)
        // Preserve the edit time semantics for local files and drafts.
        return profileDir.directoryLastModified ?: -1L
    }

    private fun cloneImportedFiles(source: UUID, target: UUID = source) {
        val s = context.importedDir.resolve(source.toString())
        val t = context.pendingDir.resolve(target.toString())

        ProfileStorage.requireSettled(s)
        if (!s.exists())
            throw FileNotFoundException("profile $source not found")

        t.deleteRecursively()

        s.copyRecursively(t)
    }

    private suspend fun scheduleUpdate(uuid: UUID, startImmediately: Boolean) {
        val imported = ImportedDao().queryByUUID(uuid) ?: return

        if (startImmediately) {
            ProfileReceiver.schedule(context, imported)
        } else {
            ProfileReceiver.scheduleNext(context, imported)
        }
    }
}