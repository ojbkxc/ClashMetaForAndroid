package com.github.kr328.clash.service.remote

import com.github.kr328.clash.service.model.Profile
import com.github.kr328.kaidl.BinderInterface
import java.util.*

@BinderInterface
interface IProfileManager {
    suspend fun create(type: Profile.Type, name: String, source: String = ""): UUID
    suspend fun installUrl(existing: UUID?, expectedSource: String, name: String, source: String, interval: Long): UUID
    suspend fun setActiveIfCurrent(uuid: UUID, expected: UUID?): Boolean
    suspend fun clone(uuid: UUID): UUID
    suspend fun commit(uuid: UUID, callback: IFetchObserver? = null)
    suspend fun release(uuid: UUID)
    suspend fun delete(uuid: UUID)
    suspend fun patch(uuid: UUID, name: String, source: String, interval: Long)
    suspend fun update(uuid: UUID)
    suspend fun queryByUUID(uuid: UUID): Profile?
    suspend fun queryAll(): List<Profile>
    suspend fun queryActive(): Profile?
    suspend fun queryHomeRegions(expectedProfile: UUID, expectedUpdatedAt: Long): String
    suspend fun setActive(profile: Profile)
    suspend fun hasActiveImportedProfile(): Boolean
    suspend fun installAccountUrl(existing: UUID?, expectedSource: String, name: String, source: String,
                                  interval: Long, generation: String): UUID
    suspend fun setAccountActiveIfCurrent(uuid: UUID, expected: UUID?, generation: String): Boolean
}