//! RC4 decryption for legacy Wrapper: Offline assets.
//!
//! The classic asset store mixes plain SWFs with two generations of RC4
//! encrypted SWFs. The first-generation key (`g0o1a...`) is only used for a
//! handful of older theme packs. The modern key is derived deterministically
//! from `anifire.util.UtilMath.randomizeKebo()`:
//!
//! ```text
//! UtilDictOffline.error[5]              = "thumbtray_error"
//! getValueByKey("thumbtray_error")      = "constant_error"
//! getValueByKey("constant_error")       = "Err, Sorry please try again later"
//! substr(5)                             = "Sorry please try again later"
//! strip whitespace, lowercase           = "sorrypleasetryagainlater"
//! ```
//!
//! We keep the derivation documented instead of hiding it behind a magic
//! constant. Assets are decrypted during import/indexing, never while playing.

use std::borrow::Cow;

pub const LEGACY_RC4_KEY: &[u8] = b"g0o1a2n3i4m5a6t7e";
pub const FAST_RC4_KEY: &[u8] = b"sorrypleasetryagainlater";

pub const SWF_MAGICS: [&[u8; 3]; 3] = [b"FWS", b"CWS", b"ZWS"];

pub fn is_encrypted(data: &[u8]) -> bool {
    !looks_like_swf(data)
}

pub fn looks_like_swf(data: &[u8]) -> bool {
    data.len() >= 8 && SWF_MAGICS.iter().any(|m| data.starts_with(*m))
}

/// Recreate the string the original ActionScript derives at runtime.
pub fn derive_fast_key() -> String {
    let error = [
        "nsawin_warning",
        "sharing_errmessage",
        "nsawin_error",
        "pubwin_error",
        "assetinfo_error",
        "thumbtray_error",
        "fontchooser_error",
        "assettool_error",
        "nsawin_error",
    ];
    // randomizeKebo() algebraically collapses to index 5 for every input.
    let first = match error[5] {
        "thumbtray_error" => "constant_error",
        _ => unreachable!(),
    };
    let message = match first {
        "constant_error" => "Err, Sorry please try again later",
        _ => unreachable!(),
    };
    message[5..]
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect::<String>()
        .to_lowercase()
}

/// RC4, byte-for-byte compatible with anifire.util.Crypto.FastRC4.
pub fn rc4(data: &[u8], key: &[u8]) -> Vec<u8> {
    if key.is_empty() {
        return data.to_vec();
    }
    let mut s = [0u8; 256];
    for (i, v) in s.iter_mut().enumerate() {
        *v = i as u8;
    }
    let mut j: u8 = 0;
    let mut k = 0usize;
    for i in 0..256 {
        if k >= key.len() {
            k = 0;
        }
        j = j.wrapping_add(s[i]).wrapping_add(key[k]);
        s.swap(i, j as usize);
        k += 1;
    }
    let mut out = Vec::with_capacity(data.len());
    let mut i: u8 = 0;
    let mut j: u8 = 0;
    for &byte in data {
        i = i.wrapping_add(1);
        j = j.wrapping_add(s[i as usize]);
        s.swap(i as usize, j as usize);
        let idx = s[i as usize].wrapping_add(s[j as usize]);
        out.push(byte ^ s[idx as usize]);
    }
    out
}

pub fn decrypt_with_key(data: &[u8], key: &[u8]) -> Vec<u8> {
    rc4(data, key)
}

/// Decrypt a legacy asset if necessary. Plain SWFs are returned unchanged.
pub fn decrypt_asset(data: &[u8]) -> anyhow::Result<Cow<'_, [u8]>> {
    if looks_like_swf(data) {
        return Ok(Cow::Borrowed(data));
    }
    if data.len() < 10 {
        anyhow::bail!("asset is too small to be a SWF");
    }
    let probe = rc4(&data[..10], FAST_RC4_KEY);
    if looks_like_swf(&probe) {
        return Ok(Cow::Owned(rc4(data, FAST_RC4_KEY)));
    }
    let probe = rc4(&data[..10], LEGACY_RC4_KEY);
    if looks_like_swf(&probe) {
        return Ok(Cow::Owned(rc4(data, LEGACY_RC4_KEY)));
    }
    anyhow::bail!("not a recognized SWF or Wrapper: Offline asset")
}

/// Decrypt into an owned buffer (handy for parsers that require ownership).
pub fn decrypt_asset_owned(data: &[u8]) -> anyhow::Result<Vec<u8>> {
    Ok(decrypt_asset(data)?.into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn key_derivation_is_stable() {
        assert_eq!(derive_fast_key(), "sorrypleasetryagainlater");
    }

    #[test]
    fn rc4_roundtrip() {
        let data = b"Zapper \x00\x01\x02 test";
        let enc = rc4(data, FAST_RC4_KEY);
        assert_ne!(&enc[..], &data[..]);
        assert_eq!(rc4(&enc, FAST_RC4_KEY), data);
    }
}
