package com.github.kr328.clash.service

import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException

class ProfileStorageLightweightTest {
    @get:Rule val folder = TemporaryFolder()

    private fun fixture(): File = folder.newFolder("installed").also { installed ->
        // A synthetic 2 MiB config: the remote refresh must not copy these obsolete bytes.
        installed.resolve("config.yaml").writeBytes(ByteArray(2 * 1024 * 1024) { 42 })
        installed.resolve("providers/rules").mkdirs()
        installed.resolve("providers/rules/config.yaml").writeText("cached-rule-provider")
        installed.resolve("providers/proxy").writeText("cached-proxy-provider")
    }

    @Test fun forcedRemoteStageSkipsOnlyObsoletePrimaryAndPreservesIndependentProviderCache() {
        val installed = fixture()
        val stage = File(folder.root, "processing").apply { mkdirs() }
        stage.resolve("stale.txt").writeText("abandoned-stage")
        ProfileStorage.stage(stage, installed, replacePrimary = true)

        assertFalse(stage.resolve("config.yaml").exists())
        assertFalse(stage.resolve("stale.txt").exists())
        assertEquals(2L * 1024 * 1024, installed.resolve("config.yaml").length())
        assertEquals("cached-rule-provider", stage.resolve("providers/rules/config.yaml").readText())
        assertEquals("cached-proxy-provider", stage.resolve("providers/proxy").readText())
        stage.resolve("providers/proxy").writeText("new-provider")
        assertEquals("cached-proxy-provider", installed.resolve("providers/proxy").readText())
        // A network/validation failure does not swap the incomplete stage into use.
        assertFalse(stage.resolve("config.yaml").exists())
        assertEquals(42, installed.resolve("config.yaml").inputStream().use { it.read() })
    }

    @Test fun localDraftRetainsItsPrimaryAndNewSourceDoesNotInheritOldCache() {
        val installed = fixture()
        val stage = File(folder.root, "processing")
        ProfileStorage.stage(stage, installed, replacePrimary = false)
        assertArrayEquals(installed.resolve("config.yaml").readBytes(), stage.resolve("config.yaml").readBytes())
        assertTrue(stage.resolve("providers/rules/config.yaml").isFile)

        // Changed subscription origin deliberately starts with an empty validation tree.
        ProfileStorage.stage(stage, null, replacePrimary = true)
        assertTrue(stage.listFiles()?.isEmpty() == true)
        assertTrue(installed.resolve("providers/rules/config.yaml").isFile)
    }

    @Test fun failedPersistenceRestoresPreviousConfigAndProvidersAfterRemoteValidation() = runBlocking {
        val installed = fixture()
        val stage = File(folder.root, "processing")
        ProfileStorage.stage(stage, installed, replacePrimary = true)
        // Stand in for native downloading and validating the new primary config.
        stage.resolve("config.yaml").writeText("new-validated-config")
        stage.resolve("providers/proxy").writeText("new-provider")

        try {
            ProfileStorage.replace(stage, installed) { throw IOException("storage-full") }
            fail("Expected transaction failure")
        } catch (_: IOException) { }

        assertEquals(2L * 1024 * 1024, installed.resolve("config.yaml").length())
        assertEquals("cached-proxy-provider", installed.resolve("providers/proxy").readText())
        assertEquals("new-validated-config", stage.resolve("config.yaml").readText())
        ProfileStorage.replace(stage, installed) { }
        assertEquals("new-validated-config", installed.resolve("config.yaml").readText())
        assertEquals("new-provider", installed.resolve("providers/proxy").readText())
        assertFalse(stage.exists())
    }

    @Test fun previousConvertedPrimaryOnlyStagedWhenExplicitlySameSource() {
        val installed = fixture()
        val stage = File(folder.root, "processing")
        val previous = installed.resolve("config.yaml")
        previous.writeText("""{"mode":"rule","proxies":[{"name":"fixture"}],"proxy-groups":[],"rules":[]}""")

        // The optional migration evidence is supplied only for a same-source
        // refresh; a different profile/source starts without those bytes.
        ProfileStorage.stage(stage, installed, replacePrimary = true, previousPrimary = previous)
        assertArrayEquals(previous.readBytes(), stage.resolve("config.yaml").readBytes())
        stage.resolve("config.yaml").writeText("fresh-download")
        assertTrue(previous.readText().contains("fixture"))
        ProfileStorage.stage(stage, null, replacePrimary = true)
        assertFalse(stage.resolve("config.yaml").exists())

        // Non-converted native profiles continue to skip obsolete primary bytes.
        previous.writeText("mode: rule\nproxies: []")
        ProfileStorage.stage(stage, installed, replacePrimary = true, previousPrimary = previous)
        assertFalse(stage.resolve("config.yaml").exists())

        // Oversized migration evidence is skipped without touching the source.
        previous.writeText("""{"mode":"rule","proxies":[""")
        java.io.RandomAccessFile(previous, "rw").use { it.setLength(16L * 1024 * 1024 + 1) }
        ProfileStorage.stage(stage, installed, replacePrimary = true, previousPrimary = previous)
        assertFalse(stage.resolve("config.yaml").exists())
        assertEquals(16L * 1024 * 1024 + 1, previous.length())
    }

    @Test fun refreshClockIgnoresProviderActivityAndReportsUnknownWithoutPrimary() {
        val installed = fixture()
        val config = installed.resolve("config.yaml")
        val provider = installed.resolve("providers/proxy")
        val first = 1_700_000_000_000L
        assertTrue(config.setLastModified(first))
        assertTrue(provider.setLastModified(first + 60_000))
        assertEquals(first, ProfileStorage.subscriptionUpdatedAt(installed))
        assertTrue(config.setLastModified(first + 120_000))
        assertEquals(first + 120_000, ProfileStorage.subscriptionUpdatedAt(installed))
        assertTrue(config.delete())
        assertEquals(-1L, ProfileStorage.subscriptionUpdatedAt(installed))
    }

    @Test fun interruptedDirectorySwapNeverDeletesEitherVersionOrCommitsAnother() = runBlocking {
        val installed = fixture()
        val backup = File(folder.root, ".installed.previous").apply { mkdirs() }
        backup.resolve("config.yaml").writeText("previous-known-config")
        backup.resolve("provider").writeText("previous-provider")
        installed.resolve("config.yaml").writeText("uncertain-new-config")
        val stage = folder.newFolder("processing")
        stage.resolve("config.yaml").writeText("next-candidate")
        var commits = 0
        try {
            ProfileStorage.replace(stage, installed) { commits++ }
            fail("An ambiguous prior swap must not be overwritten")
        } catch (error: IOException) {
            assertEquals("subscription:storage:recovery", error.message)
        }
        assertEquals(0, commits)
        assertEquals("previous-known-config", backup.resolve("config.yaml").readText())
        assertEquals("previous-provider", backup.resolve("provider").readText())
        assertEquals("uncertain-new-config", installed.resolve("config.yaml").readText())
        assertEquals("next-candidate", stage.resolve("config.yaml").readText())
    }

    @Test fun backupOnlyLayoutPreservesEvidenceWithoutGuessingMetadata() = runBlocking {
        val installed = File(folder.root, "installed")
        val backup = File(folder.root, ".installed.previous").apply { mkdirs() }
        backup.resolve("config.yaml").writeText("prior-config")
        val stage = folder.newFolder("processing")
        stage.resolve("config.yaml").writeText("new-candidate")
        var commits = 0
        try {
            ProfileStorage.replace(stage, installed) { commits++ }
            fail("No authoritative previous metadata receipt")
        } catch (error: IOException) {
            assertEquals("subscription:storage:recovery", error.message)
        }
        assertEquals(0, commits)
        assertFalse(installed.exists())
        assertEquals("prior-config", backup.resolve("config.yaml").readText())
        assertEquals("new-candidate", stage.resolve("config.yaml").readText())
    }

    @Test fun ambiguousPrimaryCannotAdvertiseFreshnessAndCleanProfilesStillWork() = runBlocking {
        val installed = fixture()
        assertFalse(ProfileStorage.hasUnresolvedBackup(installed))
        ProfileStorage.requireSettled(installed)
        assertTrue(ProfileStorage.subscriptionUpdatedAt(installed) > 0)
        val backup = File(folder.root, ".installed.previous").apply { mkdirs() }
        backup.resolve("config.yaml").writeText("old")
        assertTrue(ProfileStorage.hasUnresolvedBackup(installed))
        assertEquals(-1L, ProfileStorage.subscriptionUpdatedAt(installed))
        try {
            ProfileStorage.requireSettled(installed)
            fail("Ambiguous primary must not load")
        } catch (error: IOException) {
            assertEquals("subscription:storage:recovery", error.message)
        }
        assertTrue(backup.resolve("config.yaml").isFile)
        assertTrue(installed.resolve("config.yaml").isFile)
    }

    @Test fun ordinarySuccessfulCommitCleansTheBackupAndKeepsRefreshAvailable() = runBlocking {
        val installed = fixture()
        val stage = folder.newFolder("processing")
        stage.resolve("config.yaml").writeText("fully-validated-candidate")
        var commits = 0
        ProfileStorage.replace(stage, installed) {
            commits++
            assertTrue(ProfileStorage.hasUnresolvedBackup(installed))
        }
        assertEquals(1, commits)
        assertFalse(ProfileStorage.hasUnresolvedBackup(installed))
        ProfileStorage.requireSettled(installed)
        assertEquals("fully-validated-candidate", installed.resolve("config.yaml").readText())
        assertTrue(ProfileStorage.subscriptionUpdatedAt(installed) > 0)
        assertFalse(stage.exists())
    }
}
