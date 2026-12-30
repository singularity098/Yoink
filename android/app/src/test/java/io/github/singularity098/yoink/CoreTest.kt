package io.github.singularity098.yoink

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

/** The same cases as the desktop app's tests (src/pattern.rs, src/forge), plus picking APKs. */
class CoreTest {
    @Test
    fun globs() {
        assertTrue(Pattern.matches("Chippy-*-x86_64.AppImage", "Chippy-0.2.0-x86_64.AppImage"))
        assertFalse(Pattern.matches("Chippy-*-x86_64.AppImage", "Chippy-0.2.0-aarch64.AppImage"))
        assertTrue(Pattern.matches("*", ""))
        assertTrue(Pattern.matches("a?c", "abc"))
        assertFalse(Pattern.matches("a?c", "ac"))
        assertTrue(Pattern.matches("*.tar.gz", "x.tar.gz"))
        assertTrue(Pattern.matches("a*b*c", "aXXbYYc"))
        assertFalse(Pattern.matches("a*b*c", "aXXbYY"))
        assertTrue(Pattern.matches("exact", "exact"))
    }

    @Test
    fun derives() {
        assertEquals("Chippy-*-x86_64.AppImage", Pattern.derive("Chippy-0.1.0-x86_64.AppImage", "v0.1.0"))
        assertEquals("tool-v*-linux.tar.gz", Pattern.derive("tool-v1.2.3-linux.tar.gz"))
        assertEquals("chippy-linux-x86_64.tar.gz", Pattern.derive("chippy-linux-x86_64.tar.gz", "v0.1.0"))
        assertEquals("yoink-linux-*", Pattern.derive("yoink-linux-3f2a9c1"))
        assertEquals("build-*-amd64.zip", Pattern.derive("build-20261119-amd64.zip"))
        assertEquals("app_*_amd64.AppImage", Pattern.derive("app_2.0.0-rc1_amd64.AppImage"))
        assertEquals("nightly-x86_64.AppImage", Pattern.derive("nightly-x86_64.AppImage", "nightly"))
        val p = Pattern.derive("Surge-XT-1.3.1-linux-x86_64.tar.gz", "release_xt_1.3.1")
        assertTrue(p, Pattern.matches(p, "Surge-XT-1.3.4-linux-x86_64.tar.gz"))
        assertEquals("app-*-arm64-v8a-release.apk", Pattern.derive("app-1.4.2-arm64-v8a-release.apk", "v1.4.2"))
        // Dev builds of these apps: <App>-<version>-<commit>.apk.
        val dev = Pattern.derive("Yoink-0.1.0-3eeaca9.apk")
        assertEquals("Yoink-*-*.apk", dev)
        assertTrue(dev, Pattern.matches(dev, "Yoink-0.2.0-b1c2d3e.apk"))
        // <App>-<version>-<platform>-<architecture>.apk
        val named = Pattern.derive("Yoink-0.1.0-3eeaca9-android-universal.apk")
        assertEquals("Yoink-*-*-android-universal.apk", named)
        assertTrue(named, Pattern.matches(named, "Yoink-0.2.0-b1c2d3e-android-universal.apk"))
        assertEquals("Chippy-*-android-arm64.apk", Pattern.derive("Chippy-0.3.0-android-arm64.apk", "v0.3.0"))
    }

    @Test
    fun derivesFor7z() {
        assertEquals("tool-android-x86_64.7z", Pattern.derive("tool-android-x86_64.7z"))
        assertEquals("tool-*-x86_64.7z", Pattern.derive("tool-1.2-x86_64.7z", "v1.2"))
    }

    @Test
    fun bestMatches() {
        val apks = listOf("App-1.2.3-debug.apk", "App-1.2.3.apk", "App-1.2.3-x86_64.apk")
        fun best(p: String) = Pattern.best(p, apks) { it }
        assertEquals("App-1.2.3.apk", best("App-*.apk"))
        assertEquals("App-1.2.3-debug.apk", best("App-*-debug.apk"))
        assertNull(best("x*"))
        assertEquals("ab", Pattern.best("a*", listOf("ab", "ac")) { it })
    }

    @Test
    fun forksRunsAreLeftOut() {
        fun run(event: String, head: Long?) = GitHub.isOwnRun(
            JSONObject().put("event", event).put("repository", JSONObject().put("id", 7))
                .put("head_repository", head?.let { JSONObject().put("id", it) } ?: JSONObject.NULL)
        )
        assertTrue(run("push", 7))
        assertTrue(run("pull_request", 7))
        assertFalse(run("pull_request", 8))
        assertFalse(run("pull_request_target", 8))
        assertFalse(run("pull_request", null)) // a deleted fork
        assertTrue(run("schedule", null))
    }

    @Test
    fun checksumFiles() {
        val names = listOf("App-arm64.apk", "App-arm64.apk.sha256sum", "App.apk", "SHA256SUMS.asc", "SHA256SUMS")
        assertEquals("App-arm64.apk.sha256sum", GitHub.checksumFile(names, "App-arm64.apk"))
        assertEquals("SHA256SUMS", GitHub.checksumFile(names, "App.apk"))
        // Another file's own checksum says nothing about this one.
        assertNull(GitHub.checksumFile(names.take(3), "App.apk"))
        assertEquals("a_1.0_checksums.txt", GitHub.checksumFile(listOf("a.apk", "a_1.0_checksums.txt"), "a.apk"))
        assertNull(GitHub.checksumFile(listOf("a.apk"), "a.apk"))
    }

    @Test
    fun savedApksKeepApart() {
        assertEquals("app-release.apk", ApkFolder.freeName("app-release.apk", emptySet()))
        assertEquals("app-release (2).apk", ApkFolder.freeName("app-release.apk", setOf("app-release.apk")))
        assertEquals("a (3).apk", ApkFolder.freeName("a.apk", setOf("a.apk", "a (2).apk")))
    }

    @Test
    fun libraryRoundTripAndDamage() {
        val dir = kotlin.io.path.createTempDirectory("yoink").toFile()
        try {
            val file = File(dir, "library.json")
            val kept = File(dir, "library.json.unreadable")
            val library = Library(file)
            assertTrue(library.load().isEmpty())
            val app = AppEntry("1", "o", "r", "R", Channel.Releases(), "r-*.apk", repicked = true)
            val watch = app.copy(id = "2", pattern = "r-wear-*.apk", downloadOnly = true)
            library.save(listOf(app, watch))
            assertEquals(listOf(app, watch), library.load())
            assertFalse(kept.exists())
            // Damaged: what was in it is kept aside, as the next save replaces it.
            file.writeText("{ half a f")
            assertTrue(library.load().isEmpty())
            assertEquals("{ half a f", kept.readText())
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun downloadsJoinTheirApp() {
        val phone = AppEntry("1", "o", "r", "R", Channel.Releases(), "r-*.apk")
        val dev = phone.copy(id = "2", channel = Channel.Actions("", ""))
        val watch = phone.copy(id = "3", owner = "O", pattern = "r-wear-*.apk", downloadOnly = true, group = "G")
        val devWatch = watch.copy(id = "4", channel = dev.channel)
        val alone = watch.copy(id = "5", repo = "other")
        // To the entry of the same channel; one whose repository has no app stays as it is.
        val adopted = Extras.adopt(listOf(phone, dev, watch, devWatch, alone))
        assertEquals(listOf("", "", "1", "2", ""), adopted.map { it.parent })
        assertEquals(listOf("", "G"), listOf(adopted[2].group, adopted[4].group))
        assertEquals(phone, Extras.host(listOf(watch, phone), "o/R", Channel.Releases(true)))
        assertNull(Extras.host(listOf(watch), "o/r", Channel.Releases()))
        // Its app gone: an app of its own again.
        assertEquals(listOf(""), Extras.settle(listOf(adopted[2])).map { it.parent })
        assertEquals(adopted, Extras.settle(adopted))

        val dir = kotlin.io.path.createTempDirectory("yoink").toFile()
        try {
            val file = File(dir, "library.json")
            val library = Library(file)
            library.save(adopted)
            assertEquals(adopted, library.load())
            // A library from before joins them, once: later ones are as the user left them.
            library.save(listOf(phone, watch))
            assertEquals(listOf("", ""), library.load().map { it.parent })
            file.writeText(JSONObject(file.readText()).put("version", 1).toString())
            assertEquals(listOf("", "1"), library.load().map { it.parent })
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun awaitedBuilds() {
        assertTrue(awaitsBuild("a newer build (#12) is in progress"))
        assertTrue(awaitsBuild("run #12 is in progress and app-* is not uploaded yet; no earlier build has it"))
        // The file is there already.
        assertFalse(awaitsBuild("from run #12, still in progress (this file is finished)"))
        assertFalse(awaitsBuild(""))
    }

    @Test
    fun checksums() {
        val h = "a".repeat(64)
        val g = "b".repeat(64)
        val text = "$h  app.tar.gz\n$g *other.zip\n"
        assertEquals(h, GitHub.findChecksum(text, "app.tar.gz"))
        assertEquals(g, GitHub.findChecksum(text, "other.zip"))
        assertNull(GitHub.findChecksum(text, "none"))
        assertEquals(h, GitHub.findChecksum("$h\n", "x"))
        assertEquals(h, GitHub.findChecksum("$h  dist/app.tar.gz", "app.tar.gz"))
        assertEquals(h, GitHub.findChecksum("SHA256 (app.tar.gz) = $h\n", "app.tar.gz"))
        assertNull(GitHub.findChecksum("SHA256 (app.tar.gz) = $h\n", "other.zip"))
    }

    @Test
    fun sources() {
        assertEquals("a" to "b", GitHub.parseSource("a/b"))
        assertEquals("singularity098" to "Yoink", GitHub.parseSource("https://github.com/singularity098/Yoink.git"))
        assertEquals("o" to "r", GitHub.parseSource("github.com/o/r/releases/tag/v1"))
        assertEquals("o" to "r", GitHub.parseSource("git@github.com:o/r.git"))
        assertEquals("o" to "r", GitHub.parseSource("https://github.com/o/r?tab=readme-ov-file"))
        assertEquals("o" to "r", GitHub.parseSource("https://github.com/o/r/#usage"))
        assertEquals("o" to "r", GitHub.parseSource("HTTPS://GitHub.com/o/r/"))
        assertEquals("o" to "r", GitHub.parseSource("ssh://git@github.com/o/r.git"))
        assertNull(GitHub.parseSource("https://gitlab.com/foo/bar"))
        assertNull(GitHub.parseSource("a/.."))
        assertNull(GitHub.parseSource("nope"))
        assertNull(GitHub.parseSource("a b/c"))
    }

    @Test
    fun channelsAndRemotesRoundTrip() {
        for (c in listOf(Channel.Releases(), Channel.Releases(true), Channel.Actions("android.yml", "dev"))) {
            assertEquals(c, Channel.fromJson(c.toJson()))
        }
        val r = Remote("k", "v1", "a.apk", 3, "u", "application/octet-stream", false, null, "", "w")
        assertEquals(r, Remote.fromJson(r.toJson()))
        assertEquals(r.copy(checksumUrl = "c"), Remote.fromJson(r.copy(checksumUrl = "c").toJson()))
    }

    private val phone = listOf("arm64-v8a", "armeabi-v7a", "armeabi")

    @Test
    fun picksTheApkForThisPhone() {
        val assets = listOf(
            "app-1.0-x86_64.apk", "app-1.0-armeabi-v7a.apk", "app-1.0-arm64-v8a.apk",
            "app-1.0-x86.apk", "app-1.0.AppImage", "SHA256SUMS.txt",
        )
        assertEquals("app-1.0-arm64-v8a.apk", Apk.best(assets, phone))
        assertEquals("app-1.0-x86_64.apk", Apk.best(assets, listOf("x86_64", "x86")))
        // A universal APK beats one for no ABI in particular, and anything beats unsigned.
        assertEquals("app-universal.apk", Apk.best(listOf("app.apk", "app-universal.apk"), phone))
        assertEquals("app-release.apk", Apk.best(listOf("app-release-unsigned.apk", "app-release.apk"), phone))
        // The phone's own ABI beats a universal build.
        assertEquals("app-arm64.apk", Apk.best(listOf("app-universal.apk", "app-arm64.apk"), phone))
        assertNull(Apk.best(listOf("app.AppImage", "app.tar.gz"), phone))
        assertNull(Apk.best(listOf("app-x86_64.apk"), phone))
        assertNull(Apk.score("app-x86.apk", listOf("x86_64")))
        // Actions artifacts: names without .apk, the Android one first.
        assertEquals("app-android", Apk.best(listOf("app-linux", "app-android", "app-windows.zip"), phone, requireApk = false))
    }

    @Test
    fun leavesTheWatchsApkAlone() {
        assertEquals("mobile-release.apk", Apk.best(listOf("wear-release.apk", "mobile-release.apk"), phone))
        assertEquals("app.apk", Apk.best(listOf("app-wearos-arm64.apk", "app.apk"), phone))
        assertEquals("app-wear.apk", Apk.best(listOf("app-wear.apk"), phone))
        // Part of another word.
        assertEquals(Apk.score("software.apk", phone), Apk.score("app.apk", phone))
    }

    @Test
    fun onlyDownloadsTheApkAskedFor() {
        val dir = kotlin.io.path.createTempDirectory("yoink").toFile()
        try {
            fun zip(name: String, vararg files: String) = File(dir, name).also { f ->
                java.util.zip.ZipOutputStream(f.outputStream()).use { z ->
                    for (n in files) { z.putNextEntry(java.util.zip.ZipEntry(n)); z.write(n.toByteArray()); z.closeEntry() }
                }
            }
            fun error(f: File, inner: String) =
                runCatching { Apk.extract(f, inner, phone, downloadOnly = true) }.exceptionOrNull()?.message.orEmpty()
            val both = zip("both.zip", "out/mobile-1.2.apk", "out/wear-1.2.apk")
            assertEquals("wear-1.2.apk", Apk.extract(both, "wear-*.apk", phone, downloadOnly = true).second)
            // Never a guess: the phone's APK isn't what was asked for.
            assertTrue(error(both, ""), error(both, "").contains("mobile-1.2.apk, wear-1.2.apk"))
            assertTrue(error(both, "tv-*.apk"), error(both, "tv-*.apk").contains("no APK matching"))
            // The only one there, whatever processor it is for.
            assertEquals("wear-x86.apk", Apk.extract(zip("one.zip", "wear-x86.apk"), "", phone, downloadOnly = true).second)
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun extractsTheApkFromAZip() {
        val dir = kotlin.io.path.createTempDirectory("yoink").toFile()
        try {
            val zip = File(dir, "artifact.zip")
            ZipOutputStream(zip.outputStream()).use { z ->
                for (n in listOf("out/app-x86_64-release.apk", "out/app-arm64-v8a-release.apk", "README.txt")) {
                    z.putNextEntry(ZipEntry(n)); z.write(n.toByteArray()); z.closeEntry()
                }
            }
            val (apk, inner) = Apk.extract(zip, "", phone)
            assertEquals("app-arm64-v8a-release.apk", inner)
            assertEquals("out/app-arm64-v8a-release.apk", apk.readText())
            // The remembered pattern wins.
            val (apk2, _) = Apk.extract(zip, "app-x86_64-*.apk", phone)
            assertEquals("out/app-x86_64-release.apk", apk2.readText())

            // An APK is a zip too: it is used as it is.
            val plain = File(dir, "plain.bin")
            ZipOutputStream(plain.outputStream()).use { z ->
                z.putNextEntry(ZipEntry("AndroidManifest.xml")); z.write(1); z.closeEntry()
            }
            assertEquals(plain to null, Apk.extract(plain, "", phone))
        } finally {
            dir.deleteRecursively()
        }
    }

    @Test
    fun tokenWarnings() {
        assertNull(Token.warning("", null))
        val w = Token.warning("repo, workflow", null)!!
        assertFalse(w.dismissible)
        assertTrue("repo, workflow" in w.text)
        assertTrue(Token.warning("read:org, read:user", null)!!.dismissible)
        assertNull(Token.warning(null, false))
        assertNull(Token.warning(null, null))
        assertTrue(Token.warning(null, true)!!.dismissible)
        assertEquals(16, Token.fingerprint("abc").length)
        assertEquals(Token.fingerprint("abc"), Token.fingerprint(" abc\n"))
        assertFalse(Token.fingerprint("abc") == Token.fingerprint("abd"))
    }

    @Test
    fun runsLookedInto() {
        for (c in listOf("success", "failure", "cancelled")) assertTrue(c, GitHub.mayHaveFiles(c))
        for (c in listOf("skipped", "action_required", "stale", "")) assertFalse(c, GitHub.mayHaveFiles(c))
    }

    @Test
    fun iconScores() {
        assertTrue(GitHub.iconScore("assets/chippy-icon.png", "chippy") != null)
        assertNull(GitHub.iconScore("assets/chippy-icon.svg", "chippy")) // Android can't draw SVG files
        assertNull(GitHub.iconScore("README.md", "chippy"))
        assertNull(GitHub.iconScore("tests/icon.png", "chippy"))
        assertTrue(GitHub.iconScore("assets/chippy-icon.png", "chippy")!! > GitHub.iconScore("docs/img/random-logo.png", "chippy")!!)
        assertTrue(GitHub.iconScore("icons/256x256/logo.png", "x")!! > GitHub.iconScore("icons/16x16/logo.png", "x")!!)
        val png = byteArrayOf(0x89.toByte(), 'P'.code.toByte(), 'N'.code.toByte(), 'G'.code.toByte(), 13, 10, 26, 10, 0, 0, 0, 13,
            'I'.code.toByte(), 'H'.code.toByte(), 'D'.code.toByte(), 'R'.code.toByte(), 0, 0, 4, 0xC3.toByte(), 0, 0, 1, 0x40)
        assertTrue(GitHub.pngAspect(png)!! > 3.0)
        assertNull(GitHub.pngAspect("<svg>".toByteArray()))
    }

    @Test
    fun iconNamedByAppIdBeatsAnotherProductsLogo() {
        // storytold/photocraft: its icon theme, and its maker's other logo.
        fun score(p: String) = GitHub.iconScore(p, "photocraft")!!
        val icon = score("assets/app-icon/hicolor/256x256/apps/ai.storyteller.photocraft.png")
        for (other in listOf(
            "docs/brand/artcraft-mark.png",
            "assets/app-icon/photocraft-nightly.png",
            "assets/app-icon/hicolor/32x32/apps/ai.storyteller.photocraft.png",
        )) assertTrue(other, icon > score(other))
    }

    @Test
    fun iconUrls() {
        val blob = "https://github.com/a/b/blob/main/x/icon.png"
        assertEquals("https://github.com/a/b/raw/main/x/icon.png", IconUrl.of(blob))
        assertEquals("https://github.com/a/b/raw/main/x/icon.png", IconUrl.of(" $blob?raw=true "))
        assertEquals("https://x.org/i.png?v=2", IconUrl.of("http://x.org/i.png?v=2"))
        assertEquals("https://x.org/i.png", IconUrl.of("x.org/i.png"))
        for (bad in listOf("", "icon", "file:///etc/x.png", "https://x.org", "x.org/a b.png", "/home/me/i.png")) {
            assertNull(bad, IconUrl.of(bad))
        }
    }

    @Test
    fun groups() {
        fun app(id: String, owner: String, group: String) =
            AppEntry(id = id, owner = owner, repo = id, name = id, channel = Channel.Releases(false), pattern = "*", group = group)
        var apps = listOf(app("a", "Zed", ""), app("b", "acme", "Audio tools"), app("c", "zed", "Art"), app("d", "acme", "Audio tools"))
        assertEquals("Audio tools", AppEntry.fromJson(JSONObject(apps[1].toJson().toString())).group)
        assertEquals(listOf("Art", "Audio tools"), Groups.names(apps))
        assertEquals("Audio tools", Groups.nameFor(apps, "  AUDIO   tools "))
        assertEquals("New", Groups.nameFor(apps, "New"))
        // The order given is kept within each; those in no group come last.
        fun shown(by: Grouping, l: List<AppEntry> = apps) = Groups.sections(l, by).map { s -> s.name to s.apps.map { it.id } }
        assertEquals(
            listOf("Art" to listOf("c"), "Audio tools" to listOf("d", "b"), "" to listOf("a")),
            shown(Grouping.Group, apps.reversed()),
        )
        assertEquals(listOf("acme" to listOf("b", "d"), "Zed" to listOf("a", "c")), shown(Grouping.Developer))
        assertTrue(shown(Grouping.None).isEmpty())
        // Renamed, with one app out and another in.
        apps = Groups.set(apps, "Audio tools", "Sound", setOf("b", "a"))
        assertEquals(listOf("Sound", "Sound", "Art", ""), apps.map { it.group })
        apps = Groups.set(Groups.set(apps, "sound", "", emptySet()), "Art", "", emptySet())
        // No groups: the list is not split.
        assertTrue(shown(Grouping.Group).isEmpty())
    }
}
