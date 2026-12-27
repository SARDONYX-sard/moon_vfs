//! Requests to `https://api.nexusmods.com/v1`, authenticated by the user's API key.

use std::{
    sync::{Arc, Mutex, PoisonError},
    time::Duration,
};

use serde::de::DeserializeOwned;

use crate::{
    Error, NxmLink, Result,
    api::{DownloadLink, GameInfo, Md5Match, ModFiles, ModInfo, User},
};

const BASE: &str = "https://api.nexusmods.com/v1";

/// Requests left, from the last answer's headers. Nexus allows 20,000 a day, then 500 an
/// hour; the settings show this so heavy update checks are not a surprise.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RateLimit {
    pub daily: Option<u32>,
    pub hourly: Option<u32>,
    pub daily_limit: Option<u32>,
    pub hourly_limit: Option<u32>,
}

/// A client for one API key. Cheap to clone: clones share the connection pool and the
/// rate limit seen last.
#[derive(Debug, Clone)]
pub struct Client {
    agent: ureq::Agent,
    key: String,
    app: (String, String),
    limit: Arc<Mutex<RateLimit>>,
}

impl Client {
    /// `app` and `version` name the program to Nexus, which asks managers to identify
    /// themselves.
    pub fn new(key: &str, app: &str, version: &str) -> Self {
        let agent = ureq::Agent::config_builder()
            // Statuses are read here: 401 and 429 mean something to the user.
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(30)))
            .user_agent(format!("{app}/{version}"))
            .build()
            .into();
        Self { agent, key: key.trim().to_owned(), app: (app.to_owned(), version.to_owned()), limit: Arc::default() }
    }

    /// `moon_vfs/0.1.0`: also sent to the download mirrors.
    pub(crate) fn user_agent(&self) -> String {
        format!("{}/{}", self.app.0, self.app.1)
    }

    pub fn rate_limit(&self) -> RateLimit {
        *self.limit.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Who the key belongs to; also checks that it works.
    ///
    /// # Errors
    ///
    /// The network, a refused key, the rate limit, or an unknown key.
    pub fn validate(&self) -> Result<User> {
        self.get("/users/validate.json", &[])
    }

    /// Every game Nexus hosts (a few thousand; fetch once and keep).
    ///
    /// # Errors
    ///
    /// The network, a refused key, the rate limit, or an unknown path.
    pub fn games(&self) -> Result<Vec<GameInfo>> {
        self.get("/games.json", &[])
    }

    /// A mod's page.
    ///
    /// # Errors
    ///
    /// The network, a refused key, the rate limit, or an unknown mod.
    pub fn mod_info(&self, game: &str, mod_id: u64) -> Result<ModInfo> {
        self.get(&format!("/games/{game}/mods/{mod_id}.json"), &[])
    }

    /// A mod's files, old versions included, and which replaces which.
    ///
    /// # Errors
    ///
    /// The network, a refused key, the rate limit, or an unknown mod.
    pub fn files(&self, game: &str, mod_id: u64) -> Result<ModFiles> {
        self.get(&format!("/games/{game}/mods/{mod_id}/files.json"), &[])
    }

    /// Where to download a file. Free accounts need the key and expiry of an `nxm://` link;
    /// premium ones may leave them out.
    ///
    /// # Errors
    ///
    /// The network, a refused key, the rate limit, or an unknown file; a free account without the link's key.
    pub fn download_links(&self, link: &NxmLink) -> Result<Vec<DownloadLink>> {
        let path = format!("/games/{}/mods/{}/files/{}/download_link.json", link.game, link.mod_id, link.file_id);
        let expires = link.expires.map(|e| e.to_string());
        let mut query = Vec::new();
        if let (Some(key), Some(expires)) = (&link.key, &expires) {
            query.extend([("key", key.as_str()), ("expires", expires.as_str())]);
        }
        self.get(&path, &query)
    }

    /// The mods and files whose MD5 is `md5` (lowercase hex): how a file downloaded by hand
    /// is recognized (MO2's "Query info"). Empty when Nexus knows no such file.
    ///
    /// # Errors
    ///
    /// The network, a refused key, or the rate limit.
    pub fn md5_search(&self, game: &str, md5: &str) -> Result<Vec<Md5Match>> {
        match self.get(&format!("/games/{game}/mods/md5_search/{md5}.json"), &[]) {
            Err(Error::NotFound) => Ok(Vec::new()),
            found => found,
        }
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let mut request = self
            .agent
            .get(format!("{BASE}{path}"))
            .header("apikey", &self.key)
            .header("Application-Name", &self.app.0)
            .header("Application-Version", &self.app.1)
            .header("Accept", "application/json");
        for (name, value) in query {
            request = request.query(name, value);
        }
        let mut response = request.call()?;
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()?.parse().ok());
        let limit = RateLimit {
            daily: header("x-rl-daily-remaining"),
            hourly: header("x-rl-hourly-remaining"),
            daily_limit: header("x-rl-daily-limit"),
            hourly_limit: header("x-rl-hourly-limit"),
        };
        if limit != RateLimit::default() {
            *self.limit.lock().unwrap_or_else(PoisonError::into_inner) = limit;
        }
        let status = response.status().as_u16();
        if (200..300).contains(&status) {
            return Ok(response.body_mut().read_json()?);
        }
        let message = response.body_mut().read_to_string().ok().map(|body| message_of(&body)).unwrap_or_default();
        Err(match status {
            401 => Error::BadKey,
            403 => Error::Forbidden(message),
            404 => Error::NotFound,
            429 => Error::RateLimited,
            _ => Error::Status { status, message },
        })
    }
}

/// The `message` of an error answer, or the body itself.
fn message_of(body: &str) -> String {
    #[derive(serde::Deserialize)]
    struct Message {
        message: String,
    }
    serde_json::from_str::<Message>(body).map_or_else(|_| body.chars().take(200).collect(), |m| m.message)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn error_message_from_json_or_text() {
        assert_eq!(message_of(r#"{"code":403,"message":"Premium only"}"#), "Premium only");
        assert_eq!(message_of("Bad gateway"), "Bad gateway");
    }
}
