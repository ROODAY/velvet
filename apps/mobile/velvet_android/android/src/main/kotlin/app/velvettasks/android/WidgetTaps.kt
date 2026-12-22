package app.velvettasks.android

import android.content.Context

/**
 * The completions tapped in a widget that Dart has not dealt with yet. Their
 * rows show as done, and tapping one again does nothing. A key is the task and
 * its occurrence (`home_widgets.dart`).
 */
object WidgetTaps {
    private fun prefs(context: Context) =
        context.getSharedPreferences("widget_taps", Context.MODE_PRIVATE)

    fun pending(context: Context): Set<String> = prefs(context).all.keys.toSet()

    /** Records [key]; false when it already was. Written before it returns. */
    fun add(context: Context, key: String): Boolean {
        val p = prefs(context)
        if (p.contains(key)) return false
        return p.edit().putBoolean(key, true).commit()
    }

    fun done(context: Context, key: String) {
        prefs(context).edit().remove(key).commit()
    }
}
