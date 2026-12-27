package com.github.kr328.clash.v2board

import org.junit.Assert.assertEquals
import org.junit.Test

class PanelResponseKindTest {
    @Test fun http200HtmlIsNeverJsonEvenWithMisleadingHeader() {
        for (body in listOf("<!DOCTYPE html><html>", " \n<html>Login", "\uFEFF\n <script>")) {
            assertEquals(PanelResponseKind.HtmlPage, PanelResponseKind.classify("application/json", body))
        }
        assertEquals(PanelResponseKind.HtmlPage, PanelResponseKind.classify("text/html; charset=utf-8", "{\"data\":{}}"))
    }
    @Test fun balanceDoesNotTurnMissingInvalidOrOverflowIntoZero() {
        assertEquals(0, PanelResponseKind.balance(0))
        assertEquals(123, PanelResponseKind.balance("123"))
        for (bad in listOf(null, "", "-1", -1, "2147483648", 1.5, true))
            assertEquals(null, PanelResponseKind.balance(bad))
    }
    @Test fun onlyJsonObjectCandidatesProceedToEnvelopeValidation() {
        assertEquals(PanelResponseKind.JsonObject, PanelResponseKind.classify("application/json; charset=utf-8", "{\"data\":{}}"))
        assertEquals(PanelResponseKind.JsonObject, PanelResponseKind.classify(null, " \uFEFF{\"data\":{}}"))
        for (body in listOf("", "[]", "null", "upstream unavailable", "\"{\\\"data\\\":{}}\""))
            assertEquals(PanelResponseKind.Invalid, PanelResponseKind.classify("text/plain", body))
    }
}
