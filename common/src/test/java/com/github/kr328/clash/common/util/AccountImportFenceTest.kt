package com.github.kr328.clash.common.util

import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class AccountImportFenceTest {
    @get:Rule val folder = TemporaryFolder()
    private val source = "https://example.invalid/sub?token=fixture-a"
    private val root get() = folder.root

    @After fun releaseLease() {
        AccountImportFence.revoke(root)
    }

    @Test fun proofIsBoundToExactSourceAndNeverStoresUrl() {
        val first = AccountImportFence.issue(root, source)!!
        assertTrue(AccountImportFence.matches(root, first, source))
        assertFalse(AccountImportFence.matches(root, first, source + "x"))
        assertFalse(AccountImportFence.matches(root, first.uppercase(), source))
        val contents = root.resolve(".account-import-fence-v1").readText()
        assertFalse(contents.contains("fixture-a"))
        assertFalse(contents.contains("example.invalid"))
        assertEquals(101, contents.length)
        val second = AccountImportFence.issue(root, source)!!
        assertNotEquals(first,second)
        assertFalse(AccountImportFence.matches(root, first, source))
        assertTrue(AccountImportFence.matches(root, second, source))
    }

    @Test fun revokeRejectsAnOldStagedImportAndAnyLateActivation() {
        val first = AccountImportFence.issue(root, source)!!
        assertTrue(AccountImportFence.matches(root,first,source))
        assertTrue(AccountImportFence.revoke(root))
        // Deliberately preserve the dormant marker (no fragile disk cleanup
        // is needed to revoke); there is no live issuer.
        assertEquals(101, root.resolve(".account-import-fence-v1").length().toInt())
        assertFalse(AccountImportFence.matches(root,first,source))
        var active = "manual"
        assertFalse(AccountImportFence.activateIfCurrent(root,first,source) { active = "old" })
        assertEquals("manual",active)
        val fresh = AccountImportFence.issue(root,source)!!
        assertTrue(AccountImportFence.activateIfCurrent(root,fresh,source) { active = "new" })
        assertEquals("new",active)
    }

    @Test fun missingTruncatedMarkerOrWrongSourceCannotActivate() {
        assertFalse(AccountImportFence.matches(root,"00000000-0000-0000-0000-000000000001",source))
        val proof=AccountImportFence.issue(root,source)!!
        root.resolve(".account-import-fence-v1").writeText(proof)
        assertFalse(AccountImportFence.activateIfCurrent(root,proof,source){fail("cannot activate")})
    }

    @Test fun racingRevocationCannotConfirmAStillCommittingTransition() = runBlocking {
        val proof=AccountImportFence.issue(root,source)!!
        val entered=CompletableDeferred<Unit>()
        val finish=CompletableDeferred<Unit>()
        val commit=async(Dispatchers.Default) {
            AccountImportFence.commitIfCurrent(root,proof,source) {
                entered.complete(Unit)
                finish.await() // true suspension; exclusive lock persists
            }
        }
        try {
            withTimeout(3000) { entered.await() }
            // Revocation never waits for Room, and must not report that an
            // account transition happened before this already-accepted commit.
            assertFalse(AccountImportFence.revoke(root))
            assertFalse(AccountImportFence.activateIfCurrent(root,proof,source) { fail("old activation") })
            assertNull(AccountImportFence.issue(root,source))
        } finally { finish.complete(Unit) }
        assertTrue(withTimeout(3000) { commit.await() })
        assertTrue(AccountImportFence.revoke(root))
        assertFalse(AccountImportFence.commitIfCurrent(root,proof,source) { fail("old commit") })
    }

    @Test fun markerFailureAfterLeaseRevocationFailsClosed() {
        val proof=AccountImportFence.issue(root,source)!!
        val marker=root.resolve(".account-import-fence-v1")
        val original=marker.readText()
        assertTrue(marker.delete())
        assertTrue(marker.mkdir()) // force a marker open failure without root-dependent permissions
        assertFalse(AccountImportFence.revoke(root))
        assertTrue(marker.delete())
        marker.writeText(original) // emulate persistent stale marker recovered on next boot
        assertFalse(AccountImportFence.matches(root,proof,source))
        assertFalse(AccountImportFence.activateIfCurrent(root,proof,source) { fail("old lease") })
    }

    @Test fun failedPersistenceDoesNotSwallowFailureOrKeepGateLocked() = runBlocking {
        val proof=AccountImportFence.issue(root,source)!!
        val expected=IllegalStateException("fixture persist error")
        val actual=runCatching {
            AccountImportFence.commitIfCurrent(root,proof,source) { throw expected }
        }.exceptionOrNull()
        // Coroutines may copy recoverable exceptions to stitch stack traces
        // when JVM assertions/debug recovery are enabled. Require the original
        // failure to be preserved, not a reference identity across dispatchers.
        assertTrue(actual is IllegalStateException)
        assertEquals(expected.message, actual?.message)
        assertTrue(generateSequence(actual) { it.cause }.any { it === expected })
        assertTrue(AccountImportFence.revoke(root))
    }
}
