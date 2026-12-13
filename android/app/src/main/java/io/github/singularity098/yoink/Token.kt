package io.github.singularity098.yoink

import org.json.JSONArray
import org.json.JSONObject
import java.security.MessageDigest

/** Something worth knowing about the token's reach (src/secret.rs). */
data class TokenWarning(
    val text: String,
    /** It only reads more than Yoink needs, so once read it can be put away. A token that can write keeps it. */
    val dismissible: Boolean,
)

/** What a check of the token found: whether GitHub takes it, and a warning when it can do more than Yoink needs. */
data class TokenCheck(val note: String, val warning: TokenWarning?)

/** Checking the GitHub token, as the desktop app does (src/secret.rs). */
object Token {
    /** A short fingerprint of a token, to remember a dismissed warning by without keeping the token. */
    fun fingerprint(token: String): String =
        MessageDigest.getInstance("SHA-256").digest(token.trim().toByteArray()).take(8)
            .joinToString("") { "%02x".format(it) }

    private fun readOnlyScope(s: String) = s.startsWith("read:") || s == "user:email"

    /**
     * Asks GitHub about the token. Yoink only reads releases, Actions runs and
     * their files, so a token that can write, or see private repositories, is
     * worth less to Yoink than it would be to whoever took it. Blocking.
     */
    fun check(token: String): TokenCheck {
        val scopes: String?
        val body: String
        try {
            val c = Http.open("https://api.github.com/rate_limit", "application/vnd.github+json", token)
            try {
                // Classic tokens (and OAuth ones) list their scopes; fine-grained ones don't send the header.
                scopes = c.getHeaderField("x-oauth-scopes")
                body = c.inputStream.use { it.readBytes().decodeToString() }
            } finally {
                c.disconnect()
            }
        } catch (e: Exception) {
            return TokenCheck("It did not work: ${e.message?.lines()?.firstOrNull().orEmpty()}", null)
        }
        val core = runCatching { JSONObject(body).getJSONObject("resources").getJSONObject("core") }.getOrNull()
        val limit = core?.optLong("limit", -1) ?: -1
        val left = core?.optLong("remaining", -1) ?: -1
        if (limit <= 60 || left < 0) return TokenCheck("GitHub did not take it as a token (still 60 requests an hour).", null)
        val note = "It works: $left of $limit requests left this hour."
        val seesPrivate = if (scopes != null) null else runCatching {
            JSONArray(Http.getText("https://api.github.com/user/repos?visibility=private&per_page=1", token)).length() > 0
        }.getOrNull()
        return TokenCheck(note, warning(scopes, seesPrivate))
    }

    /** The warning for a token with these classic scopes (null: a fine-grained token) that can or cannot see private repositories. */
    fun warning(scopes: String?, seesPrivate: Boolean?): TokenWarning? {
        if (scopes == null) {
            // GitHub doesn't tell what a fine-grained token may do, only what it can see.
            return if (seesPrivate == true) TokenWarning(
                "This token can see private repositories. If Yoink only needs public ones, a fine-grained token " +
                    "limited to public repositories is safer if it leaks. Yoink cannot tell a fine-grained token's " +
                    "permissions: dismiss this only if it is read-only.",
                dismissible = true,
            ) else null
        }
        val list = scopes.split(',').map { it.trim() }.filter { it.isNotEmpty() }
        if (list.isEmpty()) return null
        return if (list.all(::readOnlyScope)) TokenWarning(
            "This token can read more than Yoink needs (${list.joinToString(", ")}), though it cannot change anything. " +
                "For public repositories, a classic token with no scopes is enough.",
            dismissible = true,
        ) else TokenWarning(
            "This token has more access than Yoink needs (${list.joinToString(", ")}). If it leaked, it could be used " +
                "to change your repositories or account. For public repositories, a classic token with no scopes is enough.",
            dismissible = false,
        )
    }
}
