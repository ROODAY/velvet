package app.velvettasks.android

import android.app.AlarmManager
import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.os.Build
import io.flutter.embedding.engine.plugins.FlutterPlugin
import io.flutter.plugin.common.MethodCall
import io.flutter.plugin.common.MethodChannel

/** See velvet_android.dart. */
class VelvetAndroidPlugin : FlutterPlugin, MethodChannel.MethodCallHandler {
    private lateinit var channel: MethodChannel
    private lateinit var context: Context

    override fun onAttachedToEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        context = binding.applicationContext
        channel = MethodChannel(binding.binaryMessenger, "app.velvettasks/android")
        channel.setMethodCallHandler(this)
        channels += channel
    }

    override fun onDetachedFromEngine(binding: FlutterPlugin.FlutterPluginBinding) {
        channel.setMethodCallHandler(null)
        channels -= channel
    }

    override fun onMethodCall(call: MethodCall, result: MethodChannel.Result) {
        when (call.method) {
            "replanAt" -> {
                replanAt(call.argument<Number>("at")?.toLong())
                result.success(null)
            }
            "refreshWidgets" -> {
                refreshWidgets(context)
                result.success(null)
            }
            "widgetTaps" -> result.success(WidgetTaps.pending(context).toList())
            "widgetTapDone" -> {
                call.argument<String>("key")?.let { WidgetTaps.done(context, it) }
                refreshWidgets(context)
                result.success(null)
            }
            "takeOpened" -> {
                result.success(opened)
                opened = null
            }
            else -> result.notImplemented()
        }
    }

    private fun replanAt(at: Long?) {
        val alarms = context.getSystemService(Context.ALARM_SERVICE) as AlarmManager
        val intent = PendingIntent.getBroadcast(
            context, 0, Intent(ACTION_REPLAN).setPackage(context.packageName),
            PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE,
        )
        when {
            at == null -> alarms.cancel(intent)
            Build.VERSION.SDK_INT < Build.VERSION_CODES.S || alarms.canScheduleExactAlarms() ->
                alarms.setExactAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, intent)
            else -> alarms.setAndAllowWhileIdle(AlarmManager.RTC_WAKEUP, at, intent)
        }
    }

    companion object {
        const val ACTION_REPLAN = "app.velvettasks.REPLAN"

        /** Every engine's channel: the app's is the one that listens for "opened". Main thread. */
        private val channels = mutableSetOf<MethodChannel>()
        private var opened: String? = null

        /** A widget tap that opens the app: kept until Dart takes it. Main thread. */
        fun open(link: String) {
            opened = link
            channels.forEach { it.invokeMethod("opened", null) }
        }

        /** Has every placed widget of the app draw itself again. */
        fun refreshWidgets(context: Context) {
            val manager = AppWidgetManager.getInstance(context) ?: return
            for (info in manager.getInstalledProvidersForPackage(context.packageName, null)) {
                val ids = manager.getAppWidgetIds(info.provider)
                if (ids.isEmpty()) continue
                context.sendBroadcast(
                    Intent(AppWidgetManager.ACTION_APPWIDGET_UPDATE)
                        .setComponent(info.provider)
                        .putExtra(AppWidgetManager.EXTRA_APPWIDGET_IDS, ids),
                )
            }
        }
    }
}
