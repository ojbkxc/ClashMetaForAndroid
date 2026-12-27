package com.github.kr328.clash

import com.github.kr328.clash.design.model.HomeWalletBalance
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

class HomeWalletBalanceTest {
    @Test fun verifiedZeroAndUnknownAreNotTheSame() {
        assertNull(HomeWalletBalance.amountText(null))
        assertNull(HomeWalletBalance.amountText(-1))
        assertEquals("¥0.00", HomeWalletBalance.amountText(0))
    }

    @Test fun amountIsExactFenNotRoundedFloatingPoint() {
        assertEquals("¥0.01", HomeWalletBalance.amountText(1))
        assertEquals("¥1234.56", HomeWalletBalance.amountText(123456))
        assertEquals("¥21474836.47", HomeWalletBalance.amountText(Int.MAX_VALUE))
    }
}
