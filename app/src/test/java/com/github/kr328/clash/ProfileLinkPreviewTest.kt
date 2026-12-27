package com.github.kr328.clash

import com.github.kr328.clash.design.ProfileLinkPreview
import org.junit.Assert.*
import org.junit.Test

class ProfileLinkPreviewTest {
    @Test fun previewNeverContainsSubscriptionCredentials() {
        assertEquals("example.test", ProfileLinkPreview.host("https://example.test/abc?token=fixture#secret"))
        assertEquals("example.test", ProfileLinkPreview.host("https://user:secret@example.test/private"))
        assertNull(ProfileLinkPreview.host("file:///private/token"))
        assertNull(ProfileLinkPreview.host("not a valid URI token"))
        assertNull(ProfileLinkPreview.host(null))
    }
}
