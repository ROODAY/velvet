package app.velvettasks

import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import io.flutter.embedding.engine.FlutterEngine
import org.unifiedpush.android.connector.data.PushMessage
import org.unifiedpush.flutter.connector.Plugin
import org.unifiedpush.flutter.connector.UnifiedPushService

/**
 * Which Flutter engines can take a push in this process.
 *
 * The unifiedpush plugin (3.4.1) starts its background engine (the default
 * Dart `main` with `--unifiedpush-bg`) only when no `Plugin` instance was ever
 * created in the process. Any other engine (a WorkManager run, the
 * notification-action engine, an Activity that was closed while the process
 * stayed cached) leaves the count above zero, and from then on a push goes
 * into a flow nobody collects until the app is opened. [VelvetPushService]
 * fixes that using these flags.
 */
object PushEngines {
    /** The Activity's engine is alive: its Dart listens to pushes. */
    @Volatile
    var appEngine = false

    /**
     * A background engine was started and no app engine has come and gone
     * since. (A newer plugin instance takes the pushes over from older ones
     * for good, so once the app's engine has been and gone a new background
     * engine is needed.)
     */
    @Volatile
    var background = false

    /**
     * The background engine started last. A new one replaces it only after
     * the app's engine has taken the pushes over, so the old one collects
     * nothing any more; it is destroyed then (see [VelvetPushService]), so
     * open/close cycles of a cached process do not pile engines up.
     */
    var backgroundEngine: FlutterEngine? = null

    /** Background engines started and not destroyed yet (main thread). */
    var alive = 0
}

/**
 * The plugin's push service, starting the background engine whenever nothing
 * listens (see [PushEngines]), not only for the process's first plugin
 * instance. The manifest replaces the plugin's service with this one
 * (the plugin documents overriding it this way).
 *
 * Tied to unifiedpush_android 3.4.1: it repeats the plugin's `onCreate`
 * start-up for the cases it skips. Revisit it when the plugin is upgraded.
 */
class VelvetPushService : UnifiedPushService() {
    override fun onCreate() {
        startEngineIfNobodyListens()
        super.onCreate()
    }

    /**
     * The service can outlive the app's engine (the connector keeps it bound
     * for a few seconds), so a message may arrive without `onCreate` having
     * run since the engine went.
     */
    override fun onMessage(message: PushMessage, instance: String) {
        startEngineIfNobodyListens()
        super.onMessage(message, instance)
    }

    private fun startEngineIfNobodyListens() {
        if (Plugin.count != 0 && !PushEngines.appEngine && !PushEngines.background) {
            // What the plugin does itself when the count is zero.
            val registry = getEngine(this).plugins
            (registry.get(Plugin::class.java) as? Plugin)
                ?: Plugin().also { registry.add(it) }
        }
    }

    /**
     * Keeps one background engine. The previous one is destroyed right away,
     * on the main thread: it no longer collects pushes (a newer plugin
     * instance took them over), so no new sync starts in it; one that is
     * still running began before the app was opened and closed again, and its
     * sync goes on natively. What is lost is only that run's Dart tail
     * (replan), which the new engine's push repeats. Waiting for the app's
     * plugin to take over instead would cut a running sync just the same.
     */
    override fun getEngine(context: Context): FlutterEngine {
        PushEngines.background = true
        val engine = super.getEngine(context)
        val old = PushEngines.backgroundEngine
        PushEngines.backgroundEngine = engine
        Handler(Looper.getMainLooper()).post {
            PushEngines.alive++
            if (old != null) {
                old.destroy()
                PushEngines.alive--
            }
            Log.d(TAG, "background engines alive: ${PushEngines.alive}")
        }
        return engine
    }

    private companion object {
        const val TAG = "VelvetPush"
    }
}
