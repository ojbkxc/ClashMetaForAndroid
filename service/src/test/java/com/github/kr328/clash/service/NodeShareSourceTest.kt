package com.github.kr328.clash.service

import com.github.kr328.clash.service.model.Profile
import org.junit.Assert.*
import org.junit.Test

class NodeShareSourceTest {
    @Test fun onlyActualLocalFileWithoutSubscriptionSourceQualifies() {
        assertTrue(isLocalNodeShareProfile(Profile.Type.File, ""))
        assertFalse(isLocalNodeShareProfile(Profile.Type.File, "https://example.invalid/sub"))
        assertFalse(isLocalNodeShareProfile(Profile.Type.Url, ""))
        assertFalse(isLocalNodeShareProfile(Profile.Type.Url, "https://example.invalid/sub"))
        assertFalse(isLocalNodeShareProfile(Profile.Type.External, ""))
    }
}
