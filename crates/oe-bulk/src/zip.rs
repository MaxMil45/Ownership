//! Just enough of the ZIP format for the SEC's bulk archives: the central
//! directory, stored and deflated entries, CRC-32 checks, and ZIP64 (the bulk
//! `submissions.zip` has more than 65,535 files). No encryption (reported as an
//! error).

use std::fmt;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ZipError(pub String);

impl fmt::Display for ZipError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "zip: {}", self.0)
    }
}

impl std::error::Error for ZipError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ZipError> {
    Err(ZipError(msg.into()))
}

/// `n` bytes at `at`, never overflowing on a corrupt offset.
fn bytes_at(b: &[u8], at: usize, n: usize) -> Option<&[u8]> {
    b.get(at..at.checked_add(n)?)
}

fn u16_at(b: &[u8], at: usize) -> Result<u16, ZipError> {
    bytes_at(b, at, 2)
        .map(|s| u16::from_le_bytes([s[0], s[1]]))
        .ok_or_else(|| ZipError("truncated".into()))
}

fn u32_at(b: &[u8], at: usize) -> Result<u32, ZipError> {
    bytes_at(b, at, 4)
        .map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
        .ok_or_else(|| ZipError("truncated".into()))
}

fn u64_at(b: &[u8], at: usize) -> Result<u64, ZipError> {
    let s = bytes_at(b, at, 8).ok_or_else(|| ZipError("truncated".into()))?;
    let mut a = [0u8; 8];
    a.copy_from_slice(s);
    Ok(u64::from_le_bytes(a))
}

fn to_usize(v: u64) -> Result<usize, ZipError> {
    usize::try_from(v).map_err(|_| ZipError("size too large for this computer".into()))
}

/// Where the ZIP64 end-of-central-directory record says the entries are:
/// `(count, central directory offset)`. `eocd` is the classic record's offset.
fn zip64_directory(bytes: &[u8], eocd: usize) -> Result<(usize, usize), ZipError> {
    let locator = eocd
        .checked_sub(20)
        .ok_or_else(|| ZipError("ZIP64 locator missing".into()))?;
    if u32_at(bytes, locator)? != 0x0706_4b50 {
        return err("ZIP64 locator missing");
    }
    let record = to_usize(u64_at(bytes, locator + 8)?)?;
    if u32_at(bytes, record)? != 0x0606_4b50 {
        return err("bad ZIP64 end of central directory");
    }
    if record >= bytes.len() {
        return err("bad ZIP64 end of central directory");
    }
    Ok((
        to_usize(u64_at(bytes, record + 32)?)?,
        to_usize(u64_at(bytes, record + 48)?)?,
    ))
}

/// The ZIP64 extra field (id 1) of a central entry: the 64-bit values for those of
/// size, compressed size and local offset (in that order) that are `0xFFFFFFFF`.
fn zip64_values(extra: &[u8], wanted: [bool; 3]) -> Result<[Option<u64>; 3], ZipError> {
    let mut at = 0;
    while at + 4 <= extra.len() {
        let id = u16_at(extra, at)?;
        let len = u16_at(extra, at + 2)? as usize;
        if id == 1 {
            let mut out = [None; 3];
            let mut p = at + 4;
            for (slot, want) in out.iter_mut().zip(wanted) {
                if want {
                    *slot = Some(u64_at(extra, p)?);
                    p += 8;
                }
            }
            return Ok(out);
        }
        at += 4 + len;
    }
    err("ZIP64 extra field missing")
}

/// One file in the archive, as its central directory describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    pub name: String,
    method: u16,
    flags: u16,
    crc: u32,
    compressed: u64,
    size: u64,
    local_offset: u64,
}

pub struct Archive<'a> {
    bytes: &'a [u8],
    pub entries: Vec<Entry>,
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Archive<'a>, ZipError> {
        // The end-of-central-directory record is in the last 64 KiB + 22 bytes.
        let start = bytes.len().saturating_sub(22 + 65_535);
        let eocd = (start..bytes.len().saturating_sub(21))
            .rev()
            .find(|&i| bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06])
            .ok_or_else(|| ZipError("not a zip file (no end of central directory)".into()))?;
        let mut count = u16_at(bytes, eocd + 10)? as usize;
        let mut cd_offset = u32_at(bytes, eocd + 16)? as usize;
        if count == 0xFFFF || cd_offset == 0xFFFF_FFFF {
            (count, cd_offset) = zip64_directory(bytes, eocd)?;
        }
        // Each central entry takes at least 46 bytes: a corrupt count cannot ask for more.
        let mut entries = Vec::with_capacity(count.min(bytes.len() / 46));
        let mut at = cd_offset;
        for _ in 0..count {
            if u32_at(bytes, at)? != 0x0201_4b50 {
                return err("bad central directory entry");
            }
            let name_len = u16_at(
                bytes,
                at.checked_add(28)
                    .ok_or_else(|| ZipError("offset overflow".into()))?,
            )? as usize;
            let extra_len = u16_at(
                bytes,
                at.checked_add(30)
                    .ok_or_else(|| ZipError("offset overflow".into()))?,
            )? as usize;
            let comment_len = u16_at(
                bytes,
                at.checked_add(32)
                    .ok_or_else(|| ZipError("offset overflow".into()))?,
            )? as usize;
            let name_start = at
                .checked_add(46)
                .ok_or_else(|| ZipError("offset overflow".into()))?;
            let name_end = name_start
                .checked_add(name_len)
                .ok_or_else(|| ZipError("offset overflow".into()))?;
            let name = bytes
                .get(name_start..name_end)
                .ok_or_else(|| ZipError("truncated name".into()))?;
            let compressed = u32_at(bytes, at + 20)?;
            let size = u32_at(bytes, at + 24)?;
            let local_offset = u32_at(bytes, at + 42)?;
            let wide = [size, compressed, local_offset].map(|v| v == 0xFFFF_FFFF);
            let extra_end = name_end
                .checked_add(extra_len)
                .ok_or_else(|| ZipError("offset overflow".into()))?;
            let [big_size, big_compressed, big_offset] = if wide.iter().any(|&w| w) {
                let extra = bytes
                    .get(name_end..extra_end)
                    .ok_or_else(|| ZipError("truncated extra field".into()))?;
                zip64_values(extra, wide)?
            } else {
                [None; 3]
            };
            entries.push(Entry {
                name: String::from_utf8_lossy(name).into_owned(),
                flags: u16_at(bytes, at + 8)?,
                method: u16_at(bytes, at + 10)?,
                crc: u32_at(bytes, at + 16)?,
                compressed: big_compressed.unwrap_or(u64::from(compressed)),
                size: big_size.unwrap_or(u64::from(size)),
                local_offset: big_offset.unwrap_or(u64::from(local_offset)),
            });
            at = extra_end
                .checked_add(comment_len)
                .ok_or_else(|| ZipError("offset overflow".into()))?;
        }
        Ok(Archive { bytes, entries })
    }

    /// The entry whose file name (after any folder) is `name`, ignoring
    /// case. Whole names only: `DERIV_TRANS.tsv` must not find
    /// `NONDERIV_TRANS.tsv`.
    pub fn find(&self, name: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| {
            e.name
                .rsplit(['/', '\\'])
                .next()
                .is_some_and(|f| f.eq_ignore_ascii_case(name))
        })
    }

    /// The entry's bytes, decompressed and checked against its CRC-32.
    pub fn read(&self, e: &Entry) -> Result<Vec<u8>, ZipError> {
        if e.flags & 1 != 0 {
            return err(format!("{} is encrypted", e.name));
        }
        let at = to_usize(e.local_offset)?;
        if u32_at(self.bytes, at)? != 0x0403_4b50 {
            return err(format!("{}: bad local header", e.name));
        }
        let name_len = u16_at(
            self.bytes,
            at.checked_add(26)
                .ok_or_else(|| ZipError(format!("{}: offset overflow", e.name)))?,
        )? as usize;
        let extra_len = u16_at(
            self.bytes,
            at.checked_add(28)
                .ok_or_else(|| ZipError(format!("{}: offset overflow", e.name)))?,
        )? as usize;
        let data_start = at
            .checked_add(30)
            .and_then(|v| v.checked_add(name_len))
            .and_then(|v| v.checked_add(extra_len))
            .ok_or_else(|| ZipError(format!("{}: offset overflow", e.name)))?;
        let data = self
            .bytes
            .get(
                data_start
                    ..data_start
                        .checked_add(to_usize(e.compressed)?)
                        .ok_or_else(|| ZipError(format!("{}: bad size", e.name)))?,
            )
            .ok_or_else(|| ZipError(format!("{}: truncated data", e.name)))?;
        let out = match e.method {
            0 => data.to_vec(),
            8 => miniz_oxide::inflate::decompress_to_vec(data)
                .map_err(|x| ZipError(format!("{}: inflate failed ({x:?})", e.name)))?,
            m => return err(format!("{}: compression method {m} not supported", e.name)),
        };
        if out.len() as u64 != e.size {
            return err(format!(
                "{}: {} bytes, expected {}",
                e.name,
                out.len(),
                e.size
            ));
        }
        if crc32fast::hash(&out) != e.crc {
            return err(format!("{}: CRC-32 mismatch", e.name));
        }
        Ok(out)
    }
}

/// For tests in this and other crates: builds a small archive by hand, each
/// file stored or deflated. Not for real archives (no zip64, no checks).
#[doc(hidden)]
pub mod tests_support {
    /// `(name, bytes, deflate)` per file.
    pub fn write(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut central = Vec::new();
        for (name, data, deflate) in files {
            let body = if *deflate {
                miniz_oxide::deflate::compress_to_vec(data, 6)
            } else {
                data.to_vec()
            };
            let method: u16 = if *deflate { 8 } else { 0 };
            let crc = crc32fast::hash(data);
            let offset = out.len() as u32;
            out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 20, 0, 0, 0]);
            out.extend_from_slice(&method.to_le_bytes());
            out.extend_from_slice(&[0, 0, 0, 0]);
            out.extend_from_slice(&crc.to_le_bytes());
            out.extend_from_slice(&(body.len() as u32).to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&(name.len() as u16).to_le_bytes());
            out.extend_from_slice(&[0, 0]);
            out.extend_from_slice(name.as_bytes());
            out.extend_from_slice(&body);

            central.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 20, 0, 20, 0, 0, 0]);
            central.extend_from_slice(&method.to_le_bytes());
            central.extend_from_slice(&[0, 0, 0, 0]);
            central.extend_from_slice(&crc.to_le_bytes());
            central.extend_from_slice(&(body.len() as u32).to_le_bytes());
            central.extend_from_slice(&(data.len() as u32).to_le_bytes());
            central.extend_from_slice(&(name.len() as u16).to_le_bytes());
            central.extend_from_slice(&[0; 12]);
            central.extend_from_slice(&offset.to_le_bytes());
            central.extend_from_slice(name.as_bytes());
        }
        let cd_offset = out.len() as u32;
        out.extend_from_slice(&central);
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0]);
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(files.len() as u16).to_le_bytes());
        out.extend_from_slice(&(central.len() as u32).to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&[0, 0]);
        out
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn make_zip(files: &[(&str, &[u8], bool)]) -> Vec<u8> {
        tests_support::write(files)
    }

    #[test]
    fn reads_stored_and_deflated_entries() {
        let big = "ACCESSION_NUMBER\tX\n".repeat(500);
        let z = make_zip(&[
            ("a/SUBMISSION.tsv", big.as_bytes(), true),
            ("readme.txt", b"hello", false),
        ]);
        let a = Archive::open(&z).unwrap();
        assert_eq!(a.entries.len(), 2);
        let e = a.find("submission.TSV").unwrap();
        assert_eq!(a.read(e).unwrap(), big.as_bytes());
        assert_eq!(a.read(a.find("readme.txt").unwrap()).unwrap(), b"hello");
        assert!(a.find("missing.tsv").is_none());
        assert!(a.find("MISSION.tsv").is_none(), "whole file names only");
    }

    #[test]
    fn deriv_trans_is_not_nonderiv_trans() {
        let z = make_zip(&[
            ("NONDERIV_TRANS.tsv", b"non", false),
            ("DERIV_TRANS.tsv", b"deriv", false),
        ]);
        let a = Archive::open(&z).unwrap();
        assert_eq!(
            a.read(a.find("DERIV_TRANS.tsv").unwrap()).unwrap(),
            b"deriv"
        );
        assert_eq!(
            a.read(a.find("nonderiv_trans.tsv").unwrap()).unwrap(),
            b"non"
        );
    }

    #[test]
    fn rejects_damage() {
        assert!(Archive::open(b"not a zip at all, just text").is_err());
        let mut z = make_zip(&[("x.tsv", b"abcdefgh", false)]);
        // Flip a data byte: the CRC check must catch it.
        let pos = z.windows(8).position(|w| w == b"abcdefgh").unwrap();
        z[pos] = b'X';
        let a = Archive::open(&z).unwrap();
        assert!(a.read(&a.entries[0]).unwrap_err().0.contains("CRC"));
    }

    /// A one-file archive written the ZIP64 way: sizes and offset in the extra
    /// field, the entry count and directory offset in the ZIP64 records.
    fn zip64_archive(name: &str, data: &[u8]) -> Vec<u8> {
        let crc = crc32fast::hash(data);
        let mut out = Vec::new();
        out.extend_from_slice(&[0x50, 0x4b, 0x03, 0x04, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&[0xFF; 8]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes());
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&16u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(data);

        let cd_offset = out.len() as u64;
        out.extend_from_slice(&[0x50, 0x4b, 0x01, 0x02, 45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&[0xFF; 8]);
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&28u16.to_le_bytes());
        // Comment length, disk, internal and external attributes; then the offset.
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(&[0xFF; 4]);
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&24u16.to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&(data.len() as u64).to_le_bytes());
        out.extend_from_slice(&0u64.to_le_bytes());
        let cd_size = out.len() as u64 - cd_offset;

        let record = out.len() as u64;
        out.extend_from_slice(&[0x50, 0x4b, 0x06, 0x06]);
        out.extend_from_slice(&44u64.to_le_bytes());
        out.extend_from_slice(&[45, 0, 45, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        out.extend_from_slice(&1u64.to_le_bytes());
        out.extend_from_slice(&1u64.to_le_bytes());
        out.extend_from_slice(&cd_size.to_le_bytes());
        out.extend_from_slice(&cd_offset.to_le_bytes());
        out.extend_from_slice(&[0x50, 0x4b, 0x06, 0x07, 0, 0, 0, 0]);
        out.extend_from_slice(&record.to_le_bytes());
        out.extend_from_slice(&1u32.to_le_bytes());
        out.extend_from_slice(&[0x50, 0x4b, 0x05, 0x06, 0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF]);
        out.extend_from_slice(&[0xFF; 8]);
        out.extend_from_slice(&[0, 0]);
        out
    }

    #[test]
    fn reads_zip64_archives() {
        let z = zip64_archive("CIK0000000042.json", b"{\"cik\":42}");
        let a = Archive::open(&z).unwrap();
        assert_eq!(a.entries.len(), 1);
        assert_eq!(a.read(&a.entries[0]).unwrap(), b"{\"cik\":42}");
        // A ZIP64 marker with no locator in front of it is an error, not a panic.
        let mut broken = z.clone();
        let loc = broken
            .windows(4)
            .rposition(|w| w == [0x50, 0x4b, 0x06, 0x07])
            .unwrap();
        broken[loc] = 0;
        assert!(Archive::open(&broken).is_err());
    }
}
