//! gzip (RFC 1952) for the local web server's larger answers. Built from the
//! deflate and CRC code this crate already depends on, so the server needs no
//! new dependency.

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

#[cfg(test)]
mod tests {
    use super::*;

    fn gunzip(z: &[u8]) -> Vec<u8> {
        assert_eq!(&z[..4], &[0x1f, 0x8b, 8, 0]);
        let n = z.len();
        let out = miniz_oxide::inflate::decompress_to_vec(&z[10..n - 8]).unwrap();
        assert_eq!(crc32fast::hash(&out).to_le_bytes(), z[n - 8..n - 4]);
        assert_eq!((out.len() as u32).to_le_bytes(), z[n - 4..]);
        out
    }

    #[test]
    fn a_gzip_member_round_trips_and_shrinks_repetitive_json() {
        let json = "{\"a\":[1,2,3],\"name\":\"Berkshire Hathaway\"},".repeat(500);
        let z = gzip(json.as_bytes());
        assert!(z.len() < json.len() / 5);
        assert_eq!(gunzip(&z), json.as_bytes());
        assert_eq!(gunzip(&gzip(b"")), b"");
    }
}
