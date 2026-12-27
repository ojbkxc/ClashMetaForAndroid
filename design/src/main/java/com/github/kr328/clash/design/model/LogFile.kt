package com.github.kr328.clash.design.model

import java.util.*

data class LogFile(val fileName: String, val date: Date) {
    companion object {
        private val REGEX_FILE = Regex("clash-(\\d+)\\.log")
        private val MANAGED_FILE = Regex("clash-capture-(\\d+)-(\\d+)\\.log")
        private const val FORMAT_FILE_NAME = "clash-%d.log"

        fun parseFromFileName(fileName: String): LogFile? {
            return (REGEX_FILE.matchEntire(fileName) ?: MANAGED_FILE.matchEntire(fileName))?.run {
                groupValues[1].toLongOrNull()?.let { LogFile(fileName, Date(it)) }
            }
        }

        fun isManaged(fileName: String): Boolean = MANAGED_FILE.matches(fileName)
        fun generateManaged(timestamp: Long, sequence: Int): LogFile =
            LogFile("clash-capture-$timestamp-$sequence.log", Date(timestamp))

        fun generate(): LogFile {
            val current = Date()
            val fileName = FORMAT_FILE_NAME.format(current.time)

            return LogFile(fileName, current)
        }
    }
}