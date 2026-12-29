package com.github.kr328.clash

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Assert.assertFalse
import org.junit.Test

class PanelIsolationInitializerTest {
    private class Fixture {
        val calls = mutableListOf<String>()
        var supported = true
        var saved: String? = null
        var prepare = true
        var configureFails = false
        var commit = true
        var throwInFeature = false
        var throwInStorage = false

        fun attach(bound: Boolean = true) = PanelIsolationInitializer.attach(
            bound = bound,
            supportsProfile = {
                calls += "feature"
                if (throwInFeature) error("provider exception with possible details")
                supported
            },
            prepareStorage = { calls += "prepare"; prepare },
            savedProfile = {
                calls += "read"
                if (throwInStorage) error("storage failure")
                saved
            },
            allocateProfile = { calls += "allocate"; "new-private-jar" },
            configureProfile = {
                calls += "configure:$it"
                if (configureFails) error("provider exception")
            },
            persistProfile = { calls += "persist:$it"; commit },
            retireUncommitted = { calls += "retire:$it" },
        )
    }

    @Test fun unboundPairNeverProbesOrCreatesStorage() {
        val fixture = Fixture()
        assertEquals(PanelWebViewStatus.UNBOUND_PAIR, fixture.attach(false).status)
        assertEquals(emptyList<String>(), fixture.calls)
    }

    @Test fun unsupportedMultiProfileNeverTouchesStorageOrProfile() {
        val fixture = Fixture().apply { supported = false }
        val result = fixture.attach()
        assertEquals(PanelWebViewStatus.MULTI_PROFILE_UNSUPPORTED, result.status)
        assertNull(result.profile)
        assertEquals(listOf("feature"), fixture.calls)
    }

    @Test fun runtimeFeatureErrorIsNotMisrepresentedAsUnsupported() {
        val fixture = Fixture().apply { throwInFeature = true }
        val result = fixture.attach()
        assertEquals(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED, result.status)
        assertNull(result.profile)
        assertEquals(listOf("feature"), fixture.calls)
    }

    @Test fun storageErrorsCannotAllocateOrConfigureDefaultProfile() {
        val stale = Fixture().apply { prepare = false }
        assertEquals(PanelWebViewStatus.ISOLATION_STORAGE_FAILED, stale.attach().status)
        assertEquals(listOf("feature", "prepare"), stale.calls)
        val read = Fixture().apply { throwInStorage = true }
        assertEquals(PanelWebViewStatus.ISOLATION_STORAGE_FAILED, read.attach().status)
        assertEquals(listOf("feature", "prepare", "read"), read.calls)
    }

    @Test fun newlyAllocatedProfileIsConfiguredBeforeActivation() {
        val fixture = Fixture()
        val result = fixture.attach()
        assertEquals(PanelWebViewStatus.READY, result.status)
        assertEquals("new-private-jar", result.profile)
        assertEquals(listOf("feature", "prepare", "read", "allocate", "configure:new-private-jar", "persist:new-private-jar"), fixture.calls)
    }

    @Test fun failedInitializationDoesNotPersistAndRetiresNewJar() {
        val fixture = Fixture().apply { configureFails = true }
        val result = fixture.attach()
        assertEquals(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED, result.status)
        assertNull(result.profile)
        assertEquals(listOf("feature", "prepare", "read", "allocate", "configure:new-private-jar", "retire:new-private-jar"), fixture.calls)
    }

    @Test fun failedCommitNeverAuthorizesLoginAndRetiresUncommittedJar() {
        val fixture = Fixture().apply { commit = false }
        val result = fixture.attach()
        assertEquals(PanelWebViewStatus.ISOLATION_STORAGE_FAILED, result.status)
        assertNull(result.profile)
        assertEquals(listOf("feature", "prepare", "read", "allocate", "configure:new-private-jar", "persist:new-private-jar", "retire:new-private-jar"), fixture.calls)
    }

    @Test fun existingVerifiedMappingMustStillConfigureSuccessfully() {
        val fixture = Fixture().apply { saved = "previous-private-jar" }
        assertEquals("previous-private-jar", fixture.attach().profile)
        assertEquals(listOf("feature", "prepare", "read", "configure:previous-private-jar"), fixture.calls)
        val broken = Fixture().apply { saved = "previous-private-jar"; configureFails = true }
        val failed = broken.attach()
        assertEquals(PanelWebViewStatus.ISOLATION_INITIALIZATION_FAILED, failed.status)
        assertNull(failed.profile)
        assertEquals(listOf("feature", "prepare", "read", "configure:previous-private-jar"), broken.calls)
    }

    @Test fun loginBridgeCapabilityIsIndependentAndRequiresIsolation() {
        assertEquals(PanelWebViewStatus.MULTI_PROFILE_UNSUPPORTED,
            PanelIsolationInitializer.loginStatus(PanelWebViewStatus.MULTI_PROFILE_UNSUPPORTED) { error("must not query") })
        assertEquals(PanelWebViewStatus.WEB_MESSAGE_LISTENER_UNSUPPORTED,
            PanelIsolationInitializer.loginStatus(PanelWebViewStatus.READY) { false })
        assertEquals(PanelWebViewStatus.BRIDGE_INITIALIZATION_FAILED,
            PanelIsolationInitializer.loginStatus(PanelWebViewStatus.READY) { error("listener query failed") })
        assertEquals(PanelWebViewStatus.READY,
            PanelIsolationInitializer.loginStatus(PanelWebViewStatus.READY) { true })
    }

    @Test fun nativeLoginRetirementLeaseIsNotCrossPairOrWildcard() {
        val existing = NativeLoginBrowserSnapshot("pair-a", "private-old")
        assertTrue(existing.matches("pair-a", "private-old"))
        assertFalse(existing.matches("pair-b", "private-old"))
        assertFalse(existing.matches("pair-a", "private-new"))
        assertFalse(existing.matches("pair-a", null))
        val missing = NativeLoginBrowserSnapshot("pair-a", null)
        assertTrue(missing.matches("pair-a", null))
        assertFalse(missing.matches("pair-a", "private-new"))
        assertEquals("NativeLoginBrowserSnapshot(redacted)", existing.toString())
    }
}
