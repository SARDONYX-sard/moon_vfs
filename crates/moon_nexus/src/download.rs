//! Downloading the file of an `nxm://` link into a downloads directory, with MO2's
//! `<archive>.meta` beside it so the install knows the mod's name, version and Nexus id.
//!
//! The file is written as `<name>.part` and renamed when complete: an interrupted download
//! never looks like an archive to install.

use std::{
    io::{Read as _, Write as _},
    path::{Path, PathBuf},
    time::Duration,
};

use crate::{Client, Error, FileInfo, NxmLink, Result};

/// How far a download is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Progress<'a> {
    /// The archive's name on Nexus.
    pub name: &'a str,
    pub received: u64,
    /// 0: unknown (no `Content-Length`).
    pub total: u64,
}

/// Told how far the download is, after every chunk; `false` stops it.
pub type Report<'a> = &'a dyn Fn(Progress<'_>) -> bool;

/// What a finished download left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Downloaded {
    pub archive: PathBuf,
    pub file: FileInfo,
}

impl Client {
    /// Download the file of `link` into `dir`. A name already taken gets ` (2)`, ` (3)`… so an
    /// earlier archive is never overwritten.
    ///
    /// # Errors
    ///
    /// The API calls (see [`Client::download_links`]), the transfer, the file system, or a
    /// cancel.
    pub fn download(&self, link: &NxmLink, dir: &Path, report: Report<'_>) -> Result<Downloaded> {
        let file = self.files(&link.game, link.mod_id)?.files.into_iter().find(|f| f.file_id == link.file_id);
        let file = file.ok_or(Error::NotFound)?;
        let mod_name = self.mod_info(&link.game, link.mod_id).map(|m| m.name).unwrap_or_default();
        let mirror = self.download_links(link)?.into_iter().next().ok_or(Error::NotFound)?;

        let name = if file.file_name.is_empty() { file_name_of(&mirror.uri) } else { sanitize(&file.file_name) };
        let report = |received, total| {
            if report(Progress { name: &name, received, total }) { Ok(()) } else { Err(Error::Cancelled) }
        };
        std::fs::create_dir_all(dir).map_err(|e| io(dir, &e))?;
        let archive = free_name(dir, &name);
        let part =
            archive.with_file_name(format!("{}.part", archive.file_name().unwrap_or_default().to_string_lossy()));
        if let Err(e) = self.fetch(&mirror.uri, &part, &report) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, &archive).map_err(|e| io(&archive, &e))?;
        let meta = meta_ini(link, &file, &mod_name);
        let meta_path =
            archive.with_file_name(format!("{}.meta", archive.file_name().unwrap_or_default().to_string_lossy()));
        std::fs::write(&meta_path, meta).map_err(|e| io(&meta_path, &e))?;
        Ok(Downloaded { archive, file })
    }

    /// Stream `url` into `path`. The CDN gets no API key: the link itself is the permission.
    fn fetch(&self, url: &str, path: &Path, report: &dyn Fn(u64, u64) -> Result<()>) -> Result<()> {
        // No overall time limit: a large file on a slow line takes as long as it takes.
        let agent: ureq::Agent = ureq::Agent::config_builder()
            .timeout_connect(Some(Duration::from_secs(30)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .user_agent(self.user_agent())
            .build()
            .into();
        let response = agent.get(encode_url(url)).call()?;
        let total = response.body().content_length().unwrap_or(0);
        let mut received = 0_u64;
        let mut reader = response.into_body().into_reader();
        let mut out = std::io::BufWriter::new(std::fs::File::create(path).map_err(|e| io(path, &e))?);
        let mut buffer = vec![0; 256 * 1024];
        loop {
            report(received, total)?;
            let n = reader.read(&mut buffer).map_err(|e| io(path, &e))?;
            if n == 0 {
                break;
            }
            out.write_all(&buffer[..n]).map_err(|e| io(path, &e))?;
            received = received.saturating_add(n as u64);
        }
        out.flush().map_err(|e| io(path, &e))?;
        Ok(())
    }
}

fn io(path: &Path, e: &std::io::Error) -> Error {
    Error::Io(format!("{}: {e}", path.display()))
}

/// The last path segment of a URL, percent-decoded, as a file name.
fn file_name_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    let last = path.rsplit('/').next().unwrap_or("download");
    sanitize(&percent_decode(last))
}

/// `url` with the characters a URL cannot hold percent-encoded: Nexus puts file names into its
/// links as they are, with spaces. What is encoded already stays. A `#` is part of a name too,
/// as a download has no fragment.
fn encode_url(url: &str) -> String {
    use std::fmt::Write as _;

    let bytes = url.as_bytes();
    let mut out = String::with_capacity(url.len());
    for (i, &b) in bytes.iter().enumerate() {
        let escape = |at: usize| bytes.get(i.saturating_add(at)).is_some_and(u8::is_ascii_hexdigit);
        let plain = match b {
            b'%' => escape(1) && escape(2),
            b'"' | b'#' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'|' | b'}' => false,
            _ => b.is_ascii_graphic(),
        };
        if plain {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn percent_decode(text: &str) -> String {
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text.as_bytes();
    while let [first, after @ ..] = rest {
        let hex = after
            .split_first_chunk::<2>()
            .and_then(|(digits, after)| Some((u8::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()?, after)));
        let (byte, next) = match hex {
            Some(decoded) if *first == b'%' => decoded,
            _ => (*first, after),
        };
        out.push(byte);
        rest = next;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A name from the server, made safe as one file name: no folders, no characters Windows
/// refuses.
fn sanitize(name: &str) -> String {
    let clean: String =
        name.chars()
            .map(|c| {
                if matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*') || c.is_control() {
                    '_'
                } else {
                    c
                }
            })
            .collect();
    let clean = clean.trim().trim_matches('.').to_owned();
    if clean.is_empty() { "download".into() } else { clean }
}

/// `name`, or `stem (2).ext`… if taken (by the archive or an unfinished `.part`).
fn free_name(dir: &Path, name: &str) -> PathBuf {
    let taken = |p: &Path| {
        p.exists() || p.with_file_name(format!("{}.part", p.file_name().unwrap_or_default().to_string_lossy())).exists()
    };
    let first = dir.join(name);
    if !taken(&first) {
        return first;
    }
    let (stem, ext) = name.rsplit_once('.').map_or((name, String::new()), |(s, e)| (s, format!(".{e}")));
    (2..).map(|n| dir.join(format!("{stem} ({n}){ext}"))).find(|p| !taken(p)).unwrap_or(first)
}

/// MO2's download meta file: read by its downloads tab, and by ours to name the mod.
fn meta_ini(link: &NxmLink, file: &FileInfo, mod_name: &str) -> String {
    let line = |s: &str| s.replace(['\r', '\n'], " ");
    format!(
        "[General]\ngameName={}\nmodID={}\nfileID={}\nname={}\nmodName={}\nversion={}\nrepository=Nexus\ninstalled=false\n",
        link.game,
        link.mod_id,
        link.file_id,
        line(&file.name),
        line(mod_name),
        line(&file.version),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_from_urls_are_decoded_and_safe() {
        assert_eq!(file_name_of("https://cdn/1/2/SkyUI%205.2-12604.7z?md5=x&expires=1"), "SkyUI 5.2-12604.7z");
        assert_eq!(sanitize("..\\evil/../a?.zip"), "_evil_.._a_.zip");
        assert_eq!(sanitize(" .. "), "download");
    }

    #[test]
    fn urls_are_encoded_once() {
        assert_eq!(
            encode_url("https://c/1/A's B [x] 100%.7z?md5=a-_&e=1"),
            "https://c/1/A's%20B%20[x]%20100%25.7z?md5=a-_&e=1"
        );
        assert_eq!(encode_url("https://c/A%20B.7z"), "https://c/A%20B.7z");
        assert_eq!(encode_url("https://c/日#1.7z"), "https://c/%E6%97%A5%231.7z");
    }

    #[test]
    fn a_link_with_spaces_downloads() {
        use std::io::{BufRead as _, BufReader};

        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/Skyrim's Paraglider - ONE 3.0.7z?md5=x", server.local_addr().unwrap());
        let serve = std::thread::spawn(move || {
            let (mut stream, _) = server.accept().unwrap();
            let lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
            let request: Vec<String> = lines.take_while(|l| !l.is_empty()).collect();
            stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\ndata").unwrap();
            request[0].clone()
        });
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("a.part");
        let told = std::cell::RefCell::new(Vec::new());
        let report = |received, total| {
            told.borrow_mut().push((received, total));
            Ok(())
        };
        Client::new("key", "test", "0").fetch(&url, &file, &report).unwrap();
        let told = told.into_inner();
        assert_eq!((told.first(), told.last()), (Some(&(0, 4)), Some(&(4, 4))));
        assert_eq!(std::fs::read(&file).unwrap(), b"data");
        assert_eq!(serve.join().unwrap(), "GET /Skyrim's%20Paraglider%20-%20ONE%203.0.7z?md5=x HTTP/1.1");
    }

    #[test]
    fn taken_names_get_a_number() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(free_name(dir.path(), "a.7z"), dir.path().join("a.7z"));
        std::fs::write(dir.path().join("a.7z"), "").unwrap();
        std::fs::write(dir.path().join("a (2).7z.part"), "").unwrap();
        assert_eq!(free_name(dir.path(), "a.7z"), dir.path().join("a (3).7z"));
    }

    #[test]
    fn meta_is_mo2s_format() {
        let link = NxmLink::parse("nxm://skyrimspecialedition/mods/12604/files/35407?key=k&expires=1").unwrap();
        let file = FileInfo { name: "SkyUI".into(), version: "5.2SE".into(), ..FileInfo::default() };
        let meta = meta_ini(&link, &file, "SkyUI\nx");
        assert!(meta.contains("modID=12604\nfileID=35407\n"));
        assert!(meta.contains("modName=SkyUI x\nversion=5.2SE\n"));
    }
}
