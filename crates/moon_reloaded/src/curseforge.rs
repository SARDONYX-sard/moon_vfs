// SPDX-License-Identifier: GPL-3.0-or-later
//
// Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum) sends its users to CurseForge for mods:
// - src/Flagrum.Application/Features/ModManager/Index.razor.cs (`OpenModSite`)

//! Browsing a game's mods on [CurseForge](https://www.curseforge.com) through its public API
//! (<https://docs.curseforge.com/rest-api/>), as [`crate::gamebanana`] does for GameBanana, into
//! the same [`Mod`]s. The API needs a key (free, from <https://console.curseforge.com>), sent as
//! [`KEY_HEADER`]. No network here: the caller fetches what these name.

use serde::Deserialize;

use crate::gamebanana::{File, Mod};

/// The header carrying the API key.
pub const KEY_HEADER: &str = "x-api-key";
/// Items per request.
pub const PER_PAGE: u32 = 50;
const API: &str = "https://api.curseforge.com/v1";

/// The request of the `index`th page of 50 of CurseForge's games (to find a game by its slug).
pub fn games_url(index: u32) -> String {
    format!("{API}/games?index={}&pageSize={PER_PAGE}", index.saturating_mul(PER_PAGE))
}

/// The id of the game with `slug` in a games answer, and whether more pages follow.
pub fn game_id(bytes: &[u8], slug: &str) -> (Option<u32>, bool) {
    #[derive(Deserialize, Default)]
    #[serde(default)]
    struct Game {
        id: u32,
        slug: String,
    }
    let answer: Answer<Game> = serde_json::from_slice(bytes).unwrap_or_default();
    let more = answer.pagination.index.saturating_add(answer.pagination.result_count) < answer.pagination.total_count;
    (answer.data.into_iter().find(|g| g.slug == slug).map(|g| g.id), more)
}

/// The search request of `page` (from 1) for `game`: the most popular mods, or those matching
/// `text`.
pub fn search_url(game: u32, page: u32, text: &str) -> String {
    let index = page.saturating_sub(1).saturating_mul(PER_PAGE);
    let mut url =
        format!("{API}/mods/search?gameId={game}&index={index}&pageSize={PER_PAGE}&sortField=2&sortOrder=desc");
    let text = text.trim();
    if !text.is_empty() {
        url.push_str("&searchFilter=");
        url.push_str(&crate::gamebanana::encode(text));
    }
    url
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Answer<T> {
    data: Vec<T>,
    pagination: Pagination,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Pagination {
    index: u64,
    result_count: u64,
    total_count: u64,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawMod {
    id: u64,
    name: String,
    summary: String,
    links: Links,
    authors: Vec<Author>,
    logo: Option<Picture>,
    screenshots: Vec<Picture>,
    download_count: f64,
    thumbs_up_count: u64,
    latest_files: Vec<RawFile>,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Links {
    website_url: String,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Author {
    name: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct Picture {
    thumbnail_url: String,
    url: String,
}

#[derive(Deserialize, Default)]
#[serde(default, rename_all = "camelCase")]
struct RawFile {
    id: u64,
    display_name: String,
    file_name: String,
    file_length: u64,
    /// Null when the author does not allow downloads outside CurseForge's site and app.
    download_url: Option<String>,
    is_available: bool,
}

/// The mods of a search answer. A file the author keeps to CurseForge's own site and app is
/// left out (its page still opens); a mod is kept for its page even without files.
pub fn parse(bytes: &[u8]) -> Vec<Mod> {
    let answer: Answer<serde_json::Value> = serde_json::from_slice(bytes).unwrap_or_default();
    answer.data.into_iter().filter_map(|v| serde_json::from_value::<RawMod>(v).ok()).map(Mod::from).collect()
}

impl From<RawMod> for Mod {
    fn from(raw: RawMod) -> Self {
        let mut files: Vec<File> = raw
            .latest_files
            .into_iter()
            .filter(|f| f.is_available)
            .filter_map(|f| {
                let url = f.download_url.filter(|u| u.starts_with("https://"))?;
                Some(File {
                    id: f.id,
                    name: f.file_name,
                    size: f.file_length,
                    description: f.display_name,
                    url,
                    reloaded: false,
                })
            })
            .collect();
        files.sort_by_key(|f| std::cmp::Reverse(f.id));
        let images = raw
            .logo
            .into_iter()
            .chain(raw.screenshots)
            .filter(|p| !p.url.is_empty())
            .map(|p| (if p.thumbnail_url.is_empty() { p.url.clone() } else { p.thumbnail_url }, p.url))
            .collect();
        Self {
            id: raw.id,
            name: raw.name,
            text: raw.summary,
            page: raw.links.website_url,
            author: raw.authors.into_iter().next().map(|a| a.name).unwrap_or_default(),
            likes: raw.thumbs_up_count,
            // A float in the API's answers.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            downloads: raw.download_count.max(0.0) as u64,
            views: 0,
            images,
            files,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mods_with_the_files_they_can_be_downloaded_from() {
        let answer = br#"{"data": [{
            "id": 5, "name": "Photo Limit", "summary": "More photos", "links": {"websiteUrl": "https://www.curseforge.com/x/mods/p"},
            "authors": [{"name": "someone"}], "logo": {"thumbnailUrl": "https://m/t.png", "url": "https://m/l.png"},
            "screenshots": [{"thumbnailUrl": "", "url": "https://m/s.png"}], "downloadCount": 1234.0, "thumbsUpCount": 2,
            "latestFiles": [
                {"id": 10, "displayName": "v1", "fileName": "photo.fmod", "fileLength": 99, "downloadUrl": "https://edge/photo.fmod", "isAvailable": true},
                {"id": 11, "displayName": "kept", "fileName": "k.fmod", "downloadUrl": null, "isAvailable": true}
            ]
        }, {"id": "odd"}], "pagination": {"index": 0, "pageSize": 50, "resultCount": 1, "totalCount": 1}}"#;
        let mods = parse(answer);
        assert_eq!(mods.len(), 1, "an odd record is left out");
        let m = &mods[0];
        assert_eq!((m.name.as_str(), m.author.as_str(), m.downloads, m.likes), ("Photo Limit", "someone", 1234, 2));
        assert_eq!(m.images[1], ("https://m/s.png".to_owned(), "https://m/s.png".to_owned()));
        assert_eq!(m.files.len(), 1, "a file kept to CurseForge is not offered");
        assert_eq!((m.files[0].name.as_str(), m.files[0].url.as_str()), ("photo.fmod", "https://edge/photo.fmod"));
    }

    #[test]
    fn games_by_slug_and_searches() {
        let games = br#"{"data": [{"id": 1, "slug": "a"}, {"id": 7, "slug": "some-game"}],
            "pagination": {"index": 0, "resultCount": 2, "totalCount": 60}}"#;
        assert_eq!(game_id(games, "some-game"), (Some(7), true));
        assert_eq!(game_id(games, "b").0, None);
        assert!(games_url(1).ends_with("games?index=50&pageSize=50"));
        let url = search_url(7, 2, "a b");
        assert!(url.contains("gameId=7&index=50&") && url.ends_with("&searchFilter=a%20b"), "{url}");
    }
}
