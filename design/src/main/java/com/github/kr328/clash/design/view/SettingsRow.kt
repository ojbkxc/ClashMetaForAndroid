package com.github.kr328.clash.design.view

import android.content.Context
import android.content.res.ColorStateList
import android.util.AttributeSet
import android.view.View
import android.widget.Button
import android.widget.FrameLayout
import androidx.core.view.ViewCompat
import com.github.kr328.clash.design.R
import com.github.kr328.clash.design.databinding.ComponentSettingsRowBinding
import com.github.kr328.clash.design.util.layoutInflater
import com.github.kr328.clash.design.util.resolveThemedColor

/** A single keyboard/touch target with optional body text and a directional affordance. */
class SettingsRow @JvmOverloads constructor(
    context: Context,
    attrs: AttributeSet? = null,
    defStyleAttr: Int = 0,
) : FrameLayout(context, attrs, defStyleAttr) {
    private val binding = ComponentSettingsRowBinding.inflate(context.layoutInflater, this, true)

    var title: CharSequence?
        get() = binding.title.text
        set(value) {
            binding.title.text = value
        }

    init {
        val attributes = context.obtainStyledAttributes(attrs, R.styleable.ActionLabel, defStyleAttr, 0)
        try {
            binding.icon.setImageDrawable(attributes.getDrawable(R.styleable.ActionLabel_icon))
            binding.icon.imageTintList = ColorStateList.valueOf(
                context.resolveThemedColor(com.google.android.material.R.attr.colorOnSurface),
            )
            title = attributes.getText(R.styleable.ActionLabel_text)
            binding.hint.text = attributes.getText(R.styleable.ActionLabel_subtext)
            binding.hint.visibility = if (binding.hint.text.isNullOrBlank()) View.GONE else View.VISIBLE
        } finally {
            attributes.recycle()
        }
    }

    override fun getAccessibilityClassName(): CharSequence = Button::class.java.name

    fun setDisclosure(expanded: Boolean) {
        binding.chevron.setImageResource(R.drawable.ic_settings_disclosure)
        binding.chevron.rotation = if (expanded) 180f else 0f
        ViewCompat.setStateDescription(this, context.getString(
            if (expanded) R.string.local_purpose_section_expanded else R.string.local_purpose_section_collapsed
        ))
    }
}
