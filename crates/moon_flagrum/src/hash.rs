// SPDX-License-Identifier: GPL-3.0-or-later
//
// Written with reference to Flagrum (GPL-3.0, https://github.com/Kizari/Flagrum):
// - src/Flagrum.Core/Utilities/Cryptography.cs (FNV-1a hashes, the archive header hash)
// - src/Flagrum.Core/Archive/AssetId.cs (asset ids)
// - src/Flagrum.Core/Archive/ArchiveHelper.cs (`UriHelper.InferExtensionFromUri`)

//! The hashes of the Luminous engine's archives (EARC).

use sha2::{Digest, Sha256};

const SEED_64: u64 = 1_469_598_103_934_665_603;
const PRIME_64: u64 = 1_099_511_628_211;
const URI_HASH_MASK: u64 = 0xFFF_FFFF_FFFF;

/// 64-bit FNV-1a of `value`'s bytes.
#[must_use]
pub fn fnv64(value: &str) -> u64 {
    value.bytes().fold(SEED_64, |hash, b| (hash ^ u64::from(b)).wrapping_mul(PRIME_64))
}

/// Combines two hashes (FNV prime multiply, then xor), as the archive header obfuscation does.
#[must_use]
pub const fn merge(first: u64, second: u64) -> u64 {
    first.wrapping_mul(PRIME_64) ^ second
}

/// The id of the asset at `uri`: the hash of its type (its inferred extension) in the top 20
/// bits, the hash of the URI below.
#[must_use]
pub fn asset_id(uri: &str) -> u64 {
    (fnv64(infer_extension(uri)) << 44) | (fnv64(uri) & URI_HASH_MASK)
}

/// The name Flagrum gives a mod file's fragment: `<HashFileUri64(uri)>.ffg`, where the type
/// hash is taken from everything after the file name's first dot.
#[must_use]
pub fn fragment_hash(uri: &str) -> u64 {
    let name = uri.strip_prefix("data://").unwrap_or(uri);
    let name = name.rsplit('/').next().unwrap_or(name);
    let extension = name.split_once('.').map_or(name, |(_, ext)| ext);
    (fnv64(uri) & URI_HASH_MASK) | ((fnv64(extension) << 44) & !URI_HASH_MASK)
}

/// The archive header hash: SHA-256 of the 64-byte header (with its hash field zeroed),
/// folded to 64 bits from the first, second and fourth word (Flagrum's own folding).
#[must_use]
pub fn header_hash(header: &[u8]) -> u64 {
    let digest = Sha256::digest(header);
    let word = |i: usize| {
        let mut bytes = [0; 8];
        bytes.copy_from_slice(&digest[i * 8..i * 8 + 8]);
        u64::from_le_bytes(bytes)
    };
    word(0) ^ word(1) ^ word(3)
}

/// The type extension of `uri`: everything after its first dot, mapped to the extension of
/// the file type it is stored as (`tif` → `btex`, `ebex@` → `earc`, ...).
#[must_use]
pub fn infer_extension(uri: &str) -> &str {
    let extension = uri.split_once('.').map_or(uri, |(_, ext)| ext);
    URI_EXTENSIONS.binary_search_by(|(key, _)| (*key).cmp(extension)).map_or(extension, |i| URI_EXTENSIONS[i].1)
}

/// `UriHelper._uriToPathExtensionMap`, sorted by key for binary search. Identity entries are
/// left out: a missing key maps to itself.
const URI_EXTENSIONS: &[(&str, &str)] = &[
    ("5.ccf", "5.ccb"),
    ("aiia.xml", "aiia.ref"),
    ("ccf", "ccb"),
    ("color.dds", "color.btex"),
    ("dds", "btex"),
    ("dds.ebex", "dds.earc"),
    ("dds.stpk", "dds.earc"),
    ("ebex", "exml"),
    ("ebex@", "earc"),
    ("ebex@.earcref", "earc"),
    ("exr", "btex"),
    ("folg", "folgbin"),
    ("gmdl", "gmdl.gfxbin"),
    ("gmtl", "gmtl.gfxbin"),
    ("high.folg", "high.folgbin"),
    ("htpk", "earc"),
    ("low.tms", "low.tmsbin"),
    ("mask.dds", "mask.btex"),
    ("max", "win.mab"),
    ("nav_context", "nav_ref"),
    ("nav_world", "nav_world_map"),
    ("png", "btex"),
    ("png.copy", "png"),
    ("prefab", "exml"),
    ("prefab@", "earc"),
    ("prefab@.earcref", "earc"),
    ("sax", "win.sab"),
    ("sax ", "sax"),
    ("swf", "swfb"),
    ("tco", "tcophysx"),
    ("tga", "btex"),
    ("tif", "btex"),
    ("tif.tif", "tif.btex"),
    ("tif_$h.tif", "tif_$h.btex"),
    ("tms", "tmsbin"),
    ("tpd", "tpdbin"),
    ("wth2", "wth2b"),
    ("wthcl", "wthclb"),
    ("wthex", "wthexb"),
    ("wthpe", "wthpeb"),
    ("wthsky", "wthskyb"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_extension_table_is_sorted() {
        assert!(URI_EXTENSIONS.windows(2).all(|w| w[0].0 < w[1].0), "binary search needs order");
    }

    #[test]
    fn uris_get_the_type_they_are_stored_as() {
        assert_eq!(infer_extension("data://a/b.tif"), "btex");
        assert_eq!(infer_extension("data://a/b.ebex@"), "earc");
        assert_eq!(infer_extension("data://a/b.unknown"), "unknown");
        assert_eq!(fnv64(""), SEED_64);
        let id = asset_id("data://a/b.tif");
        assert_eq!(id >> 44, fnv64("btex") & 0xF_FFFF);
        assert_eq!(id & URI_HASH_MASK, fnv64("data://a/b.tif") & URI_HASH_MASK);
    }
}
