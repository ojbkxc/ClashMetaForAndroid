package com.github.kr328.clash.common.log

/** Bounded exception identity and code locations; never read Throwable.message or thread names. */
object CrashSummary {
    private fun safeIdentifier(value: String): String = value.take(160)
        .map { c -> if (c in 'a'..'z' || c in 'A'..'Z' || c in '0'..'9' || c in "_.$<>-") c else '_' }
        .joinToString("").ifEmpty { "unknown" }

    fun format(error: Throwable): String = buildString {
        val visited = java.util.Collections.newSetFromMap(java.util.IdentityHashMap<Throwable, Boolean>())
        var cause: Throwable? = error
        repeat(4) { index ->
            val current = cause ?: return@buildString
            if (!visited.add(current)) return@buildString
            appendLine((if (index == 0) "Exception: " else "Caused by: ") + safeIdentifier(current.javaClass.name))
            current.stackTrace.take(24).forEach { frame ->
                appendLine("  at ${safeIdentifier(frame.className)}.${safeIdentifier(frame.methodName)}:${frame.lineNumber}")
            }
            cause = current.cause
        }
    }
}
