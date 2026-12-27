package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.design.model.LogFile
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.util.logsDir
import java.io.BufferedReader
import java.io.FileReader
import java.util.*

class LogcatReader(context: Context, file: LogFile) : AutoCloseable {
    private val reader = BufferedReader(FileReader(context.logsDir.resolve(file.fileName)))

    override fun close() {
        reader.close()
    }

    fun readAll(): List<LogMessage> {
        var lastTime = Date(0)
        return reader.lineSequence()
            .map { it.trim() }
            .filter { it.isNotBlank() && !it.startsWith("#") }
            .map { it.split(":", limit = 3) }
            .map {
                val time = it[0].toLongOrNull()?.let { Date(it) } ?: lastTime
                val logMessage = if (it.size == 3 && it[0].toLongOrNull() != null) {
                    LogMessage(
                        time = time,
                        level = runCatching { LogMessage.Level.valueOf(it[1]) }.getOrDefault(LogMessage.Level.Warning),
                        message = LogPrivacy.redact(it[2])
                    )
                } else {
                    LogMessage(
                        time = time,
                        level = LogMessage.Level.Warning, // or any default level
                        message = LogPrivacy.redact(it.joinToString(":"))
                    )
                }
                lastTime = time
                logMessage
            }
            .toList()
    }
}