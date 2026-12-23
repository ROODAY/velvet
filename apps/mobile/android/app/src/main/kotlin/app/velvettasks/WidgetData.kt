package app.velvettasks

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject
import java.io.File
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.time.format.DateTimeFormatter
import java.time.format.TextStyle
import java.time.temporal.ChronoUnit
import java.util.Locale

/** What `home_widgets.dart` wrote: every list, Starred and the agenda. */
class WidgetData(private val json: JSONObject) {
    class Row(private val o: JSONObject) {
        val id: String = o.getString("id")
        val key: String = o.getString("key")
        val title: String = o.getString("title")
        val sub = o.optBoolean("sub")
        val star = o.optBoolean("star")
        val repeat = o.optBoolean("repeat")
        val nag = o.optBoolean("nag")

        /** As stored: H, M, L or one of the user's own. Not in an older version's file. */
        val priority: String? = if (o.has("priority")) o.getString("priority") else null
        val tags: List<String> =
            o.optJSONArray("tags")?.let { t -> (0 until t.length()).map { t.getString(it) } } ?: emptyList()

        /** The first of its priority, in a list sorted by it. */
        val head = o.optBoolean("head")
        val at: Instant? = if (o.has("at")) Instant.ofEpochMilli(o.getLong("at")) else null
        val day: LocalDate? = date("day")
        val due: LocalDate? = date("due")

        /** The agenda's: the day it is on, whether for its deadline, and its list. */
        val on: LocalDate? = date("on")
        val deadline = o.optBoolean("deadline")
        val list: String = o.optString("list")

        private fun date(k: String): LocalDate? =
            if (o.has(k)) runCatching { LocalDate.parse(o.getString(k)) }.getOrNull() else null
    }

    class TaskList(val id: String, val name: String, val rows: List<Row>, val more: Boolean)

    val lists: List<TaskList> = json.getJSONArray("lists").objects().map { list(it) }
    val agenda: TaskList = list(json.getJSONObject("agenda"))

    private fun list(o: JSONObject) = TaskList(
        o.optString("id"), o.optString("name"),
        o.getJSONArray("rows").objects().map { Row(it) }, o.optBoolean("more"),
    )

    private fun JSONArray.objects() = (0 until length()).map { getJSONObject(it) }

    companion object {
        private fun file(context: Context) = File(context.filesDir, "widgets.json")

        /** Whether the device holds data: false on Welcome. */
        fun exists(context: Context): Boolean = file(context).exists()

        /** Null when the device holds no data (or none was written yet). */
        fun read(context: Context): WidgetData? = try {
            WidgetData(JSONObject(file(context).readText()))
        } catch (e: Exception) {
            null
        }
    }
}

/** The app's labels (date_labels.dart), for the day the widget is drawn on. */
object WidgetLabels {
    private val en = Locale.US
    private val short = DateTimeFormatter.ofPattern("EEE, MMM d", en)
    private val long = DateTimeFormatter.ofPattern("MMM d, yyyy", en)
    private val clock = DateTimeFormatter.ofPattern("h:mm a", en)

    fun day(d: LocalDate, today: LocalDate): String = when (val n = ChronoUnit.DAYS.between(today, d)) {
        0L -> "Today"
        1L -> "Tomorrow"
        -1L -> "Yesterday"
        in 2L..6L -> d.dayOfWeek.getDisplayName(TextStyle.FULL, en)
        else -> if (d.year == today.year) d.format(short) else d.format(long)
    }

    /** By the value: one of the user's own is its own text, whatever it says. */
    fun priority(p: String?): String = when (p) {
        null -> "No priority"
        "H" -> "High"
        "M" -> "Medium"
        "L" -> "Low"
        else -> p
    }

    fun time(at: Instant): String = at.atZone(ZoneId.systemDefault()).format(clock)

    fun whenLabel(r: WidgetData.Row, today: LocalDate): String? {
        val d = r.at?.atZone(ZoneId.systemDefault())?.toLocalDate() ?: r.day ?: return null
        return listOfNotNull(day(d, today), r.at?.let { time(it) }).joinToString(", ")
    }

    fun due(d: LocalDate, today: LocalDate): String {
        val l = day(d, today)
        return "Due " + if (l == "Today" || l == "Tomorrow" || l == "Yesterday") l.lowercase(en) else l
    }

    /** With the year when it isn't this one. */
    fun month(d: LocalDate, today: LocalDate): String {
        val name = d.month.getDisplayName(TextStyle.FULL, en)
        return if (d.year == today.year) name else "$name ${d.year}"
    }

    fun weekday(d: LocalDate): String = d.dayOfWeek.getDisplayName(TextStyle.SHORT, en)
}
