package com.github.kr328.clash

import com.github.kr328.clash.service.data.Imported
import com.github.kr328.clash.service.data.Pending
import com.github.kr328.clash.service.model.Profile
import com.github.kr328.clash.service.toInstalled
import java.util.UUID
import com.github.kr328.clash.service.ProfileStorage
import com.github.kr328.clash.service.SubscriptionMeta
import com.github.kr328.clash.v2board.SyncLog
import kotlinx.coroutines.runBlocking
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.IOException

class SubscriptionPolicyTest {
    @get:Rule val folder = TemporaryFolder()

    private val profiles = listOf("A" to "https://one.example", "B" to "https://two.example")
    private fun match(id: String, source: String) =
        SubscriptionPolicy.matchProfile(profiles, id, source, { it.first }, { it.second }, { false })

    @Test fun tokenChangesKeepTheAccountBinding() {
        assertEquals("B", match("B", "https://new.example")?.first)
        assertNull(match("", "https://new.example"))
        assertEquals("A", match("", "https://one.example")?.first)
        assertNull(match("deleted", "https://new.example"))
        assertEquals("name-2", SubscriptionPolicy.availableName("name", setOf("name", "name-1")))
    }

    @Test fun exactSourcePrefersSavedAndNeverOverrulesBoundDraft() {
        data class Row(val id: String, val url: String, val pending: Boolean)
        val draft = Row("editing", "https://s.example/sub", true)
        val saved = Row("saved", draft.url, false)
        fun select(rows: List<Row>, id: String = "", url: String = draft.url) =
            SubscriptionPolicy.matchProfile(rows, id, url, { it.id }, { it.url }, { it.pending })
        assertEquals(saved, select(listOf(draft, saved)))
        assertEquals(draft, select(listOf(draft, saved), "editing"))
        assertEquals(draft, select(listOf(draft))) // Must prompt for review, not activate it.
        assertNull(select(listOf(draft, saved), url = "https://other.example/sub"))
    }

    @Test fun headerDistinguishesZeroFromMissingOrInvalid() {
        val meta = SubscriptionMeta.parse("upload=0; download=53.9; total=bogus; expire=1700000000", "12")
        assertEquals(0L, meta.upload)
        assertEquals(53L, meta.download)
        assertNull(meta.total)
        assertEquals(1700000000000L, meta.expire)
        assertEquals(12L, meta.updateIntervalHours)
        assertNull(SubscriptionMeta.parse(null, "24").expire)
        assertNull(SubscriptionMeta.parse("total=-1; upload_limit=345", null).upload)
        assertNull(SubscriptionMeta.parse("total=18446744073709551615", null).total)
    }

    @Test fun installedDraftKeepsExplicitOffEvenIfProviderSuggestsDailyUpdates() {
        val uuid = UUID.randomUUID()
        val pending = Pending(uuid, "first", Profile.Type.Url, "https://example.test/sub", 0, 0, 0, 0, 0)
        val meta = SubscriptionMeta.parse("upload=1; download=2; total=8", "24")
        val first = pending.toInstalled(null, meta, 10L)
        assertEquals(0L, first.interval)
        assertEquals(10L, first.createdAt)
        assertEquals(2L, first.download)
        assertEquals(3600000L, pending.copy(interval = 3600000L).toInstalled(first, meta).interval)
    }

    @Test fun externalAndFileTypesArePreservedAndChangedSourcesDoNotInheritUsage() {
        val uuid = UUID.randomUUID()
        val previous = Imported(uuid, "name", Profile.Type.Url, "https://one.example", 0, 5, 30, 100, 12, 42)
        val pending = Pending(uuid, "name", Profile.Type.External, "content://test.example/config", 0, 0, 0, 0, 0)
        val next = pending.toInstalled(previous, null)
        assertEquals(Profile.Type.External, next.type)
        assertEquals(42L, next.createdAt)
        assertEquals(0L, next.total)
        assertEquals(0L, next.expire)
        assertEquals(Profile.Type.File, pending.copy(type = Profile.Type.File).toInstalled(null, null).type)
        assertEquals(30L, pending.copy(source = previous.source).toInstalled(previous, null).download)
    }

    @Test fun smallAndLargeAllowances() {
        assertEquals(0, SubscriptionPolicy.progress(100, 0))
        assertEquals(900, SubscriptionPolicy.progress(9, 10))
        assertEquals(1000, SubscriptionPolicy.progress(11, 10))
        assertEquals(Long.MAX_VALUE, SubscriptionPolicy.usedBytes(Long.MAX_VALUE, 22))
        assertEquals(8L, SubscriptionPolicy.usedBytes(-4, 8))
    }

    @Test fun failedPersistenceRestoresInstalledFiles() = runBlocking {
        val installed = folder.newFolder("live")
        val ready = folder.newFolder("staged")
        installed.resolve("config.yaml").writeText("current")
        ready.resolve("config.yaml").writeText("next")
        val error = runCatching {
            ProfileStorage.replace(ready, installed) { throw IOException("storage full") }
        }.exceptionOrNull()
        assertTrue(error is IOException)
        assertEquals("current", installed.resolve("config.yaml").readText())
        assertEquals("next", ready.resolve("config.yaml").readText())
        ProfileStorage.replace(ready, installed) {}
        assertEquals("next", installed.resolve("config.yaml").readText())
        assertFalse(ready.exists())
        assertFalse(folder.root.resolve(".live.previous").exists())
    }

    @Test fun logsHidePersonalDataAndSubscriptionSecrets() {
        val text = SyncLog.redact("user@example.org https://api.example.org/sub?token=private Authorization: Bearer hidden")
        for (part in listOf("user@", "example.org", "private", "hidden")) {
            assertFalse(text.contains(part))
        }
        assertEquals(text, SyncLog.redact(text))
    }
}
