//! What the name of a downloaded archive tells about the mod: Nexus writes the mod id and
//! the version into it.

use std::path::Path;

use super::download_meta;

/// The mod an archive holds, as far as its `.meta` or its name tells.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Guess {
    pub name: String,
    pub version: String,
    pub nexus_id: Option<u64>,
}

pub fn guess(archive: &Path) -> Guess {
    if let Some(guess) = download_meta::read(archive) {
        return guess;
    }
    // A folder's whole name: `My.Mod v1.2` has no extension to cut.
    let stem = if archive.is_dir() { archive.file_name() } else { archive.file_stem() };
    let stem = stem.map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    spaced(&stem)
        .or_else(|| dashed(&stem))
        .unwrap_or_else(|| Guess { name: stem.trim().to_owned(), ..Guess::default() })
}

fn is_number(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|b| b.is_ascii_digit())
}

/// Nexus names since 2026: `Creature Motion 200397 1.5.0 2026-11-27T07-48Z kATsM08bc` is the
/// name, the mod id, the version, the upload time and a random id. Read from the end: the
/// name can have numbers of its own.
fn spaced(stem: &str) -> Option<Guess> {
    let words: Vec<&str> = stem.split_whitespace().collect();
    // What follows the time is not looked at: a browser adds ` (1)` to a second download.
    let time = words.iter().rposition(|word| is_upload_time(word))?;
    let before = &words[..time];
    // The version is one word; else (none, or `1.0 beta`) the last number is the id.
    let id = before
        .len()
        .checked_sub(2)
        .filter(|&i| is_number(before[i]))
        .or_else(|| before.iter().rposition(|word| is_number(word)))
        .filter(|&i| i > 0)?;
    Some(Guess {
        name: before[..id].join(" "),
        version: before[id.saturating_add(1)..].join(" "),
        nexus_id: before[id].parse().ok(),
    })
}

/// `2026-11-27T07-48Z`.
fn is_upload_time(word: &str) -> bool {
    let shape = b"0000-00-00T00-00Z";
    word.len() == shape.len()
        && word.bytes().zip(shape).all(|(b, &s)| if s == b'0' { b.is_ascii_digit() } else { b == s })
}

/// Older Nexus names, as MO2 reads them: `SkyUI_5_2_SE-12604-5-2SE-1573598547` is mod
/// "SkyUI_5_2_SE", Nexus id 12604, version 5.2SE, and the upload time.
fn dashed(stem: &str) -> Option<Guess> {
    let mut parts: Vec<&str> = stem.split('-').collect();
    if parts.len() < 3 || !parts.last().is_some_and(|time| is_number(time) && time.len() >= 9) {
        return None;
    }
    parts.pop();
    let id = (1..parts.len()).find(|&i| is_number(parts[i]))?;
    Some(Guess {
        name: parts[..id].join("-").trim().to_owned(),
        version: parts[id.saturating_add(1)..].join("."),
        nexus_id: parts[id].parse().ok(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(file: &str, name: &str, version: &str, nexus_id: Option<u64>) {
        let expected = Guess { name: name.into(), version: version.into(), nexus_id };
        assert_eq!(guess(Path::new(file)), expected, "{file}");
    }

    #[test]
    fn reads_dashed_nexus_names() {
        check("SkyUI_5_2_SE-12604-5-2SE-1573598547.7z", "SkyUI_5_2_SE", "5.2SE", Some(12604));
        check("My-Mod-Name-123-1-0-1700000000.zip", "My-Mod-Name", "1.0", Some(123));
        check("Plain Mod.rar", "Plain Mod", "", None);
    }

    #[test]
    fn reads_spaced_nexus_names() {
        check(
            "True Traversal 1.1 (AE 1.6.1170) 203971 1.1.2 2026-12-22T06-54Z 31i7IlaRZ.7z",
            "True Traversal 1.1 (AE 1.6.1170)",
            "1.1.2",
            Some(203_971),
        );
        check(
            "EatingSleepingDrinking - KuNeruNomu - NG 65868 2.3.0 2026-09-06T06-12Z FpnkHZEet.7z",
            "EatingSleepingDrinking - KuNeruNomu - NG",
            "2.3.0",
            Some(65868),
        );
        check("FreeClimb 193552 0.4.0-beta 2026-10-01T12-44Z n0oTCmXPu.zip", "FreeClimb", "0.4.0-beta", Some(193_552));
        // A version that is a plain number, one of two words, none; a second download.
        check("Mod 2 1234 5 2026-10-01T12-44Z n0oTCmXPu.zip", "Mod 2", "5", Some(1234));
        check("Mod 1234 1.0 beta 2026-10-01T12-44Z n0oTCmXPu.zip", "Mod", "1.0 beta", Some(1234));
        check("Mod 1234 2026-10-01T12-44Z n0oTCmXPu.zip", "Mod", "", Some(1234));
        check("Mod 1234 1.0 2026-10-01T12-44Z n0oTCmXPu (1).zip", "Mod", "1.0", Some(1234));
        // No id, or no name: the whole name stays.
        check("Mod 2026-10-01T12-44Z n0oTCmXPu.zip", "Mod 2026-10-01T12-44Z n0oTCmXPu", "", None);
    }
}
