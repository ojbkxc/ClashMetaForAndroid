package com.github.kr328.clash.log

import com.github.kr328.clash.common.log.DiagnosticJournal

/** Compatibility helper: never reads system-wide logcat or another app's records. */
object SystemLogcat {
    fun dumpCrash(): String = DiagnosticJournal.snapshot().takeLast(100).joinToString("\n") { it.line() }
}
