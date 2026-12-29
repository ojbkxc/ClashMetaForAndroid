package com.github.kr328.clash

import org.junit.Assert.*
import java.io.File
import org.junit.Test

class SubscriptionSheetLayoutTest {
    @Test fun secondaryActionsStackOnNarrowOrLargeFontScreens() {
        assertFalse(SubscriptionSheetLayout.stackSecondary(320f, 1f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(280f, 1f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(240f, 1f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(320f, 1.5f))
        assertTrue(SubscriptionSheetLayout.stackSecondary(Float.NaN, 1f))
    }
    @Test fun readableSheetGuttersFollowMeasuredWindow() {
        for (width in listOf(320f, 360f, 393f, 412f, 600f)) {
            assertEquals(20f, SubscriptionSheetLayout.horizontalInsetDp(width), 0.01f)
        }
        assertEquals(120f, SubscriptionSheetLayout.horizontalInsetDp(800f), 0.01f)
        assertEquals(20f, SubscriptionSheetLayout.horizontalInsetDp(Float.NaN), 0.01f)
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
    @Test fun autoNameFollowsDerivedHostWithoutReplacingUserEdits() {
        val title = SubscriptionDraftTitle()
        assertEquals("", title.suggestedText(null))
        assertEquals("example.org", title.suggestedText("example.org"))
        assertEquals("other.example", title.suggestedText("other.example"))
        title.onUserEdit()
        assertNull(title.suggestedText("provider.example"))
        assertNull(title.suggestedText(null))
    }

    @Test fun secureSheetRetainsPrimaryActionOutsideScrollContent() {
        val root = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val source = root.resolve("app/src/main/java/com/github/kr328/clash/CustomSubscriptionDialog.kt").readText()
        val body = source.substringAfter("val fields = LinearLayout").substringBefore("val dialog = AppBottomSheetDialog")
        val form = body.substringBefore("val container = LinearLayout")
        val footer = body.substringAfter("val container = LinearLayout")
        assertTrue(form.contains("addView(urlLayout"))
        assertTrue(form.contains("addView(extra)"))
        assertTrue(form.contains("addView(nameLayout)"))
        assertTrue(form.indexOf("addView(urlLayout") < form.indexOf("addView(nameLayout)"))
        val advanced = source.substringAfter("val extra = LinearLayout").substringBefore("val more = textButton")
        assertTrue(advanced.contains("visibility = View.GONE"))
        assertTrue(advanced.contains("addView(interval)"))
        assertFalse(advanced.contains("addView(nameLayout)"))
        assertFalse(form.contains("addView(importButton"))
        assertTrue(footer.contains("addView(scroll"))
        assertTrue(footer.contains("addView(importButton"))
        assertTrue(source.contains("FLAG_SECURE"))
        assertTrue(source.contains("SOFT_INPUT_ADJUST_RESIZE"))
        assertTrue(source.contains("WindowInsetsCompat.Type.ime()"))
        assertTrue(source.contains("IME_FLAG_NO_PERSONALIZED_LEARNING"))
        assertTrue(source.contains("IME_FLAG_NO_EXTRACT_UI"))
        val properties = root.resolve("design/src/main/java/com/github/kr328/clash/design/PropertiesDesign.kt").readText()
        assertTrue(properties.substringAfter("fun inputUrl()").substringBefore("fun inputInterval()").contains("secure = true"))
        val genericInput = root.resolve("design/src/main/java/com/github/kr328/clash/design/dialog/Input.kt").readText()
        assertTrue(genericInput.contains("secure: Boolean = false"))
        assertTrue(genericInput.contains("if (secure) dialog.window?.addFlags(WindowManager.LayoutParams.FLAG_SECURE)"))
    }
}
