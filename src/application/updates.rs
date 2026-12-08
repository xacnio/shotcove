//! Update check and installation, release history and translation of release notes.

mod install;

pub use install::remember_executable;

use super::{local, platform};
use crate::{engine, i18n::t};
use anyhow::{Context as _, Result};
use gpui::{App, SharedString};
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};

pub const VERSION: &str = env!("CARGO_PKG_VERSION");
/// Update manifest of the latest release.
const MANIFEST: &str = "https://github.com/xacnio/shotcove/releases/latest/download/latest.json";
const RELEASES: &str = "https://api.github.com/repos/xacnio/shotcove/releases";
pub const DOWNLOAD_PAGE: &str = "https://github.com/xacnio/shotcove/releases/latest";

#[derive(Clone, PartialEq, Debug)]
pub struct Update {
    pub version: String,
    pub body: String,
    /// `None` when this copy cannot replace itself.
    package: Option<install::Package>,
}

/// State of the one running installation.
#[derive(Clone)]
pub enum Progress {
    Idle,
    Downloading(u8),
    Failed(SharedString),
}

static PROGRESS: Mutex<Progress> = Mutex::new(Progress::Idle);

pub fn progress() -> Progress {
    PROGRESS.lock().unwrap().clone()
}

fn set_progress(progress: Progress, cx: &mut App) {
    *PROGRESS.lock().unwrap() = progress;
    cx.refresh_windows();
}

impl Update {
    /// Label of the button that calls [`Update::apply`].
    pub fn action(&self) -> SharedString {
        if self.package.is_some() {
            t("settings.about.downloadUpdate")
        } else {
            local("Open download page", "İndirme sayfasını aç")
        }
    }

    pub fn installs_itself(&self) -> bool {
        self.package.is_some()
    }

    /// Installs the update, or opens the download page.
    pub fn apply(&self, cx: &mut App) {
        let Some(package) = self.package.clone() else {
            cx.open_url(DOWNLOAD_PAGE);
            return;
        };
        if matches!(progress(), Progress::Downloading(_)) {
            return;
        }
        set_progress(Progress::Downloading(0), cx);
        let (sender, percents) = async_channel::unbounded();
        let task = cx.background_executor().spawn(async move {
            let data = engine::runtime().block_on(install::download(&package, sender))?;
            install::install(&package, &data)
        });
        cx.spawn(async move |cx| {
            while let Ok(percent) = percents.recv().await {
                let _ = cx.update(|cx| set_progress(Progress::Downloading(percent), cx));
            }
            let result = task.await.and_then(|after| match after {
                install::After::Quit => Ok(()),
                install::After::Restart => install::relaunch(),
            });
            let _ = cx.update(|cx| match result {
                Ok(()) => cx.quit(),
                Err(error) => {
                    log::warn!("update failed: {error:#}");
                    set_progress(Progress::Failed(format!("{error:#}").into()), cx);
                }
            });
        })
        .detach();
    }
}

#[derive(Clone)]
pub struct Release {
    pub version: String,
    pub name: Option<String>,
    pub body: String,
}

/// Startup check result, until the gallery can show it.
static PENDING: Mutex<Option<Update>> = Mutex::new(None);

pub fn pending() -> Option<Update> {
    PENDING.lock().unwrap().clone()
}

/// Numeric comparison of dotted versions, with or without a leading `v`.
pub fn compare_versions(a: &str, b: &str) -> std::cmp::Ordering {
    let parts = |version: &str| -> Vec<u64> {
        version
            .trim()
            .trim_start_matches('v')
            .split(['.', '-', '+'])
            .map(|part| part.parse().unwrap_or(0))
            .collect()
    };
    let (a, b) = (parts(a), parts(b));
    (0..a.len().max(b.len()))
        .map(|index| a.get(index).unwrap_or(&0).cmp(b.get(index).unwrap_or(&0)))
        .find(|order| order.is_ne())
        .unwrap_or(std::cmp::Ordering::Equal)
}

/// Only the "What's New" section of a release body.
pub fn extract_changelog(body: &str) -> String {
    let body = body.replace("\r\n", "\n");
    let section =
        regex::Regex::new(r"What's New\s*\n([\s\S]*?)(\n---|\n\*Automatically generated|$)")
            .ok()
            .and_then(|pattern| pattern.captures(&body))
            .and_then(|captures| captures.get(1))
            .map(|found| found.as_str().trim().to_owned());
    section.unwrap_or_else(|| body.trim().to_owned())
}

/// Release notes grouped for people, without commit prefixes and hashes.
#[derive(Default, PartialEq, Debug)]
pub struct Notes {
    pub new: Vec<String>,
    pub fixes: Vec<String>,
}

/// `None` when the text is not a list of conventional commits.
pub fn notes(changelog: &str) -> Option<Notes> {
    let commit = regex::Regex::new(
        r"^[-*] (\w+)(?:\(([^)]*)\))?!?: (.+?)(?: \(\[[0-9a-f]+\]\([^)]*\)\))?\s*$",
    )
    .expect("commit line pattern");
    let mut notes = Notes::default();
    let mut commits = false;
    for found in changelog.lines().filter_map(|line| commit.captures(line)) {
        commits = true;
        let scope = found.get(2).map_or("", |scope| scope.as_str());
        let list = match &found[1] {
            _ if matches!(scope, "ci" | "build") => continue,
            "feat" => &mut notes.new,
            "fix" | "perf" => &mut notes.fixes,
            _ => continue,
        };
        let mut summary = found[3].chars();
        list.extend(
            summary
                .next()
                .map(|first| first.to_uppercase().chain(summary).collect::<String>()),
        );
    }
    commits.then_some(notes)
}

/// The manifest's release, if newer than `current`.
fn from_manifest(manifest: &Value, current: &str) -> Result<Option<Update>> {
    let version = manifest["version"]
        .as_str()
        .context("the update manifest has no version")?
        .trim_start_matches('v');
    Ok(compare_versions(version, current).is_gt().then(|| Update {
        version: version.to_owned(),
        body: manifest["notes"].as_str().unwrap_or_default().to_owned(),
        package: install::package(manifest),
    }))
}

fn from_releases(releases: &Value) -> Vec<Release> {
    releases
        .as_array()
        .into_iter()
        .flatten()
        .filter(|release| release["draft"] != true && release["prerelease"] != true)
        .take(20)
        .filter_map(|release| {
            Some(Release {
                version: release["tag_name"].as_str()?.to_owned(),
                name: release["name"]
                    .as_str()
                    .filter(|name| !name.is_empty())
                    .map(str::to_owned),
                body: release["body"].as_str().unwrap_or_default().to_owned(),
            })
        })
        .collect()
}

async fn json(url: &str) -> Result<Value> {
    Ok(reqwest::Client::new()
        .get(url)
        .header("User-Agent", "shotcove-app")
        .send()
        .await?
        .error_for_status()?
        .json()
        .await?)
}

/// Blocking. The Microsoft Store updates its own copies.
pub fn check() -> Result<Option<Update>, String> {
    if platform::is_packaged() {
        return Ok(None);
    }
    let found = engine::runtime()
        .block_on(async { from_manifest(&json(MANIFEST).await?, VERSION) })
        .map_err(|error| format!("{error:#}"))?;
    *PENDING.lock().unwrap() = found.clone();
    Ok(found)
}

/// Blocking. Releases up to the running version, newest first.
pub fn history() -> Result<Vec<Release>, String> {
    let mut releases = engine::runtime()
        .block_on(json(RELEASES))
        .map(|value| from_releases(&value))
        .map_err(|error| format!("{error:#}"))?;
    releases.retain(|release| compare_versions(&release.version, VERSION).is_le());
    releases.sort_by(|a, b| compare_versions(&b.version, &a.version));
    Ok(releases)
}

/// Releases not seen yet.
pub fn unseen(releases: Vec<Release>, last_seen: &str) -> Vec<Release> {
    releases
        .into_iter()
        .filter(|release| compare_versions(&release.version, last_seen).is_gt())
        .collect()
}

static TRANSLATED: LazyLock<Mutex<HashMap<(String, String), String>>> =
    LazyLock::new(Default::default);

/// Google's keyless translation endpoint.
async fn translate_one(client: &reqwest::Client, text: &str, target: &str) -> Result<String> {
    let response: Value = client
        .get("https://translate.googleapis.com/translate_a/single")
        .query(&[
            ("client", "gtx"),
            ("sl", "en"),
            ("tl", target),
            ("dt", "t"),
            ("q", text),
        ])
        .send()
        .await?
        .json()
        .await?;
    let segments = response[0]
        .as_array()
        .context("unexpected translate response shape")?;
    Ok(segments
        .iter()
        .filter_map(|segment| segment[0].as_str())
        .collect())
}

/// Markdown piece: text to translate or syntax to keep.
#[derive(Debug, PartialEq)]
enum Piece {
    Text(String),
    Keep(String),
}

/// Splits text from markup, so formatting survives translation.
fn pieces(markdown: &str) -> Vec<Piece> {
    let syntax = regex::Regex::new(
        r"(?m)(`[^`]*`|\]\([^)]*\)|\*\*|\[|^[ \t]*(?:#{1,6}|[-*+]|\d+\.)[ \t]+|^[ \t]*(?:---|\|.*\|)[ \t]*$|\n|\*)",
    )
    .expect("markdown syntax pattern");
    let mut pieces = Vec::new();
    let mut end = 0;
    for found in syntax.find_iter(markdown) {
        if found.start() > end {
            pieces.push(Piece::Text(markdown[end..found.start()].to_owned()));
        }
        pieces.push(Piece::Keep(found.as_str().to_owned()));
        end = found.end();
    }
    if end < markdown.len() {
        pieces.push(Piece::Text(markdown[end..].to_owned()));
    }
    pieces
}

/// Blocking. Pieces that fail stay English.
pub fn translate(markdown: &str, target: &str) -> String {
    let client = reqwest::Client::new();
    engine::runtime().block_on(async {
        let translations = pieces(markdown).into_iter().map(|piece| {
            let client = &client;
            async move {
                let text = match piece {
                    Piece::Keep(text) => return text,
                    Piece::Text(text) => text,
                };
                let words = text.trim();
                if !words.chars().any(char::is_alphabetic) {
                    return text;
                }
                let key = (target.to_owned(), words.to_owned());
                let cached = TRANSLATED.lock().unwrap().get(&key).cloned();
                let translated = match cached {
                    Some(translated) => translated,
                    None => match translate_one(client, words, target).await {
                        Ok(translated) => {
                            TRANSLATED.lock().unwrap().insert(key, translated.clone());
                            translated
                        }
                        Err(_) => words.to_owned(),
                    },
                };
                // The endpoint trims surrounding spaces.
                text.replace(words, &translated)
            }
        });
        futures::future::join_all(translations).await.concat()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cmp::Ordering;

    #[test]
    fn notes_are_grouped_by_commit_type() {
        let changelog = "- feat(ui): new look ([1a2b3c4](https://example.invalid/1))\n\
            - fix: a crash\n- fix(ci): runner\n- docs: readme";
        let grouped = notes(changelog).unwrap();
        assert_eq!(grouped.new, ["New look"]);
        assert_eq!(grouped.fixes, ["A crash"]);
        assert_eq!(notes("- chore: bump"), Some(Notes::default()));
        assert_eq!(notes("Hand written notes"), None);
    }

    #[test]
    fn versions_compare_by_number() {
        assert_eq!(compare_versions("1.0.10", "1.0.2"), Ordering::Greater);
        assert_eq!(compare_versions("v1.0.7", "1.0.7"), Ordering::Equal);
        assert_eq!(compare_versions("1.0", "1.0.1"), Ordering::Less);
    }

    #[test]
    fn only_a_newer_manifest_is_an_update() {
        let manifest = serde_json::json!({ "version": "v1.2.0", "notes": "Better" });
        assert_eq!(
            from_manifest(&manifest, "1.0.7").unwrap(),
            Some(Update {
                version: "1.2.0".into(),
                body: "Better".into(),
                package: None
            })
        );
        assert_eq!(from_manifest(&manifest, "1.2.0").unwrap(), None);
        assert!(from_manifest(&serde_json::json!({}), "1.0.0").is_err());
    }

    #[test]
    fn the_changelog_leaves_out_the_download_table() {
        let body = "| Download |\r\n\r\n## What's New\r\n- One\r\n- Two\r\n\r\n---\r\n*Automatically generated*";
        assert_eq!(extract_changelog(body), "- One\n- Two");
        assert_eq!(extract_changelog("  Just text \n"), "Just text");
    }

    #[test]
    fn unseen_releases_skip_drafts_and_what_was_seen() {
        let releases = from_releases(&serde_json::json!([
            { "tag_name": "v1.0.7", "draft": false, "prerelease": false, "body": "" },
            { "tag_name": "v1.0.6", "draft": true, "prerelease": false },
            { "tag_name": "v1.0.5", "draft": false, "prerelease": false },
        ]));
        assert_eq!(releases.len(), 2);
        let unseen = unseen(releases, "1.0.5");
        assert_eq!(unseen.len(), 1);
        assert_eq!(unseen[0].version, "v1.0.7");
    }

    #[test]
    fn markdown_syntax_is_not_translated() {
        let source = "## A **title**\n- see [the page](https://a.b/c) and `code`";
        let pieces = pieces(source);
        let rebuilt: String = pieces
            .iter()
            .map(|piece| match piece {
                Piece::Text(text) | Piece::Keep(text) => text.as_str(),
            })
            .collect();
        assert_eq!(rebuilt, source);
        let words: Vec<&str> = pieces
            .iter()
            .filter_map(|piece| match piece {
                Piece::Text(text) => Some(text.trim()),
                Piece::Keep(_) => None,
            })
            .filter(|text| !text.is_empty())
            .collect();
        assert_eq!(words, ["A", "title", "see", "the page", "and"]);
    }
}
