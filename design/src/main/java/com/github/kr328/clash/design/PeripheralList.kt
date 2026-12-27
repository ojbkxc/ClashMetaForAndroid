package com.github.kr328.clash.design

import androidx.appcompat.content.res.AppCompatResources
import androidx.recyclerview.widget.DividerItemDecoration
import androidx.recyclerview.widget.RecyclerView

/** Unobtrusive, direction-neutral separators for peripheral lists. */
internal fun RecyclerView.usePeripheralDividers() {
    val divider = AppCompatResources.getDrawable(context, R.drawable.peripheral_gpt_divider) ?: return
    addItemDecoration(DividerItemDecoration(context, DividerItemDecoration.VERTICAL).apply {
        setDrawable(divider)
    })
}
