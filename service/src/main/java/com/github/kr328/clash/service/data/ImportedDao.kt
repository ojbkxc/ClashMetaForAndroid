package com.github.kr328.clash.service.data

import androidx.room.*
import java.util.*
import com.github.kr328.clash.service.model.Profile

@Dao
@TypeConverters(Converters::class)
interface ImportedDao {
    @Query("SELECT * FROM imported WHERE uuid = :uuid")
    suspend fun queryByUUID(uuid: UUID): Imported?

    @Query("SELECT EXISTS(SELECT 1 FROM imported WHERE type = :type AND source = :source)")
    suspend fun existsSource(type: Profile.Type, source: String): Boolean

    @Query("SELECT * FROM imported ORDER BY createdAt")
    suspend fun queryAll(): List<Imported>

    @Query("SELECT uuid FROM imported ORDER BY createdAt")
    suspend fun queryAllUUIDs(): List<UUID>

    @Insert(onConflict = OnConflictStrategy.ABORT)
    suspend fun insert(imported: Imported): Long

    @Update(onConflict = OnConflictStrategy.ABORT)
    suspend fun update(imported: Imported)

    @Query("DELETE FROM imported WHERE uuid = :uuid")
    suspend fun remove(uuid: UUID)

    @Query("SELECT EXISTS(SELECT 1 FROM imported WHERE uuid = :uuid)")
    suspend fun exists(uuid: UUID): Boolean
}