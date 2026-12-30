package io.github.singularity098.yoink

import android.app.Application
import android.content.pm.PackageInfo
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.net.Uri
import android.os.Build
import android.os.SystemClock
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateMapOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.setValue
import androidx.lifecycle.AndroidViewModel
import androidx.lifecycle.viewModelScope
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.async
import kotlinx.coroutines.awaitAll
import kotlinx.coroutines.delay
import kotlinx.coroutines.launch
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.Semaphore
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.sync.withPermit
import kotlinx.coroutines.withContext
import java.io.File
import java.io.IOException
import java.security.MessageDigest
import java.util.UUID

/** What an app is doing right now. */
data class Busy(
    val label: String,
    val done: Long = 0,
    val total: Long = -1,
    val cancellable: Boolean = false,
    /** Only looking for a newer version: shown in the badge, without changing the card's layout. */
    val checking: Boolean = false,
    /** Waiting its turn (to download, or to install): no moving progress bar. */
    val waiting: Boolean = false,
)

/** The installed package, as Android reports it. */
data class Present(val versionName: String, val versionCode: Long, val lastUpdate: Long)

/** One app in a plan: what will be downloaded and installed (or only saved). */
data class PlanItem(val app: AppEntry, val remote: Remote, val reinstall: Boolean)

/** A build downloaded and checked, waiting its turn to be installed. */
internal class Fetched(
    val apk: File,
    /** Null: it was only to be downloaded, and is saved already. */
    val info: PackageInfo?,
    val label: String?,
    val record: Installed,
    val notes: String,
)

/** An app looked at again every minute, as a build of it is in progress. Times are of [SystemClock.elapsedRealtime]. */
data class Watch(val since: Long, val next: Long, val failures: Int = 0)

enum class Status { NotInstalled, UpdateAvailable, UpToDate, Unknown }

/** The orders the list can be sorted in, as on the desktop: the setting's value, the label. */
enum class Sort(val key: String, val label: String) {
    Added("added", "Date added"),
    Name("name", "Name"),
    Updated("updated", "Last updated"),
    Updates("updates", "Updates first"),
    Repo("repo", "Repository");

    companion object {
        fun of(key: String) = entries.firstOrNull { it.key == key } ?: Added
    }
}

class YoinkModel(app: Application) : AndroidViewModel(app) {
    private companion object {
        /** How many downloads run at once with [parallelDownloads] on. */
        const val PARALLEL = 3
        const val DOWNLOADING = "Downloading"
        const val WAITING = "Waiting to download"
        const val DOWNLOADED = "Downloaded, waiting to install"
        const val ICON_REFRESH = 24 * 60 * 60 * 1000L
        /** How often an app with a build in progress is looked at again. */
        const val WATCH_EVERY = 60_000L
        /** When to stop looking (GitHub ends a job after 6 hours; a run awaiting approval could take days). */
        const val WATCH_FOR = 6 * 60 * 60_000L
        /** Failed looks in a row (no connection, say) before giving up. */
        const val WATCH_FAILURES = 5
    }

    private val context get() = getApplication<Application>()
    private val pm: PackageManager get() = context.packageManager
    val settings = Settings(app)
    private val library = Library(File(app.filesDir, "library.json"))
    private val staging = File(app.cacheDir, "staging")
    private val abis: List<String> = Build.SUPPORTED_ABIS.toList()

    var apps by mutableStateOf(library.load())
        private set
    val busy = mutableStateMapOf<String, Busy>()
    val present = mutableStateMapOf<String, Present>()
    /** The apps with a build in progress, by id. */
    val watched = mutableStateMapOf<String, Watch>()
    var checking by mutableStateOf(false)
        private set
    /** A plan waiting for the user to apply it. */
    var plan by mutableStateOf<List<PlanItem>?>(null)
        private set
    var planning by mutableStateOf(false)
        private set
    var message by mutableStateOf<String?>(null)
    var theme by mutableStateOf(settings.theme)
        private set
    var hasToken by mutableStateOf(settings.token != null)
        private set
    /** What GitHub said about the saved token, once checked. */
    var tokenNote by mutableStateOf("")
        private set
    /** A warning about the token's reach, unless dismissed. */
    var tokenWarning by mutableStateOf<TokenWarning?>(null)
        private set
    var checkOnStart by mutableStateOf(settings.checkOnStart)
        private set
    var downloadFirst by mutableStateOf(settings.downloadFirst)
        private set
    var parallelDownloads by mutableStateOf(settings.parallelDownloads)
        private set
    var sort by mutableStateOf(Sort.of(settings.sort))
        private set
    var sortReversed by mutableStateOf(settings.sortReversed)
        private set
    var groupBy by mutableStateOf(Grouping.of(settings.groupBy))
        private set
    /** The sections folded away, by [Section.key]. */
    var collapsed by mutableStateOf(settings.collapsed)
        private set
    var editor by mutableStateOf<Editor?>(null)
        private set
    /** The group being made or changed. */
    var groupEdit by mutableStateOf<GroupEdit?>(null)
        private set
    /** The folder installed APKs are also saved to, by name; null: none. */
    var apkFolderName by mutableStateOf<String?>(null)
        private set
    /** The folder is set but Yoink lost access to it (revoked, or its storage removed). */
    var apkFolderLost by mutableStateOf(false)
        private set
    /** Whether APKs can be saved: a folder is set, and Yoink has access to it. */
    val canSave get() = apkFolderName != null && !apkFolderLost
    /** Whether the user lets Yoink install apps (Settings → Install unknown apps). */
    var canInstall by mutableStateOf(false)
        private set
    /** Apps whose uninstall Android is asking about: removed once the package is gone. */
    private val uninstalling = mutableSetOf<String>()
    private val cancelled = java.util.concurrent.ConcurrentHashMap.newKeySet<String>()
    private val installLock = Mutex()
    /** Held while an APK is saved to the folder, as its name depends on the others'. */
    private val saveLock = Mutex()
    /** The latest check of each app being checked: only that one's end shows. */
    private val checks = mutableMapOf<String, Any>()

    init {
        refreshPresent()
        refreshApkFolder()
        staging.deleteRecursively()
        checkToken()
    }

    private fun github(app: AppEntry) = GitHub(app.owner, app.repo, settings.token)

    private fun update(id: String, change: (AppEntry) -> AppEntry) {
        apps = apps.map { if (it.id == id) change(it) else it }
        library.save(apps)
    }

    fun app(id: String) = apps.firstOrNull { it.id == id }

    fun status(app: AppEntry): Status {
        val p = present[app.packageName]
        return when {
            app.installed == null || (!app.downloadOnly && (app.packageName.isEmpty() || p == null)) -> Status.NotInstalled
            app.latest == null -> Status.Unknown
            app.latest.key != app.installed.key -> Status.UpdateAvailable
            else -> Status.UpToDate
        }
    }

    /** The apps with a card of their own: all but the additional downloads. */
    val cards get() = apps.filter { it.parent.isEmpty() }

    /** The additional downloads on the card of app [id]. */
    fun extras(id: String) = apps.filter { it.parent == id }

    /** An app and its additional downloads. */
    private fun family(a: AppEntry) = listOf(a) + extras(a.id)

    /** An entry as messages name it. */
    fun title(a: AppEntry): String = app(a.parent)?.let { "${it.name} (${a.fileLabel})" } ?: a.name

    /** What has an update on an app's card: the app, or its additional downloads. */
    fun updatesOf(a: AppEntry) = family(a).filter { status(it) == Status.UpdateAvailable }

    /** What on an app's card was never installed or downloaded, though there is a build of it. */
    fun missingOf(a: AppEntry) = family(a).filter { status(it) == Status.NotInstalled && it.latest != null }

    /** The apps with an update on their card. */
    val updatable get() = cards.filter { updatesOf(it).isNotEmpty() }

    /** The apps in the order the list shows them. */
    val sortedApps: List<AppEntry>
        get() {
            val apps = cards
            val byName = compareBy<AppEntry> { it.name.lowercase() }
            val sorted = when (sort) {
                Sort.Added -> apps
                Sort.Name -> apps.sortedWith(byName)
                // Newest first.
                Sort.Updated -> apps.sortedWith(compareByDescending<AppEntry> { it.installed?.at ?: 0L }.then(byName))
                Sort.Updates -> apps.sortedWith(compareByDescending<AppEntry> { updatesOf(it).isNotEmpty() }.then(byName))
                Sort.Repo -> apps.sortedWith(compareBy<AppEntry> { it.source.lowercase() }.then(byName))
            }
            return if (sortReversed) sorted.reversed() else sorted
        }

    fun chooseSort(s: Sort) {
        sort = s
        settings.sort = s.key
    }

    fun changeSortReversed(v: Boolean) {
        sortReversed = v
        settings.sortReversed = v
    }

    // -------------------------------------------------------------- groups

    /** The list in sections (none: it is not split). */
    val sections: List<Section> get() = Groups.sections(sortedApps, groupBy)

    val groups: List<String> get() = Groups.names(apps)

    fun chooseGrouping(g: Grouping) {
        groupBy = g
        settings.groupBy = g.key
        if (g == Grouping.Group && groups.isEmpty()) message = "You have no groups yet: make one with Groups → New group…"
    }

    /** Folds a section away, or opens it again. */
    fun fold(key: String) = changeCollapsed(if (key in collapsed) collapsed - key else collapsed + key)

    private fun changeCollapsed(keys: Set<String>) {
        collapsed = keys
        settings.collapsed = keys
    }

    /** Opens the group called [name] for changing (empty: a new one). */
    fun openGroup(name: String = "") {
        groupEdit = GroupEdit(name, apps.filter { name.isNotEmpty() && Groups.same(it.group, name) }.map { it.id }.toSet())
    }

    fun closeGroup() {
        groupEdit = null
    }

    fun saveGroup(e: GroupEdit) {
        val name = Groups.tidy(e.name)
        val members = e.members.filter { app(it) != null }.toSet()
        e.error = when {
            name.isEmpty() -> "Give the group a name"
            groups.any { Groups.same(it, name) && !Groups.same(it, e.old) } ->
                "There is a group called $name already: edit that one, or pick another name"
            members.isEmpty() -> "Tick at least one app: a group without any goes away"
            else -> ""
        }
        if (e.error.isNotEmpty()) return
        // Folded away under its old name: still so under the new one.
        val old = Groups.key(Grouping.Group, e.old)
        if (e.old.isNotEmpty() && old in collapsed) changeCollapsed(collapsed - old + Groups.key(Grouping.Group, name))
        apps = Groups.set(apps, e.old, name, members)
        library.save(apps)
        chooseGrouping(Grouping.Group) // made to be seen
        groupEdit = null
    }

    fun deleteGroup(e: GroupEdit) {
        apps = Groups.set(apps, e.old, "", emptySet())
        library.save(apps)
        groupEdit = null
        message = "The group ${e.old} is gone; its apps are still in the list"
    }

    // ----------------------------------------------------------- the phone

    private fun packageInfo(name: String): PackageInfo? = runCatching {
        if (Build.VERSION.SDK_INT >= 33) pm.getPackageInfo(name, PackageManager.PackageInfoFlags.of(0))
        else @Suppress("DEPRECATION") pm.getPackageInfo(name, 0)
    }.getOrNull()

    @Suppress("DEPRECATION")
    private fun PackageInfo.code(): Long = if (Build.VERSION.SDK_INT >= 28) longVersionCode else versionCode.toLong()

    /** Rereads which managed packages are installed; settles installs and uninstalls done meanwhile. */
    fun refreshPresent() {
        canInstall = pm.canRequestPackageInstalls()
        present.clear()
        for (a in apps) {
            if (a.packageName.isEmpty()) continue
            packageInfo(a.packageName)?.let { present[a.packageName] = Present(it.versionName.orEmpty(), it.code(), it.lastUpdateTime) }
        }
        // An install Android finished while Yoink wasn't listening (Yoink updating itself).
        for (a in apps) {
            val pending = a.pending ?: continue
            val p = present[a.packageName]
            if (p != null && p.versionCode == pending.versionCode && p.lastUpdate >= pending.at - 60_000) {
                update(a.id) { it.copy(installed = pending, pending = null) }
            } else if (System.currentTimeMillis() - pending.at > 30 * 60_000) {
                update(a.id) { it.copy(pending = null) }
            }
        }
        for (id in uninstalling.toList()) {
            val a = app(id)
            if (a != null && present[a.packageName] != null) continue
            uninstalling.remove(id)
            if (a != null) {
                removeEntry(id)
                message = "${a.name} uninstalled"
            }
        }
    }

    /** Yoink is back in front: installs, uninstalls and the install permission may have changed. */
    fun resumed() {
        refreshPresent()
        if (uninstalling.isEmpty()) return
        // Android's question was answered, but it can take a moment to
        // uninstall. Still there after that: the user said no.
        val asked = uninstalling.toSet()
        viewModelScope.launch {
            repeat(10) {
                delay(1_000)
                if (uninstalling.none { it in asked }) return@launch
                refreshPresent()
            }
            uninstalling -= asked
        }
    }

    /** Whether [id] is waiting for, or being, downloaded or installed; says so. */
    private fun working(id: String): Boolean {
        if (busy[id]?.checking != false) return false
        val a = app(id)
        message = "${a?.let(::title)}: wait for its ${if (a?.downloadOnly == true) "download" else "install"} to finish, or cancel it"
        return true
    }

    // ------------------------------------------------------------ checking

    fun checkAll() {
        if (checking || apps.isEmpty()) return
        checking = true
        viewModelScope.launch {
            val limit = Semaphore(4)
            apps.map { a -> async { limit.withPermit { check(a.id) } } }.awaitAll()
            refreshPresent()
            checking = false
            val n = updatable.size
            message = when {
                apps.any { it.error.isNotEmpty() } -> null
                n == 0 -> "Everything is up to date"
                n == 1 -> "1 update"
                else -> "$n updates"
            }
        }
    }

    /** Checks an app, and its additional downloads. */
    fun checkOne(id: String) {
        val a = app(id) ?: return
        viewModelScope.launch {
            family(a).map { async { check(it.id) } }.awaitAll()
            refreshPresent()
        }
    }

    private suspend fun check(id: String): Remote? {
        val a = app(id) ?: return null
        // Being downloaded or installed: that is what its card shows.
        if (busy[id]?.checking == false) return a.latest
        val mine = Any()
        checks[id] = mine
        busy[id] = Busy("Checking…", checking = true)
        return try {
            val gh = github(a)
            val remote = withContext(Dispatchers.IO) { gh.resolve(a.channel, a.pattern) }
            // Edited (and so checked again) or removed meanwhile: an answer to an older question.
            if (app(id)?.asksTheSameAs(a) != true) return null
            update(id) { it.copy(latest = remote, error = "") }
            // Following the repository's icon: fetched again at most once a day.
            if (a.parent.isEmpty() && a.icon != AppEntry.ICON_CUSTOM && System.currentTimeMillis() - a.iconAt > ICON_REFRESH) fetchIcon(id, gh)
            remote
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            if (app(id)?.asksTheSameAs(a) == true) update(id) { it.copy(error = e.message ?: e.toString()) }
            null
        } finally {
            if (checks[id] === mine) {
                checks.remove(id)
                if (busy[id]?.checking == true) busy.remove(id)
                // Checked afresh: a watch starts over.
                watched.remove(id)
                watch(id)
            }
        }
    }

    /** Whether a check of [other] answers for this one too: the same file of the same channel and repository. */
    private fun AppEntry.asksTheSameAs(other: AppEntry) =
        source == other.source && channel == other.channel && pattern == other.pattern

    private fun awaitsBuild(a: AppEntry) = awaitsBuild(a.latest?.note.orEmpty()) || awaitsBuild(a.error)

    /**
     * Looks at an app again in a minute while a build of it is in progress, and
     * stops once none is. Only with a token: without one, GitHub's hourly
     * allowance would soon be spent (and Actions builds can't be downloaded anyway).
     */
    private fun watch(id: String, failures: Int = 0) {
        val now = SystemClock.elapsedRealtime()
        val since = watched[id]?.since ?: now
        val a = app(id)
        if (a == null || !awaitsBuild(a) || !hasToken || failures >= WATCH_FAILURES || now - since >= WATCH_FOR) {
            watched.remove(id)
        } else {
            watched[id] = Watch(since, now + WATCH_EVERY, failures)
        }
    }

    /** Looks at the watched apps again as each one's minute is up, until cancelled (Yoink leaving the screen). */
    suspend fun watchBuilds() {
        while (true) {
            val now = SystemClock.elapsedRealtime()
            for (id in watched.filterValues { it.next <= now }.keys.toList()) {
                // Being checked, downloaded or installed: its turn comes after.
                if (busy[id] == null) lookAgain(id)
            }
            delay(2_000)
        }
    }

    /** Checks a watched app quietly: its card only changes if what it offers did. */
    private suspend fun lookAgain(id: String) {
        val a = app(id)
        val watch = watched[id] ?: return
        if (a == null || !hasToken) {
            watched.remove(id)
            return
        }
        val result = try {
            Result.success(withContext(Dispatchers.IO) { github(a).resolve(a.channel, a.pattern) })
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            Result.failure(e)
        }
        // Checked in full, edited or removed meanwhile: that has the say.
        val now = app(id) ?: return
        if (watched[id] != watch || busy[id] != null || !now.asksTheSameAs(a)) return
        val remote = result.getOrNull()
        if (remote != null) {
            val error = if (awaitsBuild(now.error)) "" else now.error
            if (remote != now.latest || error != now.error) update(id) { it.copy(latest = remote, error = error) }
            watch(id)
            if (remote.key != now.latest?.key && remote.key != now.installed?.key) {
                message = "${title(now)}: new build ${remote.version} is ready"
            }
            return
        }
        val error = result.exceptionOrNull()?.let { it.message ?: it.toString() }.orEmpty()
        if (awaitsBuild(error)) {
            if (error != now.error) update(id) { it.copy(error = error) }
            watch(id)
        } else {
            // What is known stands until it gives up.
            watch(id, watch.failures + 1)
            if (id !in watched) update(id) { it.copy(error = error) }
        }
    }

    /** Fetches the repository's icon (else the owner's avatar) for app [id]; false if there is none. */
    private suspend fun fetchIcon(id: String, gh: GitHub): Boolean {
        val icon = withContext(Dispatchers.IO) { runCatching { gh.icon() }.getOrNull() }
        // Removed meanwhile, or given an image of the user's own.
        if (app(id)?.icon.let { it == null || it == AppEntry.ICON_CUSTOM }) return false
        if (icon != null) withContext(Dispatchers.IO) {
            library.iconFile(id).apply { parentFile?.mkdirs(); writeBytes(icon.first) }
        }
        update(id) { it.copy(iconAt = System.currentTimeMillis()) } // also redraws with the icon
        return icon != null
    }

    // ------------------------------------------------------------ updating

    /** Works out what updating [ids] would download and install, for [plan]. */
    fun prepare(ids: List<String>, reinstall: Boolean = false) {
        if (planning || ids.any(::working)) return
        planning = true
        viewModelScope.launch {
            val items = mutableListOf<PlanItem>()
            for (id in ids) {
                val a = app(id) ?: continue
                // A forced reinstall, or a first install, looks again for the newest build.
                val remote = if (reinstall || a.latest == null || status(a) == Status.NotInstalled) check(id) else a.latest
                if (remote != null) items += PlanItem(app(id) ?: a, remote, reinstall)
            }
            planning = false
            // Yoink itself last: installing it restarts it.
            plan = items.sortedBy { it.app.packageName == context.packageName }.takeIf { it.isNotEmpty() }
            if (plan == null) message = "Nothing to install: ${ids.mapNotNull { app(it)?.error?.takeIf(String::isNotEmpty) }.firstOrNull() ?: "no build found"}"
        }
    }

    fun dismissPlan() {
        plan = null
    }

    /** Whether to ask for the notifications permission before applying a plan (Android 13+, asked once). */
    val shouldAskNotifications: Boolean
        get() = Build.VERSION.SDK_INT >= 33 && !settings.askedNotifications &&
            context.checkSelfPermission(android.Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED

    fun notificationsAsked() {
        settings.askedNotifications = true
    }

    /**
     * Downloads and installs the plan. Downloads run one at a time, or
     * [PARALLEL] at once; each build is installed, in the plan's order, once
     * it is downloaded, or once all of them are ([downloadFirst]), so the
     * installs come one after another. A foreground service keeps it going
     * while the user is in another app.
     */
    fun apply() {
        val items = plan.orEmpty().filter { !working(it.app.id) }
        plan = null
        if (items.isEmpty()) return
        // At once, though an earlier plan may still be at work: they are taken.
        for (item in items) {
            cancelled.remove(item.app.id)
            busy[item.app.id] = Busy(WAITING, cancellable = true, waiting = true)
        }
        viewModelScope.launch {
            installLock.withLock {
                WorkService.start(context)
                try {
                    val limit = Semaphore(if (settings.parallelDownloads) PARALLEL else 1)
                    val downloads = items.map { item -> async { limit.withPermit { fetch(item) } } }
                    if (settings.downloadFirst) downloads.awaitAll()
                    var done = 0
                    for ((item, download) in items.zip(downloads)) {
                        val fetched = download.await() ?: continue
                        if (fetched.info == null || install(item, fetched, fetched.info)) done++
                    }
                    refreshPresent()
                    val what = if (items.any { app(it.app.id)?.downloadOnly == true }) "installed or saved" else "installed"
                    if (items.size > 1) message = "$done of ${items.size} $what"
                } finally {
                    WorkService.stop(context)
                }
            }
        }
    }

    fun cancel(id: String) {
        cancelled += id
    }

    /** What the work notification says, from what the apps are doing. */
    private fun showProgress() {
        val now = busy.filterValues { !it.checking }
        val downloading = now.values.filter { it.label == DOWNLOADING }
        if (downloading.isNotEmpty()) {
            val what = if (downloading.size == 1) {
                "Downloading ${now.entries.first { it.value.label == DOWNLOADING }.key.let { app(it)?.let(::title) }}"
            } else "Downloading ${downloading.size} APKs"
            val total = if (downloading.all { it.total > 0 }) downloading.sumOf { it.total } else -1
            WorkService.show(context, what, downloading.sumOf { it.done }, total)
            return
        }
        val (id, b) = now.entries.firstOrNull { !it.value.waiting }
            ?.toPair() ?: now.entries.firstOrNull()?.toPair() ?: return
        WorkService.show(context, "${app(id)?.let(::title) ?: "Yoink"}: ${b.label.removeSuffix("…")}")
    }

    private fun setBusy(id: String, b: Busy) {
        busy[id] = b
        showProgress()
    }

    private fun clearBusy(id: String) {
        busy.remove(id)
        showProgress()
    }

    /** Downloads and checks one build; null if it failed or was cancelled (the error is shown). */
    private suspend fun fetch(item: PlanItem): Fetched? {
        val id = item.app.id
        val a = app(id) ?: return null.also { clearBusy(id) }
        var remote = item.remote
        val dir = File(staging, id)
        try {
            if (id in cancelled) throw CancelledError()
            setBusy(id, Busy(DOWNLOADING, 0, remote.size, cancellable = true))
            val gh = github(a)
            val file = withContext(Dispatchers.IO) {
                fun download(r: Remote): File {
                    dir.deleteRecursively()
                    val file = File(dir, r.fileName.substringAfterLast('/').ifEmpty { "download" })
                    gh.download(r, file, { id in cancelled }) { done, total ->
                        setBusy(id, Busy(DOWNLOADING, done, if (total > 0) total else r.size, cancellable = true))
                    }
                    return file
                }
                try {
                    download(remote)
                } catch (e: HttpError) {
                    if (e.status != 404 && e.status != 410) throw e
                    // Found by an earlier check, and gone since: a rolling release
                    // replaced its files, or an artifact expired. There is a newer one.
                    val again = gh.resolve(a.channel, a.pattern)
                    if (again.key == remote.key) throw e
                    remote = again
                    download(again)
                }
            }
            if (remote != item.remote) update(id) { it.copy(latest = remote) }
            setBusy(id, Busy("Checking the download…"))
            val checksumNote = withContext(Dispatchers.IO) { verify(gh, remote, file) }
            val (apk, inner) = withContext(Dispatchers.IO) {
                if (remote.fileName.lowercase().endsWith(".apk")) file to null
                else Apk.extract(file, a.innerPattern, abis, a.downloadOnly)
            }
            if (a.downloadOnly) return keep(id, apk, remote, checksumNote)
            val info = archiveInfo(apk) ?: throw IOException("${apk.name} is not an APK Android can read")
            val pkg = info.packageName
            // Removed while it was downloaded.
            val now = app(id) ?: throw CancelledError()
            if (now.packageName.isNotEmpty() && now.packageName != pkg && !now.repicked) {
                throw IOException("this build is $pkg, not ${now.packageName}: edit the app to pick another file")
            }
            packageInfo(pkg)?.let { now ->
                if (now.code() > info.code()) {
                    throw IOException(
                        "the installed version (${now.versionName}, ${now.code()}) is newer than this build " +
                            "(${info.versionName}, ${info.code()}): Android won't downgrade; uninstall it first"
                    )
                }
            }
            val label = label(info, apk)
            val record = Installed(
                key = remote.key, version = remote.version, fileName = remote.fileName,
                versionName = info.versionName.orEmpty(), versionCode = info.code(), at = System.currentTimeMillis(),
            )
            update(id) {
                it.copy(
                    packageName = pkg,
                    // What was installed was another package: it stays on the phone, no longer this entry's.
                    installed = it.installed.takeIf { _ -> it.packageName.isEmpty() || it.packageName == pkg },
                    name = label?.takeIf(String::isNotBlank) ?: it.name,
                    innerPattern = inner?.let { n -> it.innerPattern.ifEmpty { Pattern.derive(n) } } ?: it.innerPattern,
                )
            }
            val savedNote = saveCopy(id, apk)
            setBusy(id, Busy(DOWNLOADED, cancellable = true, waiting = true))
            return Fetched(apk, info, label, record, checksumNote + savedNote)
        } catch (e: CancelledError) {
            message = "${title(a)}: cancelled"
        } catch (e: Exception) {
            val text = e.message ?: e.toString()
            update(id) { it.copy(error = text) }
            message = "${title(a)}: $text"
        }
        clearBusy(id)
        withContext(Dispatchers.IO) { dir.deleteRecursively() }
        return null
    }

    /** Saves a build that is only to be downloaded to the APK folder: that done, so is its update. */
    private suspend fun keep(id: String, apk: File, remote: Remote, notes: String): Fetched {
        if (!withContext(Dispatchers.IO) { Apk.isZip(apk) }) throw IOException("${apk.name} is not an APK")
        // Null for one this phone's Android can't read (made for a newer one, say): that is no reason not to save it.
        val info = archiveInfo(apk)
        val label = info?.let { label(it, apk) }
        if (id in cancelled) throw CancelledError()
        val name = saveApk(id, apk)
        val record = Installed(
            key = remote.key, version = remote.version, fileName = remote.fileName,
            versionName = info?.versionName.orEmpty(), versionCode = info?.code() ?: 0, at = System.currentTimeMillis(),
        )
        update(id) {
            it.copy(installed = record, error = "", repicked = false, name = label?.takeIf(String::isNotBlank) ?: it.name)
        }
        message = "$name saved to ${apkFolderName ?: "the APK folder"}$notes"
        clearBusy(id)
        withContext(Dispatchers.IO) { File(staging, id).deleteRecursively() }
        return Fetched(apk, null, label, record, notes)
    }

    /** The app's name, as the APK has it. */
    private fun label(info: PackageInfo, apk: File): String? = info.applicationInfo?.let {
        it.sourceDir = apk.path
        it.publicSourceDir = apk.path
        it.loadLabel(pm).toString()
    }

    /** Installs one downloaded build. */
    private suspend fun install(item: PlanItem, fetched: Fetched, info: PackageInfo): Boolean {
        val id = item.app.id
        val a = app(id) ?: return false.also { clearBusy(id) }
        val name = fetched.label ?: a.name
        try {
            if (id in cancelled) throw CancelledError()
            update(id) { it.copy(pending = fetched.record) }
            setBusy(id, Busy("Installing…"))
            when (val outcome = Installer.install(context, fetched.apk, info.packageName, name)) {
                is Installer.Outcome.Success -> {
                    update(id) { it.copy(installed = fetched.record, pending = null, error = "", repicked = false) }
                    message = "$name ${info.versionName.orEmpty()} installed${fetched.notes}"
                    return true
                }
                is Installer.Outcome.Failure -> {
                    update(id) { it.copy(pending = null) }
                    throw IOException(outcome.message)
                }
            }
        } catch (e: CancelledError) {
            message = "${title(a)}: cancelled"
            return false
        } catch (e: Exception) {
            val text = e.message ?: e.toString()
            update(id) { it.copy(error = text) }
            message = "${title(a)}: $text"
            return false
        } finally {
            clearBusy(id)
            withContext(Dispatchers.IO) { File(staging, id).deleteRecursively() }
            refreshPresent()
        }
    }

    /**
     * Copies the APK to the user's APK folder, if one is set, replacing the
     * app's previous one. Returns a note for the message; never fails the install.
     */
    private suspend fun saveCopy(id: String, apk: File): String {
        if (settings.apkFolder == null) return ""
        return try {
            saveApk(id, apk)
            ""
        } catch (e: CancellationException) {
            throw e
        } catch (e: Exception) {
            "; the APK was not saved to the folder: ${e.message ?: e}"
        }
    }

    /** Copies the APK to the APK folder, replacing the app's previous one; returns the name it has there. */
    private suspend fun saveApk(id: String, apk: File): String {
        val tree = settings.apkFolder?.let(Uri::parse) ?: throw IOException("pick an APK folder in Options to save it to")
        setBusy(id, Busy("Saving the APK…"))
        return saveLock.withLock { withContext(Dispatchers.IO) {
            if (!ApkFolder.usable(context, tree)) throw IOException("Yoink no longer has access to the APK folder: pick it again in Options")
            val others = apps.filter { it.id != id }.mapNotNull { settings.savedApk(it.id) }.toSet()
            ApkFolder.save(context, tree, apk, ApkFolder.nameFor(apk.name), settings.savedApk(id), others)
                .also { settings.setSavedApk(id, it) }
        } }
    }

    /** Checks the SHA-256 when the release publishes one; returns a note for the message. */
    private fun verify(gh: GitHub, remote: Remote, file: File): String {
        val url = remote.checksumUrl ?: return ""
        val text = runCatching { gh.fetchSmall(url).decodeToString() }.getOrNull() ?: return " (checksum file unreadable)"
        val want = GitHub.findChecksum(text, remote.fileName) ?: return " (its checksum file has no SHA-256 for it)"
        val digest = MessageDigest.getInstance("SHA-256")
        file.inputStream().use { s ->
            val buf = ByteArray(256 * 1024)
            while (true) {
                val n = s.read(buf)
                if (n < 0) break
                digest.update(buf, 0, n)
            }
        }
        val got = digest.digest().joinToString("") { "%02x".format(it) }
        if (got != want) throw IOException("the SHA-256 of ${remote.fileName} does not match the published one")
        return ", SHA-256 verified"
    }

    private fun archiveInfo(apk: File): PackageInfo? =
        if (Build.VERSION.SDK_INT >= 33) pm.getPackageArchiveInfo(apk.path, PackageManager.PackageInfoFlags.of(0))
        else @Suppress("DEPRECATION") pm.getPackageArchiveInfo(apk.path, 0)

    // ------------------------------------------------------------ removing

    fun stopManaging(id: String) {
        val a = app(id) ?: return
        if (family(a).any { working(it.id) }) return
        removeEntry(id)
        message = if (a.parent.isEmpty()) "Yoink no longer manages ${a.name}" else "Yoink no longer downloads ${a.fileLabel}"
    }

    /** The package to ask Android to uninstall; the entry goes once it's gone. */
    fun beginUninstall(id: String): String? {
        val a = app(id) ?: return null
        if (family(a).any { working(it.id) }) return null
        if (a.packageName.isEmpty() || present[a.packageName] == null) {
            removeEntry(id)
            return null
        }
        uninstalling += id
        return a.packageName
    }

    /** Takes an app off the list, with its additional downloads. */
    private fun removeEntry(id: String) {
        val gone = (extras(id).map { it.id } + id).toSet()
        apps = apps.filter { it.id !in gone }
        library.save(apps)
        for (g in gone) {
            watched.remove(g)
            library.iconFile(g).delete()
            settings.setSavedApk(g, null)
        }
    }

    fun iconFile(id: String) = library.iconFile(id)

    // ------------------------------------------------------------- options

    fun chooseTheme(i: Int) {
        theme = i
        settings.theme = i
    }

    fun setToken(t: String?) {
        try {
            settings.token = t
        } catch (e: Exception) {
            // Phones whose keystore is broken have been seen.
            message = "Android could not store the token safely, so it was not saved: ${e.message ?: e}"
            return
        }
        hasToken = settings.token != null
        message = if (hasToken) "Token saved" else "Token removed"
        checkToken()
    }

    /** Checks the saved token in the background, for what Options shows about it. */
    private fun checkToken() {
        tokenNote = ""
        tokenWarning = null
        val token = settings.token ?: return
        viewModelScope.launch {
            val c = withContext(Dispatchers.IO) { Token.check(token) }
            // Only if it is still the token saved.
            if (settings.token != token) return@launch
            tokenNote = c.note
            tokenWarning = c.warning?.takeUnless {
                it.dismissible && settings.tokenWarningDismissed == Token.fingerprint(token)
            }
        }
    }

    fun dismissTokenWarning() {
        val token = settings.token ?: return
        if (tokenWarning?.dismissible != true) return
        settings.tokenWarningDismissed = Token.fingerprint(token)
        tokenWarning = null
    }

    fun changeCheckOnStart(v: Boolean) {
        checkOnStart = v
        settings.checkOnStart = v
    }

    fun changeDownloadFirst(v: Boolean) {
        downloadFirst = v
        settings.downloadFirst = v
    }

    fun changeParallelDownloads(v: Boolean) {
        parallelDownloads = v
        settings.parallelDownloads = v
    }

    fun refreshApkFolder() {
        val tree = settings.apkFolder?.let(Uri::parse)
        if (tree == null) {
            apkFolderName = null
            apkFolderLost = false
            return
        }
        apkFolderLost = !ApkFolder.usable(context, tree)
        apkFolderName = if (apkFolderLost) "the chosen folder" else ApkFolder.describe(context, tree)
    }

    /** The folder the user picked for saving APKs (from Android's folder picker); null: stop saving. */
    fun setApkFolder(tree: Uri?) {
        settings.apkFolder?.let(Uri::parse)?.takeIf { it != tree }?.let { ApkFolder.forget(context, it) }
        if (tree == null) {
            settings.apkFolder = null
            refreshApkFolder()
            message = "APKs are no longer saved to a folder"
            return
        }
        try {
            ApkFolder.remember(context, tree)
        } catch (e: Exception) {
            message = "Android did not give Yoink lasting access to that folder"
            return
        }
        // Names saved in another folder mean nothing in this one.
        if (settings.apkFolder != tree.toString()) apps.forEach { settings.setSavedApk(it.id, null) }
        settings.apkFolder = tree.toString()
        refreshApkFolder()
        message = "APKs will be saved to $apkFolderName"
    }

    // -------------------------------------------------------------- editor

    /** Opens the editor on an app or an additional download (null: to add an app), from the editor [back] if given. */
    fun openEditor(id: String?, back: Editor? = null) {
        if (id != null && working(id)) return
        val e = Editor(id, app(id ?: "")?.parent.orEmpty(), back)
        app(id ?: "")?.let { a ->
            e.repoText = a.source
            e.useChannel(a.channel)
            e.pattern = a.pattern
            e.keepPattern = true
            e.iconMode = a.icon
            e.group = a.group
            e.downloadOnly = a.downloadOnly
            e.inner = a.innerPattern
            lookUp(e)
        }
        editor = e
    }

    /** Opens the editor to add a download to an app's card: another APK of its repository, for a watch, say. */
    fun addExtra(id: String, back: Editor? = null) {
        val a = app(id) ?: return
        val e = Editor(null, a.id, back)
        e.repoText = a.source
        e.useChannel(a.channel)
        e.downloadOnly = true
        lookUp(e)
        editor = e
    }

    fun closeEditor() {
        editor = editor?.back
    }

    fun lookUp(e: Editor) {
        val (owner, repo) = GitHub.parseSource(e.repoText) ?: run {
            e.error = "Type owner/name, or paste the repository's address"
            return
        }
        e.error = ""
        e.info = null
        e.offer = null
        e.busy = true
        val asked = ++e.asked
        viewModelScope.launch {
            try {
                val gh = GitHub(owner, repo, settings.token)
                val info = withContext(Dispatchers.IO) { gh.info() }
                if (e.asked != asked) return@launch // another one was looked up since
                e.info = info
                e.owner = owner
                e.repo = repo
                loadOffer(e)
            } catch (ex: Exception) {
                if (e.asked != asked) return@launch
                e.error = ex.message ?: ex.toString()
                e.busy = false
            }
        }
    }

    fun loadOffer(e: Editor) {
        if (e.info == null) return
        e.busy = true
        e.offer = null
        e.error = ""
        val asked = ++e.asked
        viewModelScope.launch {
            try {
                val gh = GitHub(e.owner, e.repo, settings.token)
                val offer = withContext(Dispatchers.IO) { gh.offer(e.channel) }
                if (e.asked != asked) return@launch // another channel was picked since
                e.offer = offer
                if (!e.keepPattern || offer.files.none { Pattern.matches(e.pattern, it.name) }) {
                    val names = offer.files.map { it.name }
                    // The one to only download is rather one no other entry has.
                    val taken = apps.filter { it.id != e.editingId && it.source.equals("${e.owner}/${e.repo}", ignoreCase = true) }
                        .mapNotNull { a -> Pattern.best(a.pattern, names) { it } }
                    val left = names - taken.toSet()
                    val best = (if (e.downloadOnly) Apk.best(left, abis) else null)
                        ?: Apk.best(names, abis) ?: Apk.best(names, abis, requireApk = false)
                    if (best != null) e.pick(best) else { e.picked = null; e.pattern = "" }
                } else {
                    e.picked = Pattern.best(e.pattern, offer.files) { it.name }?.name
                }
                e.keepPattern = false
            } catch (ex: Exception) {
                if (e.asked == asked) e.error = ex.message ?: ex.toString()
            } finally {
                if (e.asked == asked) e.busy = false
            }
        }
    }

    /** Fetches the image at the address typed, to be the app's icon. */
    fun loadIconUrl(e: Editor) {
        if (e.iconUrl.isBlank() || e.iconBusy) return
        e.iconBusy = true
        e.iconError = ""
        val typed = e.iconUrl
        viewModelScope.launch {
            try {
                val icon = withContext(Dispatchers.IO) { scaledIcon(IconUrl.fetch(typed)) }
                if (icon != null) {
                    e.customIcon = icon
                    e.iconMode = AppEntry.ICON_CUSTOM
                } else {
                    e.iconError = "There is no image at that address that Android can show (a PNG, JPEG or WebP; not SVG)"
                }
            } catch (ex: Exception) {
                e.iconError = ex.message ?: ex.toString()
            } finally {
                e.iconBusy = false
            }
        }
    }

    fun saveEditor(e: Editor) {
        val info = e.info ?: return
        if (e.pattern.isBlank()) return
        // A plan applied while it was being edited.
        if (e.editingId != null && working(e.editingId)) return
        val existing = e.editingId?.let { app(it) }
        // Only to be downloaded, from the repository of an app in the list: it goes on that one's card.
        val host = when {
            e.parent.isNotEmpty() -> app(e.parent) ?: return closeEditor()
            existing == null && e.downloadOnly -> Extras.host(apps, "${e.owner}/${e.repo}", e.channel)
            else -> null
        }
        val group = Groups.nameFor(apps.filter { it.id != e.editingId }, e.group)
        val entry = if (existing != null) {
            val changed = existing.channel != e.channel || existing.pattern != e.pattern.trim() ||
                existing.owner != e.owner || existing.repo != e.repo
            // The user's change to it; one left as it was belongs to the file it was for.
            val innerChanged = e.innerPattern != existing.innerPattern
            val switched = existing.downloadOnly != e.downloadOnly
            existing.copy(
                owner = e.owner, repo = e.repo, channel = e.channel, pattern = e.pattern.trim(), icon = e.iconMode,
                latest = if (changed) null else existing.latest,
                innerPattern = if (changed && !innerChanged) "" else e.innerPattern,
                repicked = existing.repicked || changed || innerChanged,
                error = "",
                group = group,
                downloadOnly = e.downloadOnly,
                // Installed and saved are different things: it starts over (an installed app stays on the phone).
                packageName = if (switched) "" else existing.packageName,
                pending = if (switched) null else existing.pending,
                // Another APK of the same build: that is an update.
                installed = if (switched) null else existing.installed?.let { if (innerChanged) it.copy(key = "") else it },
            )
        } else {
            AppEntry(
                id = UUID.randomUUID().toString(), owner = e.owner, repo = e.repo,
                name = host?.name ?: info.name.ifEmpty { e.repo }, channel = e.channel, pattern = e.pattern.trim(),
                icon = if (host != null) AppEntry.ICON_AUTO else e.iconMode, group = if (host != null) "" else group,
                innerPattern = e.innerPattern, downloadOnly = e.downloadOnly, parent = host?.id.orEmpty(),
            )
        }
        // Its additional downloads come from the same repository.
        val moved = extras(entry.id).filter { it.source != entry.source }.map { it.id }
        apps = if (existing != null) apps.map {
            when (it.id) {
                entry.id -> entry
                in moved -> it.copy(owner = entry.owner, repo = entry.repo, latest = null, error = "")
                else -> it
            }
        } else apps + entry
        library.save(apps)
        editor = e.back
        if (existing == null && host != null) message = "Added to ${host.name}'s card"
        val custom = e.customIcon
        val refetch = e.refetchIcon || existing?.let { it.owner != e.owner || it.repo != e.repo } == true
        viewModelScope.launch {
            val file = library.iconFile(entry.id)
            when {
                host != null -> {} // it shows its app's
                custom != null && e.iconMode == AppEntry.ICON_CUSTOM -> {
                    withContext(Dispatchers.IO) { file.apply { parentFile?.mkdirs(); writeBytes(custom) } }
                    apps = apps.toList() // redraw with the icon
                }
                // Leaving the user's own image, or asked to (From repo), or no icon yet.
                e.iconMode != AppEntry.ICON_CUSTOM && (refetch || existing?.icon == AppEntry.ICON_CUSTOM || !file.exists()) ->
                    fetchIcon(entry.id, GitHub(entry.owner, entry.repo, settings.token))
            }
            (moved + entry.id).map { async { check(it) } }.awaitAll()
        }
    }
}

/** An image as a PNG of at most 256 pixels a side (null: not an image). */
fun scaledIcon(bytes: ByteArray): ByteArray? {
    // Its size first, so a huge one isn't unpacked whole.
    val size = BitmapFactory.Options().apply { inJustDecodeBounds = true }
    BitmapFactory.decodeByteArray(bytes, 0, bytes.size, size)
    if (size.outWidth <= 0 || size.outHeight <= 0) return null
    val options = BitmapFactory.Options().apply {
        inSampleSize = 1
        while (maxOf(size.outWidth, size.outHeight) / (inSampleSize * 2) >= 256) inSampleSize *= 2
    }
    val bitmap = BitmapFactory.decodeByteArray(bytes, 0, bytes.size, options) ?: return null
    val scale = minOf(1f, 256f / maxOf(bitmap.width, bitmap.height))
    val scaled = if (scale < 1f) {
        Bitmap.createScaledBitmap(bitmap, (bitmap.width * scale).toInt().coerceAtLeast(1), (bitmap.height * scale).toInt().coerceAtLeast(1), true)
    } else bitmap
    return java.io.ByteArrayOutputStream().also { scaled.compress(Bitmap.CompressFormat.PNG, 100, it) }.toByteArray()
}

/** Making a group ([old] empty) or changing one: its name, and the apps ticked. */
class GroupEdit(val old: String, members: Set<String>) {
    var name by mutableStateOf(old)
    var members by mutableStateOf(members)
    var error by mutableStateOf("")
}

/**
 * Adding or editing an app, or an additional download of the app [parent].
 * [back]: the editor it was opened from, to return to.
 */
class Editor(val editingId: String?, val parent: String = "", val back: Editor? = null) {
    var repoText by mutableStateOf("")
    var owner by mutableStateOf("")
    var repo by mutableStateOf("")
    var info by mutableStateOf<RepoInfo?>(null)
    var busy by mutableStateOf(false)
    var error by mutableStateOf("")
    /** 0 Releases, 1 Releases + pre-releases, 2 Actions. */
    var channelKind by mutableStateOf(0)
    var workflow by mutableStateOf("")
    var branch by mutableStateOf("")
    var offer by mutableStateOf<Offer?>(null)
    var picked by mutableStateOf<String?>(null)
    var pattern by mutableStateOf("")
    /** [AppEntry.icon]: which icon to show. */
    var iconMode by mutableStateOf(AppEntry.ICON_AUTO)
    /** An image the user chose (for [AppEntry.ICON_CUSTOM]), not yet saved. */
    var customIcon by mutableStateOf<ByteArray?>(null)
    /** Fetch the repository's icon again when saving (From repo). */
    var refetchIcon by mutableStateOf(false)
    /** The address of an image to use as the icon, as typed. */
    var iconUrl by mutableStateOf("")
    var iconBusy by mutableStateOf(false)
    var iconError by mutableStateOf("")
    /** [AppEntry.group], as typed. */
    var group by mutableStateOf("")
    /** [AppEntry.downloadOnly]. */
    var downloadOnly by mutableStateOf(false)
    /** [AppEntry.innerPattern], as typed. */
    var inner by mutableStateOf("")
    /** Editing: keep the saved pattern if the offer still matches it. */
    var keepPattern = false
    /** Counts what GitHub was asked: only the last answer shows. */
    var asked = 0

    val channel: Channel
        get() = when (channelKind) {
            2 -> Channel.Actions(workflow.trim(), branch.trim())
            else -> Channel.Releases(channelKind == 1)
        }

    fun useChannel(c: Channel) {
        channelKind = when (c) {
            is Channel.Releases -> if (c.prerelease) 1 else 0
            is Channel.Actions -> 2
        }
        if (c is Channel.Actions) { workflow = c.workflow; branch = c.branch }
    }

    /** [inner] as a pattern: a plain name typed has its version numbers replaced, as a picked file's. */
    val innerPattern: String
        get() = inner.trim().let { if (it.any { c -> c == '*' || c == '?' }) it else Pattern.derive(it) }

    fun pick(name: String) {
        picked = name
        pattern = Pattern.derive(name, offer?.tag)
    }

    /** The offered files the pattern matches. */
    val matching: List<Candidate>
        get() = offer?.files?.filter { Pattern.matches(pattern.trim(), it.name) }.orEmpty()

    /** The one of them that would be used. */
    val used: Candidate? get() = Pattern.best(pattern.trim(), matching) { it.name }
}
