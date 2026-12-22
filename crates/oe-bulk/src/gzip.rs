//! gzip (RFC 1952) for the local web server's larger answers and the N-PX
//! cache files. Built from the deflate and CRC code this crate already depends
//! on, so no new dependency is needed.

/// `data` as one gzip member (no name, no timestamp).
pub fn gzip(data: &[u8]) -> Vec<u8> {
    let body = miniz_oxide::deflate::compress_to_vec(data, 6);
    let mut out = Vec::with_capacity(body.len() + 18);
    // magic, deflate, no flags, no mtime, no extra flags, OS unknown
    out.extend_from_slice(&[0x1f, 0x8b, 8, 0, 0, 0, 0, 0, 0, 255]);
    out.extend_from_slice(&body);
    out.extend_from_slice(&crc32fast::hash(data).to_le_bytes());
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out
}

/// The data of one gzip member written by [`gzip`] (no optional fields),
/// checked against its CRC and length.
pub fn gunzip(z: &[u8]) -> Result<Vec<u8>, crate::BulkError> {
    let bad = |m: &str| crate::BulkError(format!("gzip: {m}"));
    if z.len() < 18 || z[..3] != [0x1f, 0x8b, 8] || z[3] != 0 {
        return Err(bad("not a plain gzip member"));
    }
    let n = z.len();
    let out =
        miniz_oxide::inflate::decompress_to_vec(&z[10..n - 8]).map_err(|_| bad("damaged data"))?;
    if crc32fast::hash(&out).to_le_bytes() != z[n - 8..n - 4]
        || (out.len() as u32).to_le_bytes() != z[n - 4..]
    {
        return Err(bad("check failed"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gzip_member_round_trips_and_shrinks_repetitive_json() {
        let json = "{\"a\":[1,2,3],\"name\":\"Berkshire Hathaway\"},".repeat(500);
        let z = gzip(json.as_bytes());
        assert!(z.len() < json.len() / 5);
        assert_eq!(gunzip(&z).unwrap(), json.as_bytes());
        assert_eq!(gunzip(&gzip(b"")).unwrap(), b"");
        let mut damaged = z.clone();
        let last = damaged.len() - 1;
        damaged[last] ^= 1;
        assert!(gunzip(&damaged).is_err());
        assert!(gunzip(b"nope").is_err());
    }
}
