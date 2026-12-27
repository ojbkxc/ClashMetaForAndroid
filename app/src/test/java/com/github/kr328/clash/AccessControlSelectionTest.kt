package com.github.kr328.clash

import org.junit.Assert.*
import org.junit.Test

class AccessControlSelectionTest {
    private val hidden = "system.hidden"
    private val visible = setOf("one.app", "two.app")

    @Test fun bulkActionsNeverDiscardFilteredOutPackages() {
        val selected = mutableSetOf(hidden, "one.app")
        AccessControlSelection.edit(selected, visible, AccessControlSelection.Edit.Invert)
        assertEquals(setOf(hidden, "two.app"), selected)
        AccessControlSelection.edit(selected, visible, AccessControlSelection.Edit.All)
        assertEquals(visible + hidden, selected)
        AccessControlSelection.edit(selected, visible, AccessControlSelection.Edit.None)
        assertEquals(setOf(hidden), selected)
    }

    @Test fun arbitraryClipboardNeverClearsPolicy() {
        for (text in listOf(null, "", "  ", "https://example.org", "missing.app")) {
            val selected = mutableSetOf(hidden, "one.app")
            assertFalse(AccessControlSelection.importText(selected, visible, text))
            assertEquals(setOf(hidden, "one.app"), selected)
        }
    }

    @Test fun clipboardImportReplacesOnlyVisibleScopeAndHandlesWindowsNewlines() {
        val selected = mutableSetOf(hidden, "one.app")
        assertTrue(AccessControlSelection.importText(selected, visible, "  two.app\r\nmissing.app\r\ntwo.app "))
        assertEquals(setOf(hidden, "two.app"), selected)
    }

    @Test fun staleEditorDoesNotClobberEditsFromAnotherWindow() {
        val initial = setOf("one.app", hidden)
        val latest = setOf(hidden, "another.app")
        assertEquals(latest, AccessControlSelection.merge(initial, initial, latest))
        assertEquals(setOf("another.app", "two.app"), AccessControlSelection.merge(initial, setOf("one.app", "two.app"), latest))
    }
}
