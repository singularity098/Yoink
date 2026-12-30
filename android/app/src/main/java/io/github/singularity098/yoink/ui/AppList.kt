package io.github.singularity098.yoink.ui

import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.BitmapFactory
import android.graphics.Canvas
import android.net.Uri
import androidx.compose.foundation.Image
import androidx.compose.foundation.background
import androidx.compose.foundation.border
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.heightIn
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.rememberScrollState
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.foundation.verticalScroll
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.KeyboardArrowRight
import androidx.compose.material.icons.filled.Add
import androidx.compose.material.icons.filled.Check
import androidx.compose.material.icons.filled.Close
import androidx.compose.material.icons.filled.Edit
import androidx.compose.material.icons.filled.KeyboardArrowDown
import androidx.compose.material.icons.filled.MoreVert
import androidx.compose.material.icons.filled.Refresh
import androidx.compose.material.icons.filled.Settings
import androidx.compose.material.icons.filled.Warning
import androidx.compose.material3.AlertDialog
import androidx.compose.material3.DropdownMenu
import androidx.compose.material3.DropdownMenuItem
import androidx.compose.material3.HorizontalDivider
import androidx.compose.material3.Icon
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.material3.TextButton
import androidx.compose.material3.pulltorefresh.PullToRefreshBox
import androidx.compose.runtime.Composable
import androidx.compose.runtime.getValue
import androidx.compose.runtime.key
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.ImageBitmap
import androidx.compose.ui.graphics.asImageBitmap
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.painterResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.style.TextAlign
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.singularity098.yoink.AppEntry
import io.github.singularity098.yoink.Busy
import io.github.singularity098.yoink.Grouping
import io.github.singularity098.yoink.R
import io.github.singularity098.yoink.Section
import io.github.singularity098.yoink.Sort
import io.github.singularity098.yoink.Status
import io.github.singularity098.yoink.YoinkModel
import io.github.singularity098.yoink.awaitsBuild
import io.github.singularity098.yoink.noteStandsOut

@Composable
fun AppListScreen(model: YoinkModel, padding: PaddingValues, onOptions: () -> Unit, onUninstall: (String) -> Unit) {
    val look = LocalLook.current
    val context = LocalContext.current
    var removing by remember { mutableStateOf<AppEntry?>(null) }

    Column(Modifier.fillMaxSize().padding(padding)) {
        // The title bar.
        Row(
            Modifier.fillMaxWidth().padding(start = 16.dp, end = 6.dp, top = 6.dp, bottom = 2.dp),
            verticalAlignment = Alignment.CenterVertically,
        ) {
            Text("Yoink", style = MaterialTheme.typography.titleLarge)
            Spacer1()
            RoundIconButton(Icons.Default.Refresh, "Check for updates", { model.checkAll() }, enabled = !model.checking && model.apps.isNotEmpty())
            RoundIconButton(Icons.Default.Settings, "Options", onOptions)
        }

        if (!model.canInstall) {
            Panel(Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 6.dp)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    androidx.compose.material3.Icon(Icons.Default.Warning, null, tint = Palette.warn, modifier = Modifier.size(20.dp))
                    Spacer(Modifier.width(10.dp))
                    Text("Yoink needs your permission to install apps.", style = MaterialTheme.typography.bodyMedium)
                }
                Spacer(Modifier.height(10.dp))
                BigButton("Allow", primary = true, onClick = { openInstallPermission(context) })
            }
        }

        val updates = model.updatable
        // Always present (when there are apps), so it appearing doesn't push the list down.
        if (model.apps.isNotEmpty()) {
            Row(
                Modifier.fillMaxWidth().heightIn(min = 56.dp).padding(horizontal = 16.dp, vertical = 6.dp),
                verticalAlignment = Alignment.CenterVertically,
                horizontalArrangement = Arrangement.spacedBy(8.dp),
            ) {
                val (text, color) = summary(model)
                // Takes all the free width (the pill inside keeps its own size), so the text isn't cut.
                Box(Modifier.weight(1f)) { SummaryPill(text, color) }
                if (updates.size > 1) BigButton(
                    "Update all", primary = true, enabled = !model.planning,
                    onClick = { model.prepare(updates.flatMap(model::updatesOf).map { it.id }) },
                )
            }
        }

        // On a line of their own: a phone's title bar has no room for both.
        if (model.cards.size > 1) Row(
            Modifier.fillMaxWidth().padding(horizontal = 16.dp, vertical = 4.dp),
            horizontalArrangement = Arrangement.spacedBy(8.dp),
        ) {
            Box(Modifier.weight(1f, fill = false)) { SortButton(model) }
            GroupsButton(model)
        }

        PullToRefreshBox(
            isRefreshing = model.checking,
            onRefresh = { model.checkAll() },
            modifier = Modifier.weight(1f).fillMaxWidth(),
        ) {
            if (model.apps.isEmpty()) {
                Column(
                    Modifier.fillMaxSize().padding(32.dp),
                    verticalArrangement = Arrangement.Center,
                    horizontalAlignment = Alignment.CenterHorizontally,
                ) {
                    Text(
                        "Add an app by its GitHub repository: Yoink fetches its newest APK from Releases or from Actions builds, installs it, and keeps it up to date.",
                        style = MaterialTheme.typography.bodyLarge,
                        color = look.textDim,
                        textAlign = TextAlign.Center,
                    )
                    Spacer(Modifier.height(20.dp))
                    BigButton("Add an app", primary = true, onClick = { model.openEditor(null) })
                }
            } else {
                LazyColumn(
                    contentPadding = PaddingValues(start = 16.dp, end = 16.dp, top = 6.dp, bottom = 96.dp),
                    verticalArrangement = Arrangement.spacedBy(10.dp),
                    modifier = Modifier.fillMaxSize(),
                ) {
                    val sections = model.sections
                    if (sections.isEmpty()) items(model.sortedApps, key = { it.id }) { app ->
                        AppRow(model, app, onRemove = { removing = it })
                    }
                    for (s in sections) {
                        item(key = s.key, contentType = "header") { GroupHeader(model, s) }
                        if (s.key !in model.collapsed) items(s.apps, key = { it.id }) { app ->
                            AppRow(model, app, onRemove = { removing = it })
                        }
                    }
                }
            }
        }
    }

    removing?.let { app ->
        val installed = app.packageName.isNotEmpty() && model.present[app.packageName] != null
        AlertDialog(
            onDismissRequest = { removing = null },
            title = { Text("Remove ${if (app.parent.isEmpty()) app.name else app.fileLabel}?") },
            text = {
                Text(
                    (if (installed) "Uninstall it from this phone (Android asks first), or only stop Yoink from managing it and leave it installed."
                    else if (app.parent.isNotEmpty()) "Yoink will stop downloading it. An APK it saved stays in the APK folder."
                    else if (app.downloadOnly) "Yoink will stop managing it. An APK it saved stays in the APK folder."
                    else "Yoink will stop managing it.") +
                        if (model.extras(app.id).isEmpty()) "" else " Its additional downloads go from the list too; the APKs saved stay in the APK folder.",
                    style = MaterialTheme.typography.bodyMedium,
                )
            },
            confirmButton = {
                if (installed) TextButton(onClick = {
                    removing = null
                    model.beginUninstall(app.id)?.let(onUninstall)
                }) { Text("Uninstall", color = Palette.danger) }
            },
            dismissButton = {
                Row {
                    TextButton(onClick = { removing = null; model.stopManaging(app.id) }) {
                        Text(if (installed) "Stop managing" else "Remove", color = look.text)
                    }
                    TextButton(onClick = { removing = null }) { Text("Cancel", color = look.textDim) }
                }
            },
            containerColor = Palette.bg,
        )
    }
}

/** One line for the whole list, coloured like the cards' badges: so an update shows without scrolling. */
@Composable
private fun summary(model: YoinkModel): Pair<String, androidx.compose.ui.graphics.Color> {
    val look = LocalLook.current
    if (model.checking) return "Checking for updates…" to look.paintB
    val working = model.busy.filterValues { !it.checking }.keys.map { model.app(it)?.parent?.ifEmpty { null } ?: it }.distinct().size
    if (working > 0) return "Working on $working app${if (working == 1) "" else "s"}…" to look.paintB
    val statuses = model.apps.map { model.status(it) }
    val updates = model.updatable.size
    val missing = model.apps.count { !it.downloadOnly && model.status(it) == Status.NotInstalled }
    val unsaved = model.apps.count { it.downloadOnly && model.status(it) == Status.NotInstalled }
    val unknown = statuses.count { it == Status.Unknown }
    val errors = model.apps.count { it.error.isNotEmpty() }
    val parts = buildList {
        if (updates > 0) add("$updates update${if (updates == 1) "" else "s"} available")
        if (errors > 0) add("$errors error${if (errors == 1) "" else "s"}")
        if (missing > 0) add("$missing not installed")
        if (unsaved > 0) add("$unsaved not downloaded")
        if (unknown > 0 && isEmpty()) add("$unknown not checked yet")
    }
    return when {
        updates > 0 -> parts.joinToString(" · ") to look.accent
        errors > 0 -> parts.joinToString(" · ") to Palette.danger
        missing > 0 || unsaved > 0 || unknown > 0 -> parts.joinToString(" · ") to look.textDim
        else -> "Everything up to date" to Palette.ok
    }
}

@Composable
private fun SummaryPill(text: String, color: androidx.compose.ui.graphics.Color) {
    Text(
        text,
        color = color,
        style = MaterialTheme.typography.bodyMedium,
        maxLines = 1,
        overflow = TextOverflow.Ellipsis,
        modifier = Modifier
            .clip(RoundedCornerShape(50))
            .background(color.copy(alpha = 0.12f))
            .border(1.dp, color.copy(alpha = 0.35f), RoundedCornerShape(50))
            .padding(horizontal = 14.dp, vertical = 6.dp),
    )
}

/** Picks the order of the list, as the desktop's Sort button does. */
@Composable
private fun SortButton(model: YoinkModel) {
    var open by remember { mutableStateOf(false) }
    Box {
        BigButton(
            "Sort: ${model.sort.label}" + if (model.sortReversed) " (reversed)" else "",
            onClick = { open = true },
        )
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = Palette.bg) {
            for (s in Sort.entries) {
                DropdownMenuItem(
                    text = { Text(s.label) },
                    onClick = { open = false; model.chooseSort(s) },
                    trailingIcon = { if (s == model.sort) Icon(Icons.Default.Check, "Selected") },
                )
            }
            HorizontalDivider(color = Palette.border)
            DropdownMenuItem(
                text = { Text("Reverse order") },
                onClick = { open = false; model.changeSortReversed(!model.sortReversed) },
                trailingIcon = { if (model.sortReversed) Icon(Icons.Default.Check, "On") },
            )
        }
    }
}

/** Makes groups, and picks how the list is split into them, as the desktop's Groups button does. */
@Composable
private fun GroupsButton(model: YoinkModel) {
    var open by remember { mutableStateOf(false) }
    Box {
        BigButton("Groups", onClick = { open = true })
        DropdownMenu(expanded = open, onDismissRequest = { open = false }, containerColor = Palette.bg) {
            for (g in Grouping.entries) {
                DropdownMenuItem(
                    text = { Text(g.label) },
                    onClick = { open = false; model.chooseGrouping(g) },
                    trailingIcon = { if (g == model.groupBy) Icon(Icons.Default.Check, "Selected") },
                )
            }
            HorizontalDivider(color = Palette.border)
            DropdownMenuItem(text = { Text("New group…") }, onClick = { open = false; model.openGroup() })
        }
    }
}

/** The line above a section of the list: a tap folds it away. */
@Composable
private fun GroupHeader(model: YoinkModel, s: Section) {
    val look = LocalLook.current
    val folded = s.key in model.collapsed
    val updates = s.apps.count { model.updatesOf(it).isNotEmpty() }
    Row(
        Modifier.fillMaxWidth().heightIn(min = 44.dp).clip(Radius)
            .clickable(onClickLabel = if (folded) "Show its apps" else "Fold it away") { model.fold(s.key) },
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(8.dp),
    ) {
        Icon(
            if (folded) Icons.AutoMirrored.Filled.KeyboardArrowRight else Icons.Default.KeyboardArrowDown,
            null, tint = look.textDim, modifier = Modifier.size(22.dp),
        )
        Text(
            s.name.ifEmpty { "Not in a group" },
            style = MaterialTheme.typography.bodyLarge,
            color = if (s.name.isEmpty()) look.textDim else look.text,
            maxLines = 1,
            overflow = TextOverflow.Ellipsis,
            modifier = Modifier.weight(1f, fill = false),
        )
        Dim("${s.apps.size} app${if (s.apps.size == 1) "" else "s"}", maxLines = 1)
        if (updates > 0) Badge("$updates update${if (updates == 1) "" else "s"}", look.accent)
        if (model.groupBy == Grouping.Group && s.name.isNotEmpty()) {
            Spacer1()
            RoundIconButton(Icons.Default.Edit, "Edit the group ${s.name}", { model.openGroup(s.name) })
        }
    }
}

@Composable
private fun AppRow(model: YoinkModel, app: AppEntry, onRemove: (AppEntry) -> Unit) {
    val look = LocalLook.current
    val context = LocalContext.current
    // A check only changes the badge: the card keeps its size and buttons so the list doesn't jump.
    val checking = model.busy[app.id]?.checking == true
    val busy = model.busy[app.id]?.takeUnless { it.checking }
    val status = model.status(app)
    val present = model.present[app.packageName]
    val extras = model.extras(app.id)
    var menu by remember { mutableStateOf(false) }
    var showExtras by remember { mutableStateOf(false) }

    Panel(padding = PaddingValues(start = 12.dp, top = 12.dp, bottom = 12.dp, end = 4.dp)) {
        Row(verticalAlignment = Alignment.CenterVertically) {
            AppIcon(model, app, present != null)
            Spacer(Modifier.width(12.dp))
            Column(Modifier.weight(1f)) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Text(
                        app.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis,
                        modifier = Modifier.weight(1f, fill = false),
                    )
                    if (extras.isNotEmpty()) ExtrasMark(model, extras) { showExtras = true }
                }
                Dim("${app.source} · ${app.channel.label}", maxLines = 1)
                Spacer(Modifier.height(4.dp))
                Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                    StatusBadge(app, status, checking)
                    if (app.downloadOnly) Dim(
                        listOfNotNull("Download only", app.installed?.versionName?.ifEmpty { null }, app.installed?.version).joinToString(" · "),
                        maxLines = 1,
                    ) else if (present != null) Dim(present.versionName.ifEmpty { "?" } + (app.installed?.version?.let { " · $it" } ?: ""), maxLines = 1)
                }
            }
            // One button for the card: the app, and its additional downloads.
            val updates = model.updatesOf(app)
            val missing = model.missingOf(app)
            when {
                busy != null || extras.any { model.busy[it.id]?.checking == false } -> {}
                app in missing ->
                    BigButton(
                        if (app.downloadOnly) "Download" else "Install",
                        enabled = !model.planning, onClick = { model.prepare((missing + updates).map { it.id }) },
                    )
                updates.isNotEmpty() ->
                    BigButton("Update", primary = true, enabled = !model.planning, onClick = { model.prepare(updates.map { it.id }) })
                missing.isNotEmpty() ->
                    BigButton("Download", enabled = !model.planning, onClick = { model.prepare(missing.map { it.id }) })
            }
            Box {
                RoundIconButton(Icons.Default.MoreVert, "More", { menu = true })
                DropdownMenu(expanded = menu, onDismissRequest = { menu = false }, containerColor = Palette.bg) {
                    if (present != null) {
                        context.packageManager.getLaunchIntentForPackage(app.packageName)?.let { launch ->
                            DropdownMenuItem(text = { Text("Open") }, onClick = { menu = false; context.startActivity(launch) })
                        }
                    }
                    DropdownMenuItem(text = { Text("Check for updates") }, onClick = { menu = false; model.checkOne(app.id) })
                    val again = present != null || (app.downloadOnly && app.installed != null)
                    DropdownMenuItem(
                        text = {
                            Text(
                                if (app.downloadOnly) { if (again) "Download again" else "Download" }
                                else if (again) "Force update (reinstall)" else "Install"
                            )
                        },
                        onClick = { menu = false; model.prepare(listOf(app.id), reinstall = again) },
                    )
                    DropdownMenuItem(text = { Text("Edit…") }, onClick = { menu = false; model.openEditor(app.id) })
                    DropdownMenuItem(text = { Text("Add a download…") }, onClick = { menu = false; model.addExtra(app.id) })
                    if (extras.isNotEmpty()) {
                        DropdownMenuItem(text = { Text("Additional downloads…") }, onClick = { menu = false; showExtras = true })
                    }
                    app.latest?.web?.takeIf { it.isNotEmpty() }?.let { web ->
                        DropdownMenuItem(text = { Text("Release page") }, onClick = { menu = false; openUrl(context, web) })
                    }
                    DropdownMenuItem(text = { Text("Repository") }, onClick = { menu = false; openUrl(context, app.web) })
                    DropdownMenuItem(text = { Text("Remove…", color = Palette.danger) }, onClick = { menu = false; onRemove(app) })
                }
            }
        }
        EntryState(model, app, busy, status)
        // Only while one is being downloaded, for its progress and Cancel; the rest is in the dialog.
        for (extra in extras) key(extra.id) {
            model.busy[extra.id]?.takeUnless { it.checking }?.let { EntryState(model, extra, it, model.status(extra)) }
        }
    }
    if (showExtras && extras.isNotEmpty()) ExtrasDialog(model, app, extras, onRemove, onDismiss = { showExtras = false })
}

/**
 * Next to an app's name: updating it also downloads other APKs. In the accent
 * colour when one of them is new, in red when one failed; a tap lists them.
 */
@Composable
private fun ExtrasMark(model: YoinkModel, extras: List<AppEntry>, onClick: () -> Unit) {
    val look = LocalLook.current
    val failed = extras.any { it.error.isNotEmpty() }
    val fresh = extras.any { it.latest != null && model.status(it) in setOf(Status.UpdateAvailable, Status.NotInstalled) }
    val tint = if (failed) Palette.danger else if (fresh) look.accent else look.textDim
    val state = if (failed) ", one failed" else if (fresh) ", one is new" else ""
    Row(
        Modifier.padding(start = 6.dp).clip(RoundedCornerShape(6.dp))
            .clickable(onClickLabel = "Show them", onClick = onClick)
            .semantics { contentDescription = "Also downloads ${extras.size} more APK${if (extras.size == 1) "" else "s"}$state" }
            .padding(horizontal = 4.dp),
        verticalAlignment = Alignment.CenterVertically,
    ) {
        Icon(Icons.Default.Add, null, tint = tint, modifier = Modifier.size(12.dp))
        Icon(painterResource(R.drawable.ic_download), null, tint = tint, modifier = Modifier.size(18.dp))
    }
}

/** An app's additional downloads, how each stands, and their menus. */
@Composable
private fun ExtrasDialog(model: YoinkModel, app: AppEntry, extras: List<AppEntry>, onRemove: (AppEntry) -> Unit, onDismiss: () -> Unit) {
    val look = LocalLook.current
    AlertDialog(
        onDismissRequest = onDismiss,
        containerColor = Palette.popup,
        title = { Text("${app.name} also downloads", color = look.text) },
        text = {
            Column(Modifier.verticalScroll(rememberScrollState()), verticalArrangement = Arrangement.spacedBy(8.dp)) {
                for (extra in extras) key(extra.id) { ExtraRow(model, extra, onRemove = { onRemove(extra) }, onLeave = onDismiss) }
            }
        },
        confirmButton = { TextButton(onClick = onDismiss) { Text("Close", color = look.accent) } },
        dismissButton = {
            TextButton(onClick = { onDismiss(); model.addExtra(app.id) }) { Text("Add a download…", color = look.text) }
        },
    )
}

/** An additional download: its file, how it stands, and a menu of its own. [onLeave] closes the dialog it is in. */
@Composable
private fun ExtraRow(model: YoinkModel, extra: AppEntry, onRemove: () -> Unit, onLeave: () -> Unit) {
    val context = LocalContext.current
    val checking = model.busy[extra.id]?.checking == true
    val busy = model.busy[extra.id]?.takeUnless { it.checking }
    val status = model.status(extra)
    val again = extra.installed != null
    var menu by remember { mutableStateOf(false) }
    Row(verticalAlignment = Alignment.CenterVertically) {
        Column(Modifier.weight(1f)) {
            Text(extra.fileLabel, style = MaterialTheme.typography.bodyMedium, maxLines = 1, overflow = TextOverflow.Ellipsis)
            Spacer(Modifier.height(4.dp))
            Row(verticalAlignment = Alignment.CenterVertically, horizontalArrangement = Arrangement.spacedBy(6.dp)) {
                StatusBadge(extra, status, checking)
                extra.installed?.let { i ->
                    Dim(listOf(i.versionName, i.version).filter { it.isNotEmpty() }.joinToString(" · "), maxLines = 1)
                }
            }
        }
        Box {
            RoundIconButton(Icons.Default.MoreVert, "More for ${extra.fileLabel}", { menu = true })
            DropdownMenu(expanded = menu, onDismissRequest = { menu = false }, containerColor = Palette.bg) {
                DropdownMenuItem(
                    text = { Text(if (again) "Download again" else "Download") },
                    onClick = { menu = false; onLeave(); model.prepare(listOf(extra.id), reinstall = again) },
                )
                DropdownMenuItem(text = { Text("Edit…") }, onClick = { menu = false; onLeave(); model.openEditor(extra.id) })
                extra.latest?.web?.takeIf { it.isNotEmpty() }?.let { web ->
                    DropdownMenuItem(text = { Text("Release page") }, onClick = { menu = false; openUrl(context, web) })
                }
                DropdownMenuItem(text = { Text("Remove…", color = Palette.danger) }, onClick = { menu = false; onLeave(); onRemove() })
            }
        }
    }
    EntryState(model, extra, busy, status)
}

@Composable
private fun StatusBadge(app: AppEntry, status: Status, checking: Boolean) {
    val look = LocalLook.current
    if (checking) Badge("Checking…", look.textDim) else when (status) {
        Status.NotInstalled -> Badge(if (app.downloadOnly) "Not downloaded" else "Not installed", look.textDim)
        Status.UpdateAvailable -> Badge("Update: ${app.latest?.version}", look.accent)
        Status.UpToDate -> Badge("Up to date", Palette.ok)
        Status.Unknown -> Badge("Not checked", look.textDim)
    }
}

/** Under an entry: the progress of what it is doing, else its error or the note on its build. */
@Composable
private fun EntryState(model: YoinkModel, app: AppEntry, busy: Busy?, status: Status) {
    Column {
        if (busy != null) {
            Spacer(Modifier.height(10.dp))
            Row(Modifier.padding(end = 8.dp), verticalAlignment = Alignment.CenterVertically) {
                Column(Modifier.weight(1f)) {
                    val label = if (busy.total > 0) "${busy.label} · ${formatSize(busy.done)} of ${formatSize(busy.total)}" else busy.label
                    Dim(label, maxLines = 1)
                    Spacer(Modifier.height(6.dp))
                    Meter(if (busy.total > 0) busy.done.toFloat() / busy.total else if (busy.waiting) 0f else null)
                }
                if (busy.cancellable) RoundIconButton(Icons.Default.Close, "Cancel", { model.cancel(app.id) })
            }
        }
        val note = app.latest?.note.orEmpty().let {
            if (app.id in model.watched && awaitsBuild(it)) {
                it.replace("a newer build", "waiting for a newer build").replace(") is in progress", ")")
            } else it
        }
        if (app.error.isNotEmpty() && busy == null) {
            Spacer(Modifier.height(8.dp))
            Dim(app.error, color = Palette.danger, modifier = Modifier.padding(end = 8.dp))
        } else if (note.isNotEmpty() && busy == null && (status != Status.UpToDate || noteStandsOut(note))) {
            Spacer(Modifier.height(8.dp))
            Dim(note, color = if (noteStandsOut(note)) Palette.warn else null, modifier = Modifier.padding(end = 8.dp))
        }
    }
}

/**
 * The installed app's own icon, or the repository's (or the owner's avatar)
 * until then; the repository's or the user's own image when the app is set so.
 */
@Composable
fun AppIcon(model: YoinkModel, app: AppEntry, installed: Boolean, size: androidx.compose.ui.unit.Dp = 48.dp) {
    val context = LocalContext.current
    val iconFile = model.iconFile(app.id)
    val bitmap: ImageBitmap? = remember(app.packageName, installed, iconFile.exists(), model.apps) {
        val fromPackage = if (installed && app.icon == AppEntry.ICON_AUTO) runCatching {
            drawableBitmap(context.packageManager.getApplicationIcon(app.packageName), 144)
        }.getOrNull() else null
        fromPackage ?: runCatching { BitmapFactory.decodeFile(iconFile.path)?.asImageBitmap() }.getOrNull()
    }
    val shape = RoundedCornerShape(12.dp)
    if (bitmap != null) {
        Image(bitmap, null, Modifier.size(size).clip(shape))
    } else {
        Box(
            Modifier.size(size).clip(shape).background(Palette.surface).border(1.dp, Palette.borderStrong, shape),
            contentAlignment = Alignment.Center,
        ) {
            Text(app.name.take(1).uppercase(), style = MaterialTheme.typography.titleMedium, color = LocalLook.current.paintB)
        }
    }
}

private fun drawableBitmap(d: android.graphics.drawable.Drawable, size: Int): ImageBitmap {
    val b = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
    d.setBounds(0, 0, size, size)
    d.draw(Canvas(b))
    return b.asImageBitmap()
}

fun openUrl(context: Context, url: String) {
    runCatching { context.startActivity(Intent(Intent.ACTION_VIEW, Uri.parse(url))) }
}

fun openInstallPermission(context: Context) {
    runCatching {
        context.startActivity(
            Intent(android.provider.Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES, Uri.parse("package:${context.packageName}"))
        )
    }
}
