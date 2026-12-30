package io.github.singularity098.yoink.ui

import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.PaddingValues
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.height
import androidx.compose.foundation.layout.imePadding
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.foundation.selection.toggleable
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.filled.ArrowBack
import androidx.compose.material3.Checkbox
import androidx.compose.material3.CheckboxDefaults
import androidx.compose.material3.MaterialTheme
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.remember
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.input.ImeAction
import androidx.compose.ui.text.input.KeyboardCapitalization
import androidx.compose.ui.text.style.TextOverflow
import androidx.compose.ui.unit.dp
import io.github.singularity098.yoink.GroupEdit
import io.github.singularity098.yoink.Groups
import io.github.singularity098.yoink.YoinkModel

/** Making a group of apps, or changing one: its name, and which apps are in it. */
@Composable
fun GroupScreen(model: YoinkModel, e: GroupEdit, padding: PaddingValues) {
    val look = LocalLook.current
    val apps = remember(model.apps) { model.cards.sortedBy { it.name.lowercase() } }
    Column(Modifier.fillMaxSize().padding(padding).imePadding()) {
        Row(Modifier.fillMaxWidth().padding(horizontal = 6.dp, vertical = 6.dp), verticalAlignment = Alignment.CenterVertically) {
            RoundIconButton(Icons.AutoMirrored.Filled.ArrowBack, "Back", { model.closeGroup() })
            Text(if (e.old.isEmpty()) "New group" else "Edit group", style = MaterialTheme.typography.titleMedium)
            Spacer1()
            if (e.old.isNotEmpty()) BigButton("Delete group", onClick = { model.deleteGroup(e) }, modifier = Modifier.padding(end = 10.dp))
        }
        Column(Modifier.padding(horizontal = 16.dp)) {
            Field(
                value = e.name,
                onChange = { e.name = it; e.error = "" },
                label = "Name",
                placeholder = "Audio tools, say",
                keyboardOptions = KeyboardOptions(capitalization = KeyboardCapitalization.Sentences, imeAction = ImeAction.Done),
            )
            Spacer(Modifier.height(10.dp))
            Dim("Tick the apps in it. An app is in one group at a time.")
        }
        LazyColumn(Modifier.weight(1f).fillMaxWidth(), contentPadding = PaddingValues(horizontal = 16.dp, vertical = 8.dp)) {
            items(apps, key = { it.id }) { app ->
                Row(
                    Modifier.fillMaxWidth().clip(Radius).toggleable(app.id in e.members, role = Role.Checkbox) { on ->
                        e.members = if (on) e.members + app.id else e.members - app.id
                        e.error = ""
                    }.padding(vertical = 8.dp, horizontal = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Checkbox(
                        app.id in e.members, onCheckedChange = null,
                        colors = CheckboxDefaults.colors(
                            checkedColor = look.paintB, uncheckedColor = Palette.borderStrong, checkmarkColor = Palette.onPaint,
                        ),
                    )
                    Spacer(Modifier.width(12.dp))
                    Column(Modifier.weight(1f)) {
                        Text(app.name, style = MaterialTheme.typography.bodyLarge, maxLines = 1, overflow = TextOverflow.Ellipsis)
                        val other = app.group.takeIf { it.isNotEmpty() && !Groups.same(it, e.old) }
                        Dim(app.source + (other?.let { " · now in $it" } ?: ""), maxLines = 1)
                    }
                }
            }
        }
        if (e.error.isNotEmpty()) Dim(e.error, color = Palette.danger, modifier = Modifier.padding(horizontal = 16.dp))
        Row(Modifier.fillMaxWidth().padding(16.dp), horizontalArrangement = Arrangement.spacedBy(10.dp)) {
            BigButton("Cancel", onClick = { model.closeGroup() }, modifier = Modifier.weight(1f))
            BigButton("Save", primary = true, onClick = { model.saveGroup(e) }, modifier = Modifier.weight(1f))
        }
    }
}
