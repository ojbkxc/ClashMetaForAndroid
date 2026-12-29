package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test

class CredentialPersistenceTest {
    /** Simulate SharedPreferences.commit: the in-process map changes even on
     * failure, but the disk snapshot keeps the previous sealed record. */
    private class Fixture(vararg outcomes: Boolean) {
        private val outcomes = ArrayDeque(outcomes.toList())
        var memory: String? = "old-sealed"
        var disk: String? = memory
        var keyAvailable = true
        var canRetire = true
        var retirementVerified = true
        var sealingFails = false
        var attempts = 0
        var aliasCalls = 0

        fun transition(valid: Boolean): CredentialPersistence = persistCredentialChange(
            valid,
            seal = {
                if (sealingFails) throw IllegalStateException("fixture keystore unavailable")
                "new-sealed"
            },
            write = { value ->
                attempts++
                memory = value
                val accepted = outcomes.removeFirstOrNull() ?: false
                if (accepted) disk = memory
                accepted
            },
            retireAlias = {
                aliasCalls++
                if (canRetire) keyAvailable = false
                canRetire && retirementVerified
            }
        )

        fun oldDecryptable() = disk == "old-sealed" && keyAvailable
    }

    @Test fun durableLoginDoesNotRetireKeyOrDiscardNewRecord() {
        val f = Fixture(true)
        assertEquals(CredentialPersistence.Persisted, f.transition(true))
        assertEquals("new-sealed",f.disk)
        assertEquals(0,f.aliasCalls)
    }

    @Test fun failedNewCommitCannotBeTreatedAsPersistence() {
        val f = Fixture(false,true)
        assertEquals(CredentialPersistence.MemoryOnly,f.transition(true))
        assertNull(f.disk)
        assertNull(f.memory)
        assertEquals(2,f.attempts)
        assertFalse(f.oldDecryptable())
    }

    @Test fun unavailableKeyWithDurableRemovalAllowsSafeMemoryLogin() {
        val f = Fixture(true).apply { sealingFails = true }
        assertEquals(CredentialPersistence.MemoryOnly,f.transition(true))
        assertNull(f.disk)
        assertFalse(f.oldDecryptable())
        assertEquals(0,f.aliasCalls)
    }

    @Test fun removingSealedDataFailsButVerifiedDedicatedKeyRetirementIsSafe() {
        for (login in listOf(false,true)) {
            val f = Fixture(false,false)
            assertEquals(CredentialPersistence.MemoryOnly,f.transition(login))
            // Old on-disk bytes alone do not equal a usable credential.
            assertEquals("old-sealed",f.disk)
            assertFalse(f.oldDecryptable())
            assertEquals(1,f.aliasCalls)
        }
    }

    @Test fun allFailuresAreReportedEvenIfPreferenceMemoryLooksClean() {
        val f = Fixture(false,false).apply { sealingFails=true; canRetire=false }
        assertEquals(CredentialPersistence.Failed,f.transition(true))
        assertNull(f.memory)
        assertTrue(f.oldDecryptable())
        val logout = Fixture(false).apply { canRetire=false }
        assertEquals(CredentialPersistence.Failed,logout.transition(false))
        assertTrue(logout.oldDecryptable())
        assertNull(logout.memory)
    }

    @Test fun keyRetirementWithoutIndependentReceiptIsNotSuccess() {
        val f = Fixture(false).apply { retirementVerified=false }
        assertEquals(CredentialPersistence.Failed,f.transition(false))
    }

    @Test fun keystoreAndPreferencesExceptionsFailClosed() {
        val result = persistCredentialChange(true,
            seal = { throw IllegalStateException("fixture seal") },
            write = { throw IllegalStateException("fixture storage") },
            retireAlias = { throw IllegalStateException("fixture verification") })
        assertEquals(CredentialPersistence.Failed,result)
    }

    @Test fun durableLogoutRemovesSealWithoutKeyOperation() {
        val f = Fixture(true)
        assertEquals(CredentialPersistence.Persisted,f.transition(false))
        assertNull(f.disk)
        assertEquals(0,f.aliasCalls)
    }
}
