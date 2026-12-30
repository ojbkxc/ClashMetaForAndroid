package com.github.kr328.clash.service.document

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.io.IOException
import java.util.UUID

class ProfileDocumentAccessTest {
    @get:Rule val folder = TemporaryFolder()

    private fun directories(): Pair<File, File> {
        val root = folder.newFolder()
        val profile = root.resolve(UUID.randomUUID().toString())
        return profile to root.resolve(".${profile.name}.previous")
    }

    @Test fun unresolvedCurrentAndPreviousDenyEveryRealReadOrCloneWithoutMutation() {
        val (installed, backup) = directories()
        installed.mkdirs()
        backup.mkdirs()
        val current = installed.resolve("config.yaml").apply { writeText("synthetic candidate") }
        val previous = backup.resolve("config.yaml").apply { writeText("synthetic previous") }
        val pending = folder.root.resolve("pending").apply { mkdirs() }
        for (scope in Path.Scope.entries) for (write in listOf(false, true)) {
            val failure = assertThrows(IOException::class.java) {
                requireProfileDocumentAccess(installed, scope, write)
                // The picker reaches this step only after the access check.
                File(pending, "config.yaml").writeText("unexpected copy")
            }
            assertEquals("subscription:storage:recovery", failure.message)
        }
        assertEquals("synthetic candidate", current.readText())
        assertEquals("synthetic previous", previous.readText())
        assertTrue(pending.list().orEmpty().isEmpty())
    }

    @Test fun backupOnlyIsUnknownButVirtualProfileMetadataRemainsReadable() {
        val (installed, backup) = directories()
        backup.mkdirs()
        val previous = backup.resolve("config.yaml").apply { writeText("synthetic previous") }
        requireProfileDocumentAccess(installed, null, false)
        assertThrows(IllegalArgumentException::class.java) {
            requireProfileDocumentAccess(installed, null, true)
        }
        for (scope in Path.Scope.entries) {
            assertThrows(IOException::class.java) { requireProfileDocumentAccess(installed, scope, false) }
            assertThrows(IOException::class.java) { requireProfileDocumentAccess(installed, scope, true) }
        }
        assertFalse(installed.exists())
        assertEquals("synthetic previous", previous.readText())
    }

    @Test fun settledAndNewPendingOnlyProfilesKeepNormalDocumentAccess() {
        val (installed, _) = directories()
        for (scope in Path.Scope.entries) for (write in listOf(false, true)) {
            requireProfileDocumentAccess(installed, scope, write)
        }
        installed.mkdirs()
        val source = installed.resolve("config.yaml").apply { writeText("synthetic settled") }
        for (scope in Path.Scope.entries) for (write in listOf(false, true)) {
            requireProfileDocumentAccess(installed, scope, write)
        }
        assertEquals("synthetic settled", source.readText())
    }

    @Test fun anotherProfileBackupDoesNotDisableThisProfile() {
        val (installed, _) = directories()
        val other = installed.parentFile!!.resolve("other")
        installed.parentFile!!.resolve(".${other.name}.previous").mkdirs()
        requireProfileDocumentAccess(installed, Path.Scope.Configuration, false)
        requireProfileDocumentAccess(installed, Path.Scope.Providers, true)
        assertThrows(IOException::class.java) { requireProfileDocumentAccess(other, Path.Scope.Configuration, false) }
    }
}
