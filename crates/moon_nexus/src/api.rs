//! The parts of Nexus' JSON answers the manager uses; unknown fields are ignored, missing
//! optional ones default, so a change on their side does not break reading.

use serde::Deserialize;

/// The owner of an API key (`/v1/users/validate.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct User {
    pub user_id: u64,
    pub name: String,
    /// Premium members get download links without visiting the site.
    pub is_premium: bool,
    pub is_supporter: bool,
    pub profile_url: String,
}

/// A game on Nexus (`/v1/games.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GameInfo {
    pub id: u32,
    pub name: String,
    /// The site name in URLs: `skyrimspecialedition`.
    pub domain_name: String,
}

/// A mod page (`/v1/games/{game}/mods/{id}.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ModInfo {
    pub mod_id: u64,
    pub name: String,
    pub summary: String,
    pub version: String,
    pub author: String,
    pub picture_url: Option<String>,
    /// Unix seconds of the last update: newer than the installed file's means an update.
    pub updated_timestamp: i64,
    pub endorsement_count: u64,
    /// Hidden or removed pages still answer, with this not "published".
    pub status: String,
    pub contains_adult_content: bool,
}

/// A file of a mod (`/v1/games/{game}/mods/{id}/files.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FileInfo {
    pub file_id: u64,
    pub name: String,
    pub version: String,
    /// `MAIN`, `UPDATE`, `OPTIONAL`, `OLD_VERSION`, `MISCELLANEOUS`, `ARCHIVED`.
    pub category_name: Option<String>,
    pub file_name: String,
    pub size_kb: u64,
    pub uploaded_timestamp: i64,
    pub description: String,
}

/// The author's link from a file to the one that replaces it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FileUpdate {
    pub old_file_id: u64,
    pub new_file_id: u64,
    pub uploaded_timestamp: i64,
}

/// All files of a mod, old versions included.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ModFiles {
    pub files: Vec<FileInfo>,
    pub file_updates: Vec<FileUpdate>,
}

/// One mirror of a file (`.../download_link.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DownloadLink {
    pub name: String,
    pub short_name: String,
    #[serde(rename = "URI")]
    pub uri: String,
}

/// A file found by its MD5 (`/v1/games/{game}/mods/md5_search/{md5}.json`): the mod and the
/// file it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Md5Match {
    #[serde(rename = "mod")]
    pub mod_info: ModInfo,
    pub file_details: FileInfo,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_answers_with_extra_and_missing_fields() {
        let user: User =
            serde_json::from_str(r#"{"user_id":7,"key":"x","name":"me","is_premium":true,"email":"e"}"#).unwrap();
        assert_eq!((user.user_id, user.name.as_str(), user.is_premium), (7, "me", true));

        let files: ModFiles = serde_json::from_str(
            r#"{"files":[{"file_id":1,"name":"Main","category_name":null,"size_kb":10}],"file_updates":[]}"#,
        )
        .unwrap();
        assert_eq!(files.files[0].file_id, 1);
        assert_eq!(files.files[0].category_name, None);

        let links: Vec<DownloadLink> =
            serde_json::from_str(r#"[{"name":"Nexus CDN","short_name":"CDN","URI":"https://cdn/x.7z"}]"#).unwrap();
        assert_eq!(links[0].uri, "https://cdn/x.7z");

        let found: Vec<Md5Match> = serde_json::from_str(
            r#"[{"mod":{"mod_id":62,"name":"Fast Return","version":"1.5.1"},"file_details":{"file_id":9,"version":"1.5.1hotfix2","md5":"ab"}}]"#,
        )
        .unwrap();
        assert_eq!((found[0].mod_info.mod_id, found[0].file_details.version.as_str()), (62, "1.5.1hotfix2"));
    }
}
