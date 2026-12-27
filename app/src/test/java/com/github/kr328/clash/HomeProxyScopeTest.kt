package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeProxyScope
import org.junit.Assert.*
import org.junit.Test

class HomeProxyScopeTest {
    @Test fun everyNewConnectionUsesTunRegardlessOfOldService() {
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(false, true))
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(false, false))
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(false, null))
    }

    @Test fun actualLegacyServiceDoesNotLookLikeAVpn() {
        assertEquals(HomeProxyScope.Local, HomeProxyScope.resolve(true, false))
        assertEquals(HomeProxyScope.Tun, HomeProxyScope.resolve(true, true))
    }

    @Test fun unknownOwnerNeverGuessesVpnFromFixedStartPolicy() {
        assertEquals(HomeProxyScope.Unknown, HomeProxyScope.resolve(true, null))
    }
}
