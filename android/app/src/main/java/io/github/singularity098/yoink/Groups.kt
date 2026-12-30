package io.github.singularity098.yoink

/** How the list is split into sections, as on the desktop: the setting's value, the label. */
enum class Grouping(val key: String, val label: String) {
    Group("group", "My groups"),
    Developer("developer", "Developer"),
    None("none", "Not grouped");

    companion object {
        fun of(key: String) = entries.firstOrNull { it.key == key } ?: Group
    }
}

/** A section of the grouped list. */
data class Section(
    /** Tells it from the others, whatever the case of its name. */
    val key: String,
    /** As shown (empty: the apps in no group). */
    val name: String,
    val apps: List<AppEntry>,
)

/** The user's groups of apps (src/library.rs): each app names the one it is in, so an empty group is none. */
object Groups {
    fun same(a: String, b: String) = a.lowercase() == b.lowercase()

    /** A typed name without spare spaces. */
    fun tidy(typed: String) = typed.trim().replace(Regex("\\s+"), " ")

    /** The groups, by name. */
    fun names(apps: List<AppEntry>): List<String> =
        apps.map { it.group }.filter { it.isNotEmpty() }.distinctBy { it.lowercase() }.sortedBy { it.lowercase() }

    /** A group's name as typed, or as an existing group spells it. */
    fun nameFor(apps: List<AppEntry>, typed: String): String =
        tidy(typed).let { t -> names(apps).firstOrNull { same(it, t) } ?: t }

    /**
     * Makes the group [name] hold exactly the apps [members]. [old] is the name
     * it had (empty: a new group); its other apps are left without one.
     */
    fun set(apps: List<AppEntry>, old: String, name: String, members: Set<String>): List<AppEntry> = apps.map {
        when {
            it.id in members -> it.copy(group = name)
            old.isNotEmpty() && same(it.group, old) -> it.copy(group = "")
            else -> it
        }
    }

    fun key(by: Grouping, name: String) = "${by.key}:${name.lowercase()}"

    /**
     * Splits the sorted list into sections, by name, the apps in no group
     * last; each keeps the order given. None: the list is not split (there
     * are no groups, say).
     */
    fun sections(apps: List<AppEntry>, by: Grouping): List<Section> {
        fun name(a: AppEntry) = when (by) {
            Grouping.Group -> a.group
            Grouping.Developer -> a.owner
            Grouping.None -> ""
        }
        val out = apps.groupBy { name(it).lowercase() }.values
            .map { Section(key(by, name(it[0])), name(it[0]), it) }
            .sortedWith(compareBy({ it.name.isEmpty() }, { it.name.lowercase() }))
        return if (out.all { it.name.isEmpty() }) emptyList() else out
    }
}

/** An icon from an address the user gives (src/forge/mod.rs `icon_url`, `fetch_icon`). */
object IconUrl {
    private const val LIMIT = 4_000_000

    /**
     * An image's address as typed, ready to fetch: always HTTPS, and GitHub's
     * page about a file (`/blob/`) becomes the file itself (`/raw/`). Null:
     * not a web address.
     */
    fun of(typed: String): String? {
        val text = typed.trim()
        if (text.any { it.isWhitespace() }) return null
        val scheme = text.substringBefore("://", "")
        if ("://" in text && scheme.lowercase() !in setOf("http", "https")) return null
        val rest = text.substringAfter("://")
        val host = rest.substringBefore('/')
        val path = rest.substringAfter('/', "")
        if ('.' !in host || path.isEmpty()) return null
        if (host.lowercase() in setOf("github.com", "www.github.com")) {
            val parts = path.split('/', limit = 4)
            if (parts.size == 4 && parts[2] == "blob") {
                return "https://github.com/${parts[0]}/${parts[1]}/raw/${parts[3].substringBefore('?').substringBefore('#')}"
            }
        }
        return "https://$host/$path"
    }

    /** What is at the address. No token is sent: it can be any site's. */
    fun fetch(typed: String): ByteArray {
        val url = of(typed) ?: throw java.io.IOException("That is not a web address: paste an image's, starting with https://")
        val bytes = try {
            Http.getBytes(url, "image/*,*/*;q=0.8", null, LIMIT + 1)
        } catch (e: HttpError) {
            // Its message is worded for GitHub's API.
            throw java.io.IOException("The site answered ${e.status} for that address")
        }
        if (bytes.size > LIMIT) throw java.io.IOException("That file is too large for an icon (over 4 MB)")
        return bytes
    }
}
