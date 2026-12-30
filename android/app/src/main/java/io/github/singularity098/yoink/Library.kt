package io.github.singularity098.yoink

import org.json.JSONArray
import org.json.JSONObject
import java.io.File

/** What Yoink last installed for an app (or saved, for one that is [AppEntry.downloadOnly]). */
data class Installed(
    /** The [Remote.key] installed: a different one is an update. */
    val key: String,
    /** The release tag or run, as shown. */
    val version: String,
    val fileName: String,
    val versionName: String,
    val versionCode: Long,
    val at: Long,
) {
    fun toJson(): JSONObject = JSONObject().put("key", key).put("version", version).put("file_name", fileName)
        .put("version_name", versionName).put("version_code", versionCode).put("at", at)

    companion object {
        fun fromJson(o: JSONObject?): Installed? = o?.let {
            Installed(
                it.optString("key"), it.optString("version"), it.optString("file_name"),
                it.optString("version_name"), it.optLong("version_code"), it.optLong("at"),
            )
        }
    }
}

/**
 * An app Yoink manages: one APK from one channel of one repository. The
 * desktop app's "several deployments" are several entries here (a phone
 * build from Releases and a dev build from Actions, say).
 */
data class AppEntry(
    val id: String,
    val owner: String,
    val repo: String,
    /** As shown: the repository's name, then the installed app's label. */
    val name: String,
    val channel: Channel,
    /** The release asset or Actions artifact, as a glob. */
    val pattern: String,
    /** The APK inside a zip (Actions artifacts, zipped releases), as a glob; empty: the likeliest. */
    val innerPattern: String = "",
    /** The Android package, once known (after the first install). Always empty with [downloadOnly]. */
    val packageName: String = "",
    val installed: Installed? = null,
    /** The newest build found by the last check. */
    val latest: Remote? = null,
    /** What went wrong in the last check, if anything. */
    val error: String = "",
    /** An install handed to Android and not yet confirmed (Yoink may be restarted meanwhile). */
    val pending: Installed? = null,
    /**
     * Which icon is shown: [ICON_AUTO] the installed app's own (the repository's
     * icon, or the owner's avatar, until it is installed), [ICON_REPO] the
     * repository's always, [ICON_CUSTOM] an image the user chose. The first two
     * follow the repository: its icon is fetched again now and then.
     */
    val icon: String = ICON_AUTO,
    /** When the icon was last fetched from the repository. */
    val iconAt: Long = 0,
    /** Another file was picked since the last install: the next build may be another package. */
    val repicked: Boolean = false,
    /** The group the user put it in (empty: none). */
    val group: String = "",
    /**
     * Its APK is saved to the APK folder and never installed: a watch's build, say.
     * [packageName] stays empty then: such an APK often has the same package as the
     * phone's app, which must not be taken for it (nor uninstalled with it).
     */
    val downloadOnly: Boolean = false,
    /**
     * The id of the app this is an additional download of (empty: an app of its own).
     * It is [downloadOnly], of the same repository, and shown on that app's card.
     */
    val parent: String = "",
) {
    val source get() = "$owner/$repo"
    /** What tells an additional download from the others: its file. */
    val fileLabel get() = innerPattern.ifEmpty { latest?.fileName ?: installed?.fileName ?: pattern }
    val web get() = "https://github.com/$owner/$repo"

    fun toJson(): JSONObject = JSONObject()
        .put("id", id).put("owner", owner).put("repo", repo).put("name", name)
        .put("channel", channel.toJson()).put("pattern", pattern).put("inner_pattern", innerPattern)
        .put("package", packageName)
        .put("installed", installed?.toJson() ?: JSONObject.NULL)
        .put("latest", latest?.toJson() ?: JSONObject.NULL)
        .put("error", error)
        .put("pending", pending?.toJson() ?: JSONObject.NULL)
        .put("icon", icon).put("icon_at", iconAt).put("repicked", repicked).put("group", group)
        .put("download_only", downloadOnly).put("parent", parent)

    companion object {
        fun fromJson(o: JSONObject) = AppEntry(
            id = o.getString("id"),
            owner = o.getString("owner"),
            repo = o.getString("repo"),
            name = o.optString("name").ifEmpty { o.getString("repo") },
            channel = Channel.fromJson(o.optJSONObject("channel")),
            pattern = o.optString("pattern"),
            innerPattern = o.optString("inner_pattern"),
            packageName = o.optString("package"),
            installed = Installed.fromJson(o.optJSONObject("installed")),
            latest = Remote.fromJson(o.optJSONObject("latest")),
            error = o.optString("error"),
            pending = Installed.fromJson(o.optJSONObject("pending")),
            icon = o.optString("icon").ifEmpty { ICON_AUTO },
            iconAt = o.optLong("icon_at"),
            repicked = o.optBoolean("repicked"),
            group = o.optString("group"),
            downloadOnly = o.optBoolean("download_only"),
            parent = o.optString("parent"),
        )

        const val ICON_AUTO = "auto"
        const val ICON_REPO = "repo"
        const val ICON_CUSTOM = "custom"
    }
}

/** Additional downloads: APKs saved along with an app, and shown on its card ([AppEntry.parent]). */
object Extras {
    /** The app a download from [source] belongs to: one from the same channel first. Null: none is in the list. */
    fun host(apps: List<AppEntry>, source: String, channel: Channel): AppEntry? {
        val there = apps.filter { it.parent.isEmpty() && !it.downloadOnly && it.source.equals(source, ignoreCase = true) }
        return there.firstOrNull { it.channel == channel } ?: there.firstOrNull()
    }

    /** Makes the download-only entries part of their repository's app, if it is in the list. */
    fun adopt(apps: List<AppEntry>): List<AppEntry> = apps.map { a ->
        val host = if (a.downloadOnly && a.parent.isEmpty()) host(apps, a.source, a.channel) else null
        if (host != null) a.copy(parent = host.id, group = "") else a
    }

    /** One whose app is not in the list becomes an app of its own: it would be shown nowhere. */
    fun settle(apps: List<AppEntry>): List<AppEntry> {
        val cards = apps.filter { it.parent.isEmpty() }.map { it.id }.toSet()
        return apps.map { if (it.parent.isEmpty() || it.parent in cards) it else it.copy(parent = "") }
    }
}

/** The apps, in `files/library.json`. */
class Library(private val file: File) {
    /** The apps saved. A file that can't be read (whole) is kept as `library.json.unreadable`: saving replaces it. */
    fun load(): List<AppEntry> {
        if (!file.exists()) return emptyList()
        var damaged = false
        var version = VERSION
        val apps = runCatching {
            val o = JSONObject(file.readText())
            version = o.optInt("version", 1)
            val arr = o.optJSONArray("apps") ?: JSONArray()
            (0 until arr.length()).mapNotNull { i ->
                runCatching { AppEntry.fromJson(arr.getJSONObject(i)) }.onFailure { damaged = true }.getOrNull()
            }
        }.onFailure { damaged = true }.getOrDefault(emptyList())
        if (damaged) runCatching { file.copyTo(File(file.path + ".unreadable"), overwrite = true) }
        // Before version 2, an additional download was an entry of its own.
        return Extras.settle(if (version < 2) Extras.adopt(apps) else apps)
    }

    fun save(apps: List<AppEntry>) {
        val arr = JSONArray()
        apps.forEach { arr.put(it.toJson()) }
        val text = JSONObject().put("version", VERSION).put("apps", arr).toString(2)
        val tmp = File(file.path + ".tmp")
        tmp.writeText(text)
        if (!tmp.renameTo(file)) {
            file.writeText(text)
            tmp.delete()
        }
    }

    /** Where an app's icon image is kept: the repository's, the owner's avatar, or the user's own. */
    fun iconFile(id: String) = File(file.parentFile, "icons/$id.png")

    private companion object {
        const val VERSION = 2
    }
}
