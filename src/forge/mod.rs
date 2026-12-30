//! Where apps are published. A forge finds the newest build a deployment
//! wants, lists the files a channel offers (for picking one when adding an
//! app), downloads, and finds an icon. GitHub is the only one so far; others
//! (GitLab, Codeberg, plain URLs) implement the same trait.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use crate::library::{Channel, IconSource, Source};

pub mod github;

/// The build a deployment would install now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Remote {
    /// Identifies the build: a different key from the installed one is an
    /// update.
    pub key: String,
    /// The version as shown: a release tag, or a run number and commit.
    pub version: String,
    /// The file downloaded.
    pub file_name: String,
    pub size: u64,
    pub url: String,
    pub accept: String,
    /// Only downloadable with a token (Actions artifacts).
    pub needs_token: bool,
    /// Where a SHA-256 for the file was published, if anywhere.
    pub checksum: Option<ChecksumSource>,
    /// Something worth knowing ("a newer build is in progress").
    pub note: String,
    /// The release or run's page.
    pub web: String,
    pub published: String,
}

/// Whether a note says a newer build is on its way: shown highlighted, so it
/// is not missed.
pub fn note_stands_out(note: &str) -> bool {
    note.contains("newer build")
}

/// Whether a build's note, or the error in place of a build, says one is
/// being built whose file is not uploaded yet: worth looking again soon.
pub fn awaits_build(text: &str) -> bool {
    note_stands_out(text) || text.contains("is not uploaded yet")
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChecksumSource {
    pub url: String,
    pub accept: String,
}

/// A file a channel offers.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    pub name: String,
    pub size: u64,
}

/// What a channel offers now, for picking.
#[derive(Clone, Debug, Default)]
pub struct Offer {
    pub files: Vec<Candidate>,
    /// The release tag, or the run, the files are from.
    pub version: String,
    pub note: String,
}

#[derive(Clone, Debug, Default)]
pub struct RepoInfo {
    pub name: String,
    pub description: String,
    pub default_branch: String,
    /// The workflows' file names (Actions).
    pub workflows: Vec<String>,
}

pub struct Icon {
    pub bytes: Vec<u8>,
    pub ext: &'static str,
    pub source: IconSource,
}

pub trait Forge: Send {
    fn info(&self) -> anyhow::Result<RepoInfo>;
    fn offer(&self, channel: &Channel) -> anyhow::Result<Offer>;
    fn resolve(&self, channel: &Channel, pattern: &str) -> anyhow::Result<Remote>;
    fn download(
        &self,
        url: &str,
        accept: &str,
        dest: &Path,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, Option<u64>),
    ) -> anyhow::Result<()>;
    fn fetch_small(&self, url: &str, accept: &str) -> anyhow::Result<Vec<u8>>;
    fn icon(&self) -> anyhow::Result<Option<Icon>>;
}

pub fn forge(source: &Source, token: Option<String>) -> Box<dyn Forge> {
    match source {
        Source::Github { owner, repo } => Box::new(github::GitHub::new(owner, repo, token)),
    }
}

/// The image type of `bytes`, by its first bytes.
pub fn image_ext(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("png")
    } else if bytes.starts_with(&[0xff, 0xd8, 0xff]) {
        Some("jpg")
    } else {
        let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
        head.contains("<svg").then_some("svg")
    }
}

/// An image's address as typed, ready to fetch: always HTTPS, and GitHub's
/// page about a file (`/blob/`) becomes the file itself (`/raw/`). None: not
/// a web address.
pub fn icon_url(text: &str) -> Option<String> {
    let text = text.trim();
    let rest = match text.split_once("://") {
        Some((scheme, rest)) if ["http", "https"].iter().any(|s| scheme.eq_ignore_ascii_case(s)) => rest,
        Some(_) => return None,
        None => text,
    };
    let (host, path) = rest.split_once('/')?;
    if !host.contains('.') || path.is_empty() || text.contains(char::is_whitespace) {
        return None;
    }
    if ["github.com", "www.github.com"].iter().any(|h| host.eq_ignore_ascii_case(h)) {
        let parts: Vec<&str> = path.splitn(4, '/').collect();
        if let [owner, repo, "blob", file] = parts[..] {
            let file = file.split(['?', '#']).next().unwrap_or(file);
            return Some(format!("https://github.com/{owner}/{repo}/raw/{file}"));
        }
    }
    Some(format!("https://{host}/{path}"))
}

/// Fetches the image at an address the user gave, with its type. No token is
/// sent: it can be any site's.
pub fn fetch_icon(text: &str) -> anyhow::Result<(Vec<u8>, &'static str)> {
    const LIMIT: u64 = 4_000_000;
    let url = icon_url(text).ok_or_else(|| anyhow::anyhow!("that is not a web address: paste an image's, starting with https://"))?;
    let bytes = crate::http::get_bytes(&url, "image/*,*/*;q=0.8", &crate::http::Auth::default(), LIMIT + 1)
        .map_err(|e| match crate::http::status_of(&e) {
            // The message is worded for GitHub's API.
            Some(code) => anyhow::anyhow!("the site answered {code} for that address"),
            None => e,
        })?;
    if bytes.len() as u64 > LIMIT {
        anyhow::bail!("that file is too large for an icon (over 4 MB)");
    }
    let ext = image_ext(&bytes)
        // A page that shows a picture has one somewhere inside.
        .filter(|e| *e != "svg" || !is_html(&bytes))
        .ok_or_else(|| anyhow::anyhow!("there is no PNG, JPEG or SVG image at that address"))?;
    Ok((bytes, ext))
}

fn is_html(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]).to_ascii_lowercase();
    head.contains("<!doctype html") || head.contains("<html")
}

/// The SHA-256 for `file_name` in a checksum file: `hash  name` lines
/// (sha256sum's format, `*name` too), `SHA256 (name) = hash` ones (BSD's, or
/// `sha256sum --tag`), or a lone hash.
pub fn find_checksum(text: &str, file_name: &str) -> Option<String> {
    let is_hash = |s: &str| s.len() == 64 && s.chars().all(|c| c.is_ascii_hexdigit());
    let mut lone = None;
    let mut lines = 0;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        lines += 1;
        if let Some((name, hash)) = line.strip_prefix("SHA256 (").and_then(|r| r.rsplit_once(") = ")) {
            if is_hash(hash) && name.rsplit('/').next() == Some(file_name) {
                return Some(hash.to_ascii_lowercase());
            }
            continue;
        }
        let mut parts = line.split_whitespace();
        let first = parts.next().unwrap_or("");
        let rest: Vec<&str> = parts.collect();
        if is_hash(first) {
            if rest.is_empty() {
                lone = Some(first.to_ascii_lowercase());
            } else {
                let name = rest.join(" ");
                let name = name.trim_start_matches('*');
                let base = name.rsplit('/').next().unwrap_or(name);
                if base == file_name {
                    return Some(first.to_ascii_lowercase());
                }
            }
        }
    }
    if lines == 1 {
        lone
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn awaited_builds() {
        assert!(awaits_build("a newer build (#12) is in progress"));
        assert!(awaits_build("a newer build (#12) is in progress; run #11 failed (this file is finished)"));
        assert!(awaits_build("run #12 is in progress and app-* is not uploaded yet; no earlier build has it"));
        // The file is there already.
        assert!(!awaits_build("from run #12, still in progress (this file is finished)"));
        assert!(!awaits_build("no artifact matching app-* in the last 30 runs"));
        assert!(!awaits_build(""));
    }

    #[test]
    fn checksums() {
        let h = "a".repeat(64);
        let g = "b".repeat(64);
        let text = format!("{h}  app.tar.gz\n{g} *other.zip\n");
        assert_eq!(find_checksum(&text, "app.tar.gz"), Some(h.clone()));
        assert_eq!(find_checksum(&text, "other.zip"), Some(g));
        assert_eq!(find_checksum(&text, "none"), None);
        assert_eq!(find_checksum(&format!("{h}\n"), "x"), Some(h.clone()));
        assert_eq!(find_checksum(&format!("{h}  dist/app.tar.gz"), "app.tar.gz"), Some(h.clone()));
        let bsd = format!("SHA256 (app.tar.gz) = {h}\n");
        assert_eq!(find_checksum(&bsd, "app.tar.gz"), Some(h));
        assert_eq!(find_checksum(&bsd, "other.zip"), None);
    }

    #[test]
    fn icon_urls() {
        let blob = "https://github.com/a/b/blob/main/x/icon.png";
        assert_eq!(icon_url(blob).as_deref(), Some("https://github.com/a/b/raw/main/x/icon.png"));
        assert_eq!(icon_url(&format!(" {blob}?raw=true ")).as_deref(), Some("https://github.com/a/b/raw/main/x/icon.png"));
        assert_eq!(icon_url("http://x.org/i.svg?v=2").as_deref(), Some("https://x.org/i.svg?v=2"));
        assert_eq!(icon_url("x.org/i.png").as_deref(), Some("https://x.org/i.png"));
        for bad in ["", "icon", "file:///etc/x.png", "https://x.org", "x.org/a b.png", "/home/me/i.png"] {
            assert_eq!(icon_url(bad), None, "{bad}");
        }
        assert!(is_html(b"<!DOCTYPE html><html><svg>") && !is_html(b"<svg xmlns="));
    }

    #[test]
    fn image_types() {
        assert_eq!(image_ext(b"\x89PNG\r\n\x1a\nxxxx"), Some("png"));
        assert_eq!(image_ext(b"<?xml version=\"1.0\"?><svg xmlns="), Some("svg"));
        assert_eq!(image_ext(b"GIF89a"), None);
    }
}
