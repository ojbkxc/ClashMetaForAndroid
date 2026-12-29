package com.github.kr328.clash.common.util

import java.net.URLEncoder
import org.junit.Assert.*
import org.junit.Test

class PastedSubscriptionLinkTest {
    @Test fun directAndKnownInstallerLinksPreserveExactHttpsSource() {
        val source = "https://sub.example:8443/path?token=a%2Bb%3D&format=fixture"
        val encoded = URLEncoder.encode(source, "UTF-8")
        assertEquals(source, normalizePastedSubscriptionLink("  $source  "))
        for (scheme in listOf("clash", "clashmeta", "flclash", "v2ray", "v2rayn", "v2rayng")) {
            assertEquals(source, normalizePastedSubscriptionLink("$scheme://install-config?url=$encoded&name=fixture"))
        }
    }

    @Test fun documentedRemoteProfileWrappers() {
        val source = "https://sub.example:8443/path?token=a%2Bb%3D&format=fixture"
        val encoded = URLEncoder.encode(source, "UTF-8")
        assertEquals(source, normalizePastedSubscriptionLink("sing-box://import-remote-profile?url=$encoded#Fixture"))
        assertEquals(source, normalizePastedSubscriptionLink("hiddify://install-sub?url=$encoded#Fixture"))
        assertEquals(source, normalizePastedSubscriptionLink("hiddify://import/$source#Fixture"))
        assertEquals(source, normalizePastedSubscriptionLink(source.replace("https://", "ssconf://") + "#Fixture"))
        assertNull(normalizePastedSubscriptionLink("hiddify://import/http://sub.example/key"))
        assertNull(normalizePastedSubscriptionLink("hiddify://import/https://sub.example/key #Fixture"))
        assertNull(normalizePastedSubscriptionLink("ssconf://sub.example/key #Fixture"))
        assertNull(normalizePastedSubscriptionLink("hiddify://import/vless://secret@sub.example"))
        assertNull(normalizePastedSubscriptionLink("ssconf://user:pass@sub.example/key"))
        assertNull(normalizePastedSubscriptionLink("sing-box://import-remote-profile?url=$encoded&url=$encoded"))
    }

    @Test fun rejectsUnsafeAmbiguousOrNestedLinks() {
        val target = URLEncoder.encode("https://sub.example/key", "UTF-8")
        val invalid = listOf("http://sub.example/key", "file:///private",
            "https://user:pass@sub.example/", "flclash://install-config?url=http%3A%2F%2Fsub.example",
            "flclash://install-config?url=$target&%75rl=$target",
            "flclash://user@install-config?url=$target",
            "flclash://install-config:443?url=$target",
            "flclash://install-config/other?url=$target",
            "flclash://install-config?url=$target#fragment",
            "flclash://install-config?url=$target&type=file", "other://install-config?url=$target",
            "flclash://install-config?url=clash%3A%2F%2Finstall-config%3Furl%3D$target",
            "flclash://install-config?url=https%3A%2F%2Fsub.example%2F%0Aother")
        for (link in invalid) assertNull(link, normalizePastedSubscriptionLink(link))
    }
}
