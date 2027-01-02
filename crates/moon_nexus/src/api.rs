//! The parts of Nexus' JSON answers the manager uses; unknown fields are ignored, missing
//! or `null` ones default, so a change on their side does not break reading.

use serde::{Deserialize, Deserializer};

/// `null` as the default: `#[serde(default)]` covers only missing fields, and Nexus sends
/// `null` for what an author left out. One such file would fail the whole page.
fn or_default<'de, D: Deserializer<'de>, T: Deserialize<'de> + Default>(deserializer: D) -> Result<T, D::Error> {
    Option::deserialize(deserializer).map(Option::unwrap_or_default)
}

/// The owner of an API key (`/v1/users/validate.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct User {
    #[serde(deserialize_with = "or_default")]
    pub user_id: u64,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    /// Premium members get download links without visiting the site.
    #[serde(deserialize_with = "or_default")]
    pub is_premium: bool,
    #[serde(deserialize_with = "or_default")]
    pub is_supporter: bool,
    #[serde(deserialize_with = "or_default")]
    pub profile_url: String,
}

/// A game on Nexus (`/v1/games.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct GameInfo {
    #[serde(deserialize_with = "or_default")]
    pub id: u32,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    /// The site name in URLs: `skyrimspecialedition`.
    #[serde(deserialize_with = "or_default")]
    pub domain_name: String,
}

/// A mod page (`/v1/games/{game}/mods/{id}.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ModInfo {
    #[serde(deserialize_with = "or_default")]
    pub mod_id: u64,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub summary: String,
    #[serde(deserialize_with = "or_default")]
    pub version: String,
    #[serde(deserialize_with = "or_default")]
    pub author: String,
    pub picture_url: Option<String>,
    /// Unix seconds of the last update: newer than the installed file's means an update.
    #[serde(deserialize_with = "or_default")]
    pub updated_timestamp: i64,
    #[serde(deserialize_with = "or_default")]
    pub endorsement_count: u64,
    /// Hidden or removed pages still answer, with this not "published".
    #[serde(deserialize_with = "or_default")]
    pub status: String,
    #[serde(deserialize_with = "or_default")]
    pub contains_adult_content: bool,
}

/// A file of a mod (`/v1/games/{game}/mods/{id}/files.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FileInfo {
    #[serde(deserialize_with = "or_default")]
    pub file_id: u64,
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub version: String,
    /// `MAIN`, `UPDATE`, `OPTIONAL`, `OLD_VERSION`, `MISCELLANEOUS`, `ARCHIVED`.
    pub category_name: Option<String>,
    #[serde(deserialize_with = "or_default")]
    pub file_name: String,
    #[serde(deserialize_with = "or_default")]
    pub size_kb: u64,
    #[serde(deserialize_with = "or_default")]
    pub uploaded_timestamp: i64,
    #[serde(deserialize_with = "or_default")]
    pub description: String,
}

/// The author's link from a file to the one that replaces it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct FileUpdate {
    #[serde(deserialize_with = "or_default")]
    pub old_file_id: u64,
    #[serde(deserialize_with = "or_default")]
    pub new_file_id: u64,
    #[serde(deserialize_with = "or_default")]
    pub uploaded_timestamp: i64,
}

/// All files of a mod, old versions included.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct ModFiles {
    #[serde(deserialize_with = "or_default")]
    pub files: Vec<FileInfo>,
    #[serde(deserialize_with = "or_default")]
    pub file_updates: Vec<FileUpdate>,
}

/// One mirror of a file (`.../download_link.json`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct DownloadLink {
    #[serde(deserialize_with = "or_default")]
    pub name: String,
    #[serde(deserialize_with = "or_default")]
    pub short_name: String,
    #[serde(rename = "URI", deserialize_with = "or_default")]
    pub uri: String,
}

/// A file found by its MD5 (`/v1/games/{game}/mods/md5_search/{md5}.json`): the mod and the
/// file it is.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(default)]
pub struct Md5Match {
    #[serde(rename = "mod", deserialize_with = "or_default")]
    pub mod_info: ModInfo,
    #[serde(deserialize_with = "or_default")]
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

    #[test]
    fn null_fields_default() {
        let files: ModFiles = serde_json::from_str(
            r#"{"files":[{"file_id":1,"name":"Main","version":null,"category_name":"MAIN","file_name":"a.zip","size_kb":null,"uploaded_timestamp":null,"description":null}],"file_updates":null}"#,
        )
        .unwrap();
        let file = FileInfo {
            file_id: 1,
            name: "Main".into(),
            category_name: Some("MAIN".into()),
            file_name: "a.zip".into(),
            ..FileInfo::default()
        };
        assert_eq!(files, ModFiles { files: vec![file], file_updates: Vec::new() });

        let info: ModInfo =
            serde_json::from_str(r#"{"mod_id":2,"name":null,"summary":null,"version":null,"picture_url":null}"#)
                .unwrap();
        assert_eq!(info, ModInfo { mod_id: 2, ..ModInfo::default() });
    }
}
