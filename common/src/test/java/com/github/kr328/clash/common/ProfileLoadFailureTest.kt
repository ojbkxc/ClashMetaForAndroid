package com.github.kr328.clash.common

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.common.log.ProfileLoadFailure
import com.github.kr328.clash.common.log.ProfileLoadStage as S
import com.github.kr328.clash.common.log.ProfileFailureReason as R
import org.junit.Assert.*
import org.junit.Test

class ProfileLoadFailureTest {
    @Test fun allFiniteContextsRoundTripWithNoPayload() {
        val codes = mutableSetOf<Int>()
        for (stage in S.values()) for (reason in R.values()) {
            val context = ProfileLoadFailure(stage, reason)
            assertTrue(codes.add(context.detail))
            assertEquals(context, ProfileLoadFailure.fromDetail(context.detail))
            val entry = D.Entry(1L, D.Source.PROFILE, D.Level.ERROR, D.Event.PROFILE_FAILED, context.detail)
            assertEquals(entry, D.Entry.parse(entry.line()))
            assertNull(D.Entry.parse(entry.line().replace("|PROFILE|", "|NETWORK|")))
            assertNull(D.Entry.parse(entry.line().replace("|ERROR|", "|INFO|")))
        }
    }

    @Test fun legacyAndMalformedRowsCannotInventContext() {
        for (value in listOf(null, 0, 999)) {
            val entry = D.Entry(1L, D.Source.PROFILE, D.Level.ERROR, D.Event.PROFILE_FAILED, value)
            assertEquals(entry, D.Entry.parse(entry.line()))
            assertNull(ProfileLoadFailure.fromDetail(value))
        }
        for (value in listOf(-1, 1000, 16384, Int.MAX_VALUE,
            ProfileLoadFailure(S.ACTIVE_LOOKUP, R.UNKNOWN).detail + 63)) {
            assertNull(ProfileLoadFailure.fromDetail(value))
            assertNull(D.Entry.parse("1|PROFILE|ERROR|PROFILE_FAILED|" + value))
        }
    }

    @Test fun onlyExactKnownReasonsAndNoSecretText() {
        assertEquals(R.DNS_NAMESERVER, R.fromReason("subscription:rust:dns:nameserver"))
        assertEquals(R.STORAGE_RECOVERY, R.fromReason("subscription:storage:recovery"))
        val private = "fixture-private.example/?password=fixture-secret"
        for (raw in listOf(null, "", private, "subscription:rust:dns:nameserver " + private,
            "subscription:rust:dns:unknown-field", "vpn:rust:profile-selection" + private)) {
            val context = ProfileLoadFailure(S.RUST_POLICY_NATIVE_PREPARE, R.fromReason(raw))
            assertEquals(R.UNKNOWN, context.reason)
            assertFalse(context.diagnosticText.contains("fixture-"))
            assertFalse(D.Entry(1L, D.Source.PROFILE, D.Level.ERROR, D.Event.PROFILE_FAILED,
                context.detail).line().contains("fixture-"))
        }
    }
}
