package app.velvettasks

import android.app.Activity
import android.app.AlertDialog
import android.appwidget.AppWidgetManager
import android.content.Intent
import android.os.Bundle
import app.velvettasks.android.VelvetAndroidPlugin

/** Chooses a List widget's list: when it is placed, and from its header. */
class WidgetListActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val widget = intent.getIntExtra(
            AppWidgetManager.EXTRA_APPWIDGET_ID, AppWidgetManager.INVALID_APPWIDGET_ID,
        )
        val result = Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widget)
        // Leaving the chooser while placing the widget doesn't place it.
        setResult(RESULT_CANCELED, result)
        if (widget == AppWidgetManager.INVALID_APPWIDGET_ID) return finish()
        val lists = WidgetData.read(this)?.lists
        if (lists.isNullOrEmpty()) {
            // Nothing to choose from: the widget says "Open Velvet".
            setResult(RESULT_OK, result)
            return finish()
        }
        val current = WidgetPrefs.list(this, widget)
        AlertDialog.Builder(this)
            .setTitle("Choose a list")
            .setSingleChoiceItems(
                lists.map { it.name }.toTypedArray(),
                lists.indexOfFirst { it.id == current },
            ) { dialog, i ->
                WidgetPrefs.setList(this, widget, lists[i].id)
                VelvetAndroidPlugin.refreshWidgets(applicationContext)
                setResult(RESULT_OK, result)
                dialog.dismiss()
            }
            .setNegativeButton(android.R.string.cancel, null)
            .setOnDismissListener { finish() }
            .show()
    }
}
