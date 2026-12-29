package com.github.kr328.clash.v2board

import org.junit.Assert.*
import org.junit.Test

class AccountProfileBindingTest {
    private val id = "00000000-0000-0000-0000-000000000001"

    @Test fun legacyUuidOnlyIsNotConfirmedAndSourceEditIsNeverEquivalent() {
        assertNull(AccountProfileBinding.read(id, ""))
        val binding = AccountProfileBinding.confirmed(id,"https://fixture.invalid/sub?token=a")!!
        assertTrue(binding.matches(id,"https://fixture.invalid/sub?token=a"))
        assertFalse(binding.matches(id,"https://fixture.invalid/sub?token=b"))
        assertFalse(binding.matches("00000000-0000-0000-0000-000000000002","https://fixture.invalid/sub?token=a"))
        assertFalse(binding.toString().contains("fixture"))
        assertEquals(64,binding.sourceSha256.length)
    }

    @Test fun issuerAndAccountAreScopedTogether() {
        val a = AccountProfileBinding.accountKey("https://front.invalid","https://api.invalid","Account@fixture.invalid")
        assertEquals(a, AccountProfileBinding.accountKey("https://front.invalid","https://api.invalid","account@fixture.invalid"))
        assertNotEquals(a,AccountProfileBinding.accountKey("https://front.invalid","https://other.invalid","account@fixture.invalid"))
        assertNotEquals(a,AccountProfileBinding.accountKey("https://front.invalid","https://api.invalid","second@fixture.invalid"))
        assertNull(AccountProfileBinding.accountKey("https://front.invalid","https://api.invalid",""))
    }
}
