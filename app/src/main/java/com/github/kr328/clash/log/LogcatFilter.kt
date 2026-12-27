package com.github.kr328.clash.log

import android.content.Context
import com.github.kr328.clash.core.model.LogMessage
import com.github.kr328.clash.common.log.LogPrivacy
import com.github.kr328.clash.design.util.format
import java.io.BufferedWriter
import java.io.Writer
import java.util.*

class LogcatFilter(output: Writer, private val context: Context, private val includeDate: Boolean = false) : BufferedWriter(output) {
    fun writeHeader(time: Date) {
        appendLine("# Capture on ${time.format(context)}")
    }

    fun writeMessage(message: LogMessage) {
        val time = message.time.format(context, includeDate = includeDate)
        val level = message.level.name

        appendLine(FORMAT.format(time, level, LogPrivacy.redact(message.message)))
    }

    companion object {
        private const val FORMAT = "%12s %7s: %s"
    }
}