package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeProxyScope
import org.junit.Assert.*
import org.junit.Test

class HomeProxyScopeTest {
    @Test fun disconnectedShowsConfiguredNextStartNotLastService() {
        assertEquals(HomeProxyScope.Local, HomeProxyScope.resolve(false, false, true))
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(false, true, false))
    }

    @Test fun readyOwnerTakesPrecedenceOverSavedSwitch() {
        assertEquals(HomeProxyScope.Local, HomeProxyScope.resolve(true, true, false))
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(true, false, true))
    }

    @Test fun unknownOwnerNeverGuessesVpnFromSettings() {
        assertEquals(HomeProxyScope.Unknown, HomeProxyScope.resolve(true, true, null))
        assertEquals(HomeProxyScope.Unknown, HomeProxyScope.resolve(true, false, null))
    }
}
