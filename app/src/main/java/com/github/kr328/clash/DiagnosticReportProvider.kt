package com.github.kr328.clash

import androidx.core.content.FileProvider

/** Separate scoped provider; raw capture files and updater cache are not addressable here. */
class DiagnosticReportProvider : FileProvider()
