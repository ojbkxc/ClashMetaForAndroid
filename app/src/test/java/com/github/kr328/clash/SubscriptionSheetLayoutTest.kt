package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class SubscriptionSheetLayoutTest {
    @Test fun secondaryActionsStackOnNarrowOrLargeFontScreens() {
        assertFalse(SubscriptionSheetLayout.stackSecondary(320f, 1f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(240f, 1f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(320f, 1.5f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(Float.NaN, 1f))
    }
    @Test fun typicalPhoneShowsPasteBesideLink() {
        assertFalse(SubscriptionSheetLayout.stackPaste(320f, 80f, 1f))
    }

    @Test fun narrowWindowOrLongLocalizedButtonStacksInsteadOfClipping() {
        assertTrue(SubscriptionSheetLayout.stackPaste(250f, 80f, 1f))
        assertTrue(SubscriptionSheetLayout.stackPaste(320f, 150f, 1f))
    }

    @Test fun increasedFontAndUnmeasuredStateUseSafeVerticalLayout() {
        assertTrue(SubscriptionSheetLayout.stackPaste(320f, 80f, 1.5f))
        assertTrue(SubscriptionSheetLayout.stackPaste(0f, 0f, 1f))
        assertTrue(SubscriptionSheetLayout.stackPaste(Float.NaN, 80f, 1f))
    }
}
