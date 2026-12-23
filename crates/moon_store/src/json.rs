//! The whole store as JSON, to read, keep or move by hand: export and import.
//!
//! ```json
//! { "format": 1, "values": [ { "ns": "settings", "key": "gui", "value": { ... } } ] }
//! ```
//!
//! Values are the MessagePack values read as JSON: maps with field names become objects, so
//! an exported file reads like the structs. A value JSON cannot hold (a map with number keys,
//! raw bytes) is kept as `{ "$msgpack": "<hex>" }` and comes back unchanged.

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{Error, Result, Store};

const FORMAT: u32 = 1;
const RAW: &str = "$msgpack";

#[derive(Serialize, Deserialize)]
struct Dump {
    format: u32,
    values: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    ns: String,
    key: String,
    value: Value,
}

impl Store {
    /// Every value, as pretty JSON.
    ///
    /// # Errors
    /// Fails on a database error.
    pub fn export_json(&self) -> Result<String> {
        let rows: Vec<(String, String, Vec<u8>)> = {
            let conn = self.conn.lock();
            let mut stmt = conn.prepare("SELECT ns, key, value FROM kv ORDER BY ns, key")?;
            stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect::<rusqlite::Result<_>>()?
        };
        let values = rows
            .into_iter()
            .map(|(ns, key, blob)| {
                let value = rmp_serde::from_slice::<Value>(&blob).unwrap_or_else(|_| hex(&blob));
                Entry { ns, key, value }
            })
            .collect();
        serde_json::to_string_pretty(&Dump { format: FORMAT, values }).map_err(|e| Error::Io(std::io::Error::other(e)))
    }

    /// Write the values of an export into the store, in one transaction: a value of the same
    /// namespace and key is replaced, the rest of the store stays. Returns how many values
    /// were written.
    ///
    /// # Errors
    /// Fails on JSON that is not an export, or a database error (nothing is written then).
    pub fn import_json(&self, json: &str) -> Result<usize> {
        let bad = |e: String| Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidData, e));
        let dump: Dump = serde_json::from_str(json).map_err(|e| bad(e.to_string()))?;
        if dump.format != FORMAT {
            return Err(bad(format!("unknown export format {}", dump.format)));
        }
        self.batch(|b| {
            for entry in &dump.values {
                let blob = match entry.value.as_object().and_then(|o| o.get(RAW)).and_then(Value::as_str) {
                    Some(raw) => unhex(raw).ok_or_else(|| bad(format!("{}/{}: bad {RAW}", entry.ns, entry.key)))?,
                    None => rmp_serde::to_vec_named(&entry.value).map_err(|source| Error::Encode {
                        ns: entry.ns.clone(),
                        key: entry.key.clone(),
                        source,
                    })?,
                };
                b.put_raw(&entry.ns, &entry.key, &blob)?;
            }
            Ok(dump.values.len())
        })
    }
}

fn hex(bytes: &[u8]) -> Value {
    use std::fmt::Write as _;
    let mut s = String::with_capacity(bytes.len().saturating_mul(2));
    for b in bytes {
        let _ = write!(s, "{b:02x}");
    }
    serde_json::json!({ RAW: s })
}

fn unhex(s: &str) -> Option<Vec<u8>> {
    let (pairs, []) = s.as_bytes().as_chunks::<2>() else { return None };
    pairs.iter().map(|pair| u8::from_str_radix(std::str::from_utf8(pair).ok()?, 16).ok()).collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Serialize};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Settings {
        name: String,
        width: f32,
        hidden: Vec<String>,
        mode: Option<Mode>,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    enum Mode {
        Dark,
        Custom(u8),
    }

    #[test]
    fn round_trips_through_json() {
        let a = Store::memory().unwrap();
        let settings =
            Settings { name: "x".into(), width: 1.5, hidden: vec!["saves".into()], mode: Some(Mode::Custom(3)) };
        a.put("settings", "gui", &settings).unwrap();
        // Number keys: not a JSON object, kept as MessagePack.
        let by_id: BTreeMap<u64, String> = [(7, "seven".to_owned())].into();
        a.put("ids", "k", &by_id).unwrap();
        let json = a.export_json().unwrap();
        assert!(json.contains("\"hidden\""));

        let b = Store::memory().unwrap();
        b.put("other", "stays", &1u8).unwrap();
        assert_eq!(b.import_json(&json).unwrap(), 2);
        assert_eq!(b.get::<Settings>("settings", "gui").unwrap(), Some(settings));
        assert_eq!(b.get::<BTreeMap<u64, String>>("ids", "k").unwrap(), Some(by_id));
        assert_eq!(b.get::<u8>("other", "stays").unwrap(), Some(1));
        assert!(b.import_json("{\"format\": 9, \"values\": []}").is_err());
    }
}
