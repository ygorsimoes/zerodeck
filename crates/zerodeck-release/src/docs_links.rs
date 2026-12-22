//! Check relative links in Markdown files against the tree they are shipped in.
//!
//! The checker ignores fenced code, inline code, HTML comments, absolute URLs and anchors. It validates
//! the destination file or directory, and checks the fragment against the headings of a local Markdown
//! target. This is intentionally small and runs in the release container and against an extracted
//! manual archive.

use std::collections::HashSet;
use std::fs;
use std::io;
use std::path::{Component, Path, PathBuf};

use regex::Regex;

/// The failures found while checking one documentation tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckReport {
    /// Human-readable failure lines in the order they were discovered.
    pub failures: Vec<String>,
}

struct Matcher {
    fenced: Regex,
    comment: Regex,
    inline_code: Regex,
    link: Regex,
    reference: Regex,
    html: Regex,
    heading: Regex,
    tag: Regex,
    invalid_slug: Regex,
    whitespace: Regex,
}

impl Matcher {
    fn new() -> io::Result<Self> {
        let compile = |pattern: &str| {
            Regex::new(pattern)
                .map_err(|error| io::Error::other(format!("internal regex: {error}")))
        };
        Ok(Self {
            fenced: compile(r"(?ms)^ {0,3}```[^\n]*\n.*?^ {0,3}```[^\n]*$")?,
            comment: compile(r"(?s)<!--.*?-->")?,
            inline_code: compile(r"`[^`\n]*`")?,
            link: compile(r#"\]\(\s*<?([^)\s>]+)>?(?:\s+["'][^"']*["'])?\s*\)"#)?,
            reference: compile(r"(?m)^\s{0,3}\[[^\]\n]+\]:\s*<?([^\s>]+)>?")?,
            html: compile(r#"\b(?:href|src|srcset)\s*=\s*"([^"]+)""#)?,
            heading: compile(r"(?m)^#{1,6}\s+(.+?)\s*#*\s*$")?,
            tag: compile(r"<[^>]+>")?,
            invalid_slug: compile(r"[^\w\s-]")?,
            whitespace: compile(r"\s")?,
        })
    }

    fn strip_non_content(&self, text: &str) -> String {
        let without_fences = self.fenced.replace_all(text, "");
        let without_comments = self.comment.replace_all(&without_fences, "");
        self.inline_code
            .replace_all(&without_comments, "")
            .into_owned()
    }

    fn slugify(&self, heading: &str) -> String {
        let without_tags = self.tag.replace_all(heading, "");
        let text = without_tags.replace('`', "").trim().to_lowercase();
        let cleaned = self.invalid_slug.replace_all(&text, "");
        self.whitespace.replace_all(&cleaned, "-").into_owned()
    }

    fn anchors(&self, path: &Path) -> HashSet<String> {
        let Ok(text) = fs::read_to_string(path) else {
            return HashSet::new();
        };
        let without_fences = self.fenced.replace_all(&text, "");
        let without_comments = self.comment.replace_all(&without_fences, "");
        let prepared = self
            .inline_code
            .replace_all(&without_comments, |captures: &regex::Captures<'_>| {
                captures[0].trim_matches('`').to_owned()
            })
            .into_owned();
        let mut counts: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
        let mut found = HashSet::new();
        for captures in self.heading.captures_iter(&prepared) {
            let Some(heading) = captures.get(1) else {
                continue;
            };
            let slug = self.slugify(heading.as_str());
            let occurrence = counts.get(&slug).copied().unwrap_or(0);
            counts.insert(slug.clone(), occurrence + 1);
            if occurrence == 0 {
                found.insert(slug);
            } else {
                found.insert(format!("{slug}-{occurrence}"));
            }
        }
        found
    }

    fn references(&self, text: &str) -> Vec<(usize, String)> {
        let stripped = self.strip_non_content(text);
        let mut found = Vec::new();
        for pattern in [&self.link, &self.reference] {
            for captures in pattern.captures_iter(&stripped) {
                let Some(group) = captures.get(1) else {
                    continue;
                };
                let line = stripped[..group.start()].matches('\n').count() + 1;
                found.push((line, group.as_str().trim().to_owned()));
            }
        }
        for captures in self.html.captures_iter(&stripped) {
            let Some(group) = captures.get(1) else {
                continue;
            };
            let line = stripped[..group.start()].matches('\n').count() + 1;
            let raw = group.as_str().trim();
            let value = if raw.contains(' ') {
                raw.split_whitespace().next().unwrap_or(raw)
            } else {
                raw
            };
            found.push((line, value.to_owned()));
        }
        found
    }
}

/// Checks relative links, local anchors and required files under `root`.
///
/// # Errors
///
/// Returns an error when `root` is not a directory or the documentation tree cannot be walked.
pub fn check(root: &Path, required: &[String]) -> io::Result<CheckReport> {
    let root = root.canonicalize()?;
    if !root.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("root is not a directory: {}", root.display()),
        ));
    }
    let matcher = Matcher::new()?;
    let mut failures = Vec::new();
    for name in required {
        if !root.join(name).exists() {
            failures.push(format!("missing required documentation: {name}"));
        }
    }
    let mut sources = Vec::new();
    collect_markdown(&root, &root, &mut sources)?;
    sources.sort();
    for source in sources {
        let text = match fs::read_to_string(&source) {
            Ok(text) => text,
            Err(error) => {
                failures.push(format!("{}: unreadable: {error}", source.display()));
                continue;
            }
        };
        for (line, raw) in matcher.references(&text) {
            let parsed = split_url(&raw);
            if parsed.absolute {
                continue;
            }
            if parsed.path.is_empty() && parsed.fragment.is_empty() {
                continue;
            }
            let destination = if parsed.path.is_empty() {
                source.clone()
            } else {
                let target = percent_decode(&parsed.path);
                let joined = if target.starts_with('/') {
                    root.join(target.trim_start_matches('/'))
                } else {
                    source
                        .parent()
                        .map_or_else(|| root.clone(), Path::to_path_buf)
                        .join(&target)
                };
                resolve_link_path(&joined)
            };
            if !destination.exists() {
                failures.push(format!("broken link: {}:{line}: {raw}", source.display()));
                continue;
            }
            if !parsed.fragment.is_empty()
                && destination.is_file()
                && destination.extension().and_then(|value| value.to_str()) == Some("md")
                && !matcher.anchors(&destination).contains(&parsed.fragment)
            {
                failures.push(format!("broken anchor: {}:{line}: {raw}", source.display()));
            }
        }
    }
    Ok(CheckReport { failures })
}

fn is_ignored(relative: &Path) -> bool {
    const IGNORED: &[&str] = &[
        ".git",
        "node_modules",
        "target",
        ".superpowers",
        ".ci-cache",
        "website",
    ];
    let parts: Vec<String> = relative
        .components()
        .map(|component| component.as_os_str().to_string_lossy().into_owned())
        .collect();
    if parts.iter().any(|part| IGNORED.contains(&part.as_str())) {
        return true;
    }
    parts.len() >= 2 && parts[0] == "docs" && parts[1] == "superpowers"
}

fn collect_markdown(root: &Path, directory: &Path, out: &mut Vec<PathBuf>) -> io::Result<()> {
    let mut entries: Vec<_> = fs::read_dir(directory)?.collect::<Result<Vec<_>, _>>()?;
    entries.sort_by_key(std::fs::DirEntry::file_name);
    for entry in entries {
        let path = entry.path();
        let relative = path.strip_prefix(root).unwrap_or(&path);
        if is_ignored(relative) {
            continue;
        }
        let file_type = entry.file_type()?;
        if file_type.is_dir() {
            collect_markdown(root, &path, out)?;
        } else if path.is_file() && path.extension().and_then(|value| value.to_str()) == Some("md")
        {
            out.push(path);
        }
    }
    Ok(())
}

struct ParsedUrl {
    absolute: bool,
    path: String,
    fragment: String,
}

fn split_url(raw: &str) -> ParsedUrl {
    if let Some(rest) = raw.strip_prefix("//") {
        let authority = rest.split('/').next().unwrap_or_default();
        if !authority.is_empty() {
            return ParsedUrl {
                absolute: true,
                path: String::new(),
                fragment: String::new(),
            };
        }
    }
    if let Some(colon) = raw.find(':') {
        let scheme = &raw[..colon];
        let mut chars = scheme.chars();
        let valid_scheme = chars
            .next()
            .is_some_and(|value| value.is_ascii_alphabetic())
            && chars.all(|value| value.is_ascii_alphanumeric() || matches!(value, '+' | '-' | '.'));
        let before_delimiter = !raw[..colon].contains(['/', '?', '#']);
        if valid_scheme && before_delimiter {
            return ParsedUrl {
                absolute: true,
                path: String::new(),
                fragment: String::new(),
            };
        }
    }
    let (before_fragment, fragment) = raw
        .split_once('#')
        .map_or((raw, ""), |(before, after)| (before, after));
    let path = before_fragment
        .split_once('?')
        .map_or(before_fragment, |(before, _)| before);
    ParsedUrl {
        absolute: false,
        path: path.to_owned(),
        fragment: fragment.to_owned(),
    }
}

fn percent_decode(value: &str) -> String {
    fn hex_digit(byte: u8) -> Option<u8> {
        match byte {
            b'0'..=b'9' => Some(byte - b'0'),
            b'a'..=b'f' => Some(byte - b'a' + 10),
            b'A'..=b'F' => Some(byte - b'A' + 10),
            _ => None,
        }
    }
    let bytes = value.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let (Some(high), Some(low)) =
                (hex_digit(bytes[index + 1]), hex_digit(bytes[index + 2]))
        {
            decoded.push((high << 4) | low);
            index += 3;
            continue;
        }
        decoded.push(bytes[index]);
        index += 1;
    }
    String::from_utf8_lossy(&decoded).into_owned()
}

/// Resolves a link destination like Python's `Path.resolve()`: existing paths resolve symlinks
/// before collapsing `..`, while missing paths fall back to lexical normalization.
fn resolve_link_path(path: &Path) -> PathBuf {
    path.canonicalize()
        .unwrap_or_else(|_| normalize_lexical(path))
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut normalized = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                normalized.pop();
            }
            Component::RootDir | Component::Prefix(_) | Component::Normal(_) => {
                normalized.push(component.as_os_str());
            }
        }
    }
    normalized
}
