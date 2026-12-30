package io.github.singularity098.yoink

import org.json.JSONArray
import org.json.JSONObject
import java.io.IOException
import java.net.URLEncoder

/** Where an app's builds come from: Releases, or Actions runs. */
sealed class Channel {
    /** The newest release (or pre-release, if asked). */
    data class Releases(val prerelease: Boolean = false) : Channel()

    /** The newest run of [workflow] (its file name; empty for any) on [branch] (empty: the default). */
    data class Actions(val workflow: String = "", val branch: String = "") : Channel()

    val label: String
        get() = when (this) {
            is Releases -> if (prerelease) "Releases + pre-releases" else "Releases"
            is Actions -> buildString {
                append("Actions")
                if (workflow.isNotEmpty()) append(" · $workflow")
                if (branch.isNotEmpty()) append(" · $branch")
            }
        }

    fun toJson(): JSONObject = when (this) {
        is Releases -> JSONObject().put("type", "releases").put("prerelease", prerelease)
        is Actions -> JSONObject().put("type", "actions").put("workflow", workflow).put("branch", branch)
    }

    companion object {
        fun fromJson(o: JSONObject?): Channel = when (o?.optString("type")) {
            "actions" -> Actions(o.optString("workflow"), o.optString("branch"))
            else -> Releases(o?.optBoolean("prerelease") ?: false)
        }
    }
}

/** Whether a note says a newer build is on its way: shown highlighted, so it is not missed. */
fun noteStandsOut(note: String) = note.contains("newer build")

/**
 * Whether a build's note, or the error in place of a build, says one is being
 * built whose file is not uploaded yet: worth looking again soon.
 */
fun awaitsBuild(text: String) = noteStandsOut(text) || text.contains("is not uploaded yet")

/** The build an app would install now. */
data class Remote(
    /** A different key from the installed one is an update. */
    val key: String,
    /** A release tag, or a run number and commit. */
    val version: String,
    val fileName: String,
    val size: Long,
    val url: String,
    val accept: String,
    /** Only downloadable with a token (Actions artifacts). */
    val needsToken: Boolean,
    /** Where a SHA-256 for the file was published, if anywhere. */
    val checksumUrl: String?,
    /** Something worth knowing ("a newer build is in progress"). */
    val note: String,
    /** The release or run's page. */
    val web: String,
) {
    fun toJson(): JSONObject = JSONObject()
        .put("key", key).put("version", version).put("file_name", fileName).put("size", size)
        .put("url", url).put("accept", accept).put("needs_token", needsToken)
        .put("checksum_url", checksumUrl ?: JSONObject.NULL).put("note", note).put("web", web)

    companion object {
        fun fromJson(o: JSONObject?): Remote? = o?.let {
            Remote(
                key = it.optString("key"), version = it.optString("version"),
                fileName = it.optString("file_name"), size = it.optLong("size"),
                url = it.optString("url"), accept = it.optString("accept"),
                needsToken = it.optBoolean("needs_token"),
                checksumUrl = if (it.isNull("checksum_url")) null else it.optString("checksum_url"),
                note = it.optString("note"), web = it.optString("web"),
            )
        }
    }
}

/** A file a channel offers. */
data class Candidate(val name: String, val size: Long)

/** What a channel offers now, for picking. */
data class Offer(val files: List<Candidate>, val version: String, val note: String, val tag: String?)

data class RepoInfo(
    val name: String,
    val description: String,
    val defaultBranch: String,
    val avatarUrl: String,
    /** The workflows' file names. */
    val workflows: List<String>,
)

/** GitHub: releases, Actions runs and their artifacts (src/forge/github.rs). */
class GitHub(val owner: String, val repo: String, private val token: String?) {
    private var repoJson: JSONObject? = null

    private fun api(path: String) = "$API/repos/$owner/$repo$path"

    private fun repoJson(): JSONObject {
        repoJson?.let { return it }
        val r = try {
            Http.getJson(api(""), token)
        } catch (e: IOException) {
            throw IOException("$owner/$repo: ${e.message}", e)
        }
        repoJson = r
        return r
    }

    private fun releases(): List<JSONObject> =
        Http.getText(api("/releases?per_page=$LOOK_BACK"), token).let { JSONArray(it).objects() }

    /** The releases a channel takes, newest first (none: an empty list). */
    private fun wantedReleases(prerelease: Boolean): List<JSONObject> {
        val wanted = releases().filter { releaseWanted(it, prerelease) }
        if (wanted.isNotEmpty() || prerelease) return wanted
        // The stable one can be further back than was looked, behind many
        // pre-releases: GitHub finds it itself (404: there is none).
        return try {
            listOf(Http.getJson(api("/releases/latest"), token))
        } catch (e: HttpError) {
            if (e.status == 404) emptyList() else throw e
        }
    }

    private fun runs(workflow: String, branch: String): List<JSONObject> {
        val b = branch.ifEmpty { repoJson().getString("default_branch") }
        val base = if (workflow.isEmpty()) api("/actions/runs")
        else api("/actions/workflows/${enc(workflow)}/runs")
        return Http.getJson("$base?branch=${enc(b)}&per_page=$RUNS_ASKED", token)
            .optJSONArray("workflow_runs").objects().filter(::isOwnRun).take(LOOK_BACK)
    }

    private fun artifacts(run: Long): List<JSONObject> =
        Http.getJson(api("/actions/runs/$run/artifacts?per_page=100"), token)
            // Newest first: a run that was run again can have a name twice.
            .optJSONArray("artifacts").objects().sortedByDescending { it.getLong("id") }

    private fun releaseWanted(r: JSONObject, prerelease: Boolean) =
        !r.optBoolean("draft") && (prerelease || !r.optBoolean("prerelease"))

    /** Through the API (works for private repositories) with a token, the public link without. */
    private fun assetUrl(a: JSONObject): String =
        if (token.isNullOrEmpty()) a.getString("browser_download_url") else a.getString("url")

    private fun checksumFor(r: JSONObject, asset: JSONObject): String? {
        val assets = r.optJSONArray("assets").objects()
        val file = checksumFile(assets.map { it.getString("name") }, asset.getString("name"))
        return assets.firstOrNull { it.getString("name") == file }?.let { assetUrl(it) }
    }

    fun info(): RepoInfo {
        val r = repoJson()
        // A repository without Actions answers 404: that is just none.
        val workflows = runCatching {
            Http.getJson(api("/actions/workflows?per_page=100"), token).optJSONArray("workflows").objects()
                .filter { it.optString("state") == "active" }
                .map { it.optString("path").substringAfterLast('/') }
                .filter { it.endsWith(".yml") || it.endsWith(".yaml") }
        }.getOrDefault(emptyList())
        return RepoInfo(
            name = r.optString("name"),
            description = r.optString("description").takeUnless { r.isNull("description") }.orEmpty(),
            defaultBranch = r.optString("default_branch"),
            avatarUrl = r.optJSONObject("owner")?.optString("avatar_url").orEmpty(),
            workflows = workflows,
        )
    }

    fun offer(channel: Channel): Offer = when (channel) {
        is Channel.Releases -> {
            val r = wantedReleases(channel.prerelease).firstOrNull {
                it.optJSONArray("assets").objects().isNotEmpty()
            } ?: throw IOException("no releases with files")
            Offer(
                files = r.optJSONArray("assets").objects().map { Candidate(it.getString("name"), it.optLong("size")) },
                version = r.getString("tag_name"),
                note = "",
                tag = r.getString("tag_name"),
            )
        }
        is Channel.Actions -> {
            var found: Offer? = null
            // The same runs [resolveActions] takes files from.
            for (run in runs(channel.workflow, channel.branch).filter { isRunning(it) || mayHaveFiles(conclusion(it)) }.take(8)) {
                val arts = artifacts(run.getLong("id")).filter { !it.optBoolean("expired") }
                    .distinctBy { it.getString("name") }
                    .reversed() // as the run lists them
                if (arts.isEmpty()) continue
                found = Offer(
                    files = arts.map { Candidate(it.getString("name"), it.optLong("size_in_bytes")) },
                    version = "run #${run.optLong("run_number")} (${run.optString("head_sha").take(7)})",
                    note = if (isRunning(run))
                        "this run is still in progress: more files may come" else "",
                    tag = null,
                )
                break
            }
            found ?: throw IOException("no artifacts in the recent runs${where(channel.workflow, channel.branch)}")
        }
    }

    fun resolve(channel: Channel, pattern: String): Remote = when (channel) {
        is Channel.Releases -> resolveRelease(channel.prerelease, pattern)
        is Channel.Actions -> resolveActions(channel.workflow, channel.branch, pattern)
    }

    private fun resolveRelease(prerelease: Boolean, pattern: String): Remote {
        val wanted = wantedReleases(prerelease)
        if (wanted.isEmpty()) throw IOException("no ${if (prerelease) "" else "stable "}releases published")
        wanted.forEachIndexed { i, r ->
            val asset = Pattern.best(pattern, r.optJSONArray("assets").objects()) { it.getString("name") }
                ?: return@forEachIndexed
            val tag = r.getString("tag_name")
            return Remote(
                key = "release:$tag:${asset.getLong("id")}:${asset.optString("updated_at")}",
                version = tag,
                fileName = asset.getString("name"),
                size = asset.optLong("size"),
                url = assetUrl(asset),
                accept = "application/octet-stream",
                needsToken = false,
                checksumUrl = checksumFor(r, asset),
                note = if (i > 0) "the newest release (${wanted[0].getString("tag_name")}) has no file matching $pattern" else "",
                web = r.optString("html_url"),
            )
        }
        throw IOException("no file matching $pattern in the last ${wanted.size} releases")
    }

    private fun resolveActions(workflow: String, branch: String, pattern: String): Remote {
        val runs = runs(workflow, branch)
        if (runs.isEmpty()) throw IOException("no Actions runs found${where(workflow, branch)}")
        var inProgress: JSONObject? = null
        for (run in runs) {
            val running = isRunning(run)
            val conclusion = conclusion(run)
            if (!running && !mayHaveFiles(conclusion)) continue
            val a = Pattern.best(pattern, artifacts(run.getLong("id")).filter { !it.optBoolean("expired") }) { it.getString("name") }
            if (a == null) {
                // Still building (this file not uploaded yet): the one before is what there is.
                if (running && inProgress == null) inProgress = run
                continue
            }
            val number = run.optLong("run_number")
            val sha = run.optString("head_sha")
            val notes = buildList {
                inProgress?.let { add("a newer build (#${it.optLong("run_number")}) is in progress") }
                if (running) add("from run #$number, still in progress (this file is finished)")
                if (conclusion == "failure") add("run #$number failed (this file is finished)")
                if (conclusion == "cancelled") add("run #$number was cancelled (this file is finished)")
            }
            return Remote(
                key = "actions:${run.getLong("id")}:${a.getLong("id")}:$sha",
                version = "#$number (${sha.take(7)})",
                fileName = "${a.getString("name")}.zip",
                size = a.optLong("size_in_bytes"),
                url = a.getString("archive_download_url"),
                accept = "application/vnd.github+json",
                needsToken = true,
                checksumUrl = null,
                note = notes.joinToString("; "),
                web = run.optString("html_url"),
            )
        }
        inProgress?.let {
            throw IOException("run #${it.optLong("run_number")} is in progress and $pattern is not uploaded yet; no earlier build has it")
        }
        throw IOException("no artifact matching $pattern in the last ${runs.size} runs${where(workflow, branch)} (artifacts expire after 90 days)")
    }

    fun fetchSmall(url: String): ByteArray = Http.getBytes(url, "application/octet-stream", token, 4_000_000)

    fun avatar(info: RepoInfo): ByteArray? {
        if (info.avatarUrl.isEmpty()) return null
        val sep = if ('?' in info.avatarUrl) '&' else '?'
        return runCatching { Http.getBytes("${info.avatarUrl}${sep}s=192", "image/*", token, 2_000_000) }.getOrNull()
    }

    /**
     * The app's icon from the repository (src/forge/github.rs `repo_icon`): the
     * likeliest image file by name and place, preferring an about square one
     * among the best few. PNGs only: Android can't draw an SVG from a file.
     */
    fun repoIcon(branch: String): ByteArray? {
        val tree = Http.getJson(api("/git/trees/${enc(branch)}?recursive=1"), token).optJSONArray("tree").objects()
        val lowerRepo = repo.lowercase()
        val cands = tree
            .filter { it.optString("type") == "blob" && it.optLong("size", 0) <= 600_000 }
            .mapNotNull { e -> iconScore(e.optString("path"), lowerRepo)?.let { it to e.optString("path") } }
            .sortedWith(compareByDescending<Pair<Int, String>> { it.first }.thenBy { it.second.length })
        var fallback: ByteArray? = null
        for ((_, path) in cands.take(5)) {
            val url = api("/contents/${path.split('/').joinToString("/") { enc(it) }}?ref=${enc(branch)}")
            val bytes = runCatching { Http.getBytes(url, "application/vnd.github.raw", token, 1_000_000) }.getOrNull() ?: continue
            val aspect = pngAspect(bytes) ?: continue
            if (aspect <= 1.3) return bytes
            if (fallback == null) fallback = bytes
        }
        return fallback
    }

    /** The repository's icon, else the owner's avatar: the bytes and [AppEntry.ICON_REPO] or "avatar". */
    fun icon(): Pair<ByteArray, String>? {
        val r = runCatching { repoJson() }.getOrNull() ?: return null
        runCatching { repoIcon(r.optString("default_branch").ifEmpty { "HEAD" }) }.getOrNull()?.let { return it to AppEntry.ICON_REPO }
        val avatar = r.optJSONObject("owner")?.optString("avatar_url").orEmpty()
        return avatar(RepoInfo("", "", "", avatar, emptyList()))?.let { it to "avatar" }
    }

    fun download(remote: Remote, dest: java.io.File, cancelled: () -> Boolean, progress: (Long, Long) -> Unit) {
        if (remote.needsToken && token.isNullOrEmpty()) {
            throw IOException("GitHub only lets Actions builds be downloaded with a token: add one in Options")
        }
        Http.download(remote.url, remote.accept, token, dest, cancelled, progress)
    }

    companion object {
        private const val API = "https://api.github.com"
        /** How far back to look for a release or run with the file wanted. */
        private const val LOOK_BACK = 15
        /** How many runs are asked for: more than are looked into, as those of pull requests from forks are left out. */
        private const val RUNS_ASKED = 40

        /**
         * Whether a run built the repository's own code. GitHub lists the runs of
         * a fork's pull request under the fork's branch name, so one from a fork's
         * `main` is among those of `main`: its files are whatever the fork's owner
         * made them, never to be installed.
         */
        fun isOwnRun(run: JSONObject): Boolean {
            val repo = run.optJSONObject("repository")
            val head = run.optJSONObject("head_repository") // null once the fork is deleted
            return if (repo != null && head != null) repo.optLong("id") == head.optLong("id")
            else !run.optString("event").startsWith("pull_request")
        }

        private fun isRunning(run: JSONObject) = run.optString("status") != "completed"

        private fun conclusion(run: JSONObject) = if (run.isNull("conclusion")) "" else run.optString("conclusion")

        /**
         * Which of a release's files holds the SHA-256 of [name]: its own
         * (`name.sha256`), else one for all of them (`SHA256SUMS`). Another
         * file's own is neither: what it holds is that file's.
         */
        fun checksumFile(names: List<String>, name: String): String? {
            val lower = names.map { it.lowercase() }
            val file = name.lowercase()
            fun subject(n: String) = listOf(".sha256", ".sha256sum").firstOrNull { n.endsWith(it) }?.let { n.removeSuffix(it) }
            fun shared(n: String) =
                (n.contains("sha256") && (n.contains("sum") || n.endsWith(".txt")) || n.endsWith("checksums.txt")) &&
                    listOf(".asc", ".sig", ".minisig", ".sigstore", ".pem", ".json").none { n.endsWith(it) } &&
                    subject(n) !in lower
            val i = lower.indexOfFirst { subject(it) == file }.takeIf { it >= 0 }
                ?: lower.indexOfFirst { it != file && shared(it) }
            return names.getOrNull(i)
        }

        /**
         * Whether a completed run with this conclusion is looked into for the file (src/forge/github.rs
         * `may_have_files`): a failed or cancelled one still offers what its finished jobs uploaded.
         */
        fun mayHaveFiles(conclusion: String) = conclusion in setOf("success", "failure", "cancelled")

        fun where(workflow: String, branch: String) = when {
            workflow.isEmpty() && branch.isEmpty() -> " on the default branch"
            branch.isEmpty() -> " of $workflow on the default branch"
            workflow.isEmpty() -> " on $branch"
            else -> " of $workflow on $branch"
        }

        /** The words usual in an icon's name. */
        private val ICON_WORDS = setOf(
            "icon", "icons", "appicon", "logo", "logos", "mark", "logomark", "symbol", "app", "application", "main",
            "default", "launcher", "desktop", "window", "color", "colour", "dark", "light", "black", "white", "full",
            "square", "round", "rounded", "circle", "transparent", "small", "large", "big", "foreground", "scalable",
            "project", "org", "com",
        )

        /** Whether a file is named by an application id that ends in the repository's name (`ai.storyteller.photocraft`). */
        private fun appIdNames(stem: String, repo: String) = stem.count { it == '.' } >= 2 && stem.endsWith(".$repo")

        /**
         * Whether an image's name holds a word that is neither the repository's nor a usual one for an
         * icon: another product's logo (`artcraft-mark`), or one for something else (`bookmark`).
         */
        private fun namesAnother(stem: String, repo: String) = !appIdNames(stem, repo) &&
            stem.split(Regex("[^\\p{L}]+")).any { it.length >= 3 && it !in ICON_WORDS && it !in repo && repo !in it }

        /** How likely a repository file is to be the app's icon (null: not one). As src/forge/github.rs, PNGs only. */
        fun iconScore(path: String, repo: String): Int? {
            val lower = path.lowercase()
            val file = lower.substringAfterLast('/')
            if (!file.endsWith(".png")) return null
            val stem = file.removeSuffix(".png")
            val bad = listOf(
                "test", "node_modules", "screenshot", "example", "vendor", "third_party", "thirdparty",
                "external", "deps/", "submodule", "badge", "banner", "button", "/fonts/", "emoji",
            )
            if (bad.any { it in lower }) return null
            var score = 20 + when {
                stem == "$repo-icon" || stem == "${repo}_icon" -> 65
                stem == repo || appIdNames(stem, repo) -> 60
                listOf("icon", "logo", "mark", "symbol").any { it in stem } -> 40
                repo in stem && repo.length >= 3 -> 25
                else -> return null
            }
            if (namesAnother(stem, repo)) score -= 25
            if ("icon" in lower && "hicolor" in lower) score += 5
            if (listOf("512", "256", "scalable").any { it in lower }) score += 8
            if ("16x16" in lower || "32x32" in lower || "small" in lower) score -= 20
            if ("assets/" in lower || "resources/" in lower || "icons/" in lower) score += 5
            // Shallower paths first.
            score -= 3 * lower.count { it == '/' }
            return score
        }

        /** A PNG's longer side over its shorter, from its header (null: not a PNG). */
        fun pngAspect(b: ByteArray): Double? {
            val sig = byteArrayOf(0x89.toByte(), 'P'.code.toByte(), 'N'.code.toByte(), 'G'.code.toByte(), 13, 10, 26, 10)
            if (b.size < 24 || !b.copyOfRange(0, 8).contentEquals(sig)) return null
            fun n(i: Int) = ((b[i].toLong() and 0xff) shl 24 or ((b[i + 1].toLong() and 0xff) shl 16) or
                ((b[i + 2].toLong() and 0xff) shl 8) or (b[i + 3].toLong() and 0xff)).toDouble()
            val w = n(16); val h = n(20)
            return if (w > 0 && h > 0) maxOf(w, h) / minOf(w, h) else null
        }

        fun enc(s: String): String = URLEncoder.encode(s, "UTF-8").replace("+", "%20")

        /**
         * `owner/repo`, `github.com/owner/repo` or a GitHub URL (with or
         * without `.git` and anything after the repository).
         */
        fun parseSource(text: String): Pair<String, String>? {
            // Without what follows the path of a page's address (`?tab=readme`, `#usage`).
            var s = text.substringBefore('?').substringBefore('#').trim()
            for (p in listOf("https://", "http://", "ssh://", "git@", "www.github.com/", "github.com/", "github.com:")) {
                if (s.startsWith(p, ignoreCase = true)) s = s.drop(p.length)
            }
            val parts = s.split('/')
            if (parts.size < 2) return null
            val owner = parts[0].trim()
            val repo = parts[1].trim().removeSuffix(".git")
            fun ok(p: String, more: String) = p.isNotEmpty() && p.all { it.isLetterOrDigit() && it.code < 128 || it in more }
            // No dots in an owner's name: another site's address has one there.
            return if (ok(owner, "-_") && ok(repo, "-_.") && repo != "." && repo != "..") owner to repo else null
        }

        /**
         * The SHA-256 for [fileName] in a checksum file: `hash  name` lines
         * (sha256sum's format, `*name` too), `SHA256 (name) = hash` ones (BSD's,
         * or `sha256sum --tag`), or a lone hash.
         */
        fun findChecksum(text: String, fileName: String): String? {
            fun isHash(s: String) = s.length == 64 && s.all { it.isDigit() || it.lowercaseChar() in 'a'..'f' }
            var lone: String? = null
            var lines = 0
            for (raw in text.lines()) {
                val line = raw.trim()
                if (line.isEmpty()) continue
                lines++
                if (line.startsWith("SHA256 (") && ") = " in line) {
                    val name = line.removePrefix("SHA256 (").substringBeforeLast(") = ")
                    val hash = line.substringAfterLast(") = ")
                    if (isHash(hash) && name.substringAfterLast('/') == fileName) return hash.lowercase()
                    continue
                }
                val parts = line.split(Regex("\\s+"))
                val first = parts[0]
                if (!isHash(first)) continue
                if (parts.size == 1) {
                    lone = first.lowercase()
                } else {
                    val name = parts.drop(1).joinToString(" ").trimStart('*')
                    if (name.substringAfterLast('/') == fileName) return first.lowercase()
                }
            }
            return if (lines == 1) lone else null
        }
    }
}

private fun JSONArray?.objects(): List<JSONObject> =
    if (this == null) emptyList() else (0 until length()).mapNotNull { optJSONObject(it) }
