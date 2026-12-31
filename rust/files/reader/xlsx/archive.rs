//! Read-only, bounded XLSX parts. No filesystem extraction, ZIP64, encryption
//! or macro payloads. Only the requested worksheet and its metadata inflate.
use anyhow::{Context, Result, ensure};
use flate2::{Crc, read::DeflateDecoder};
use std::{collections::BTreeMap, io::Read};

pub(super) struct Archive<'a>(BTreeMap<&'a str, Part<'a>>);
struct Part<'a> {
    bytes: &'a [u8],
    deflated: bool,
    size: usize,
    crc: u32,
}

fn short(data: &[u8], pos: usize) -> Result<usize> {
    Ok(u16::from_le_bytes(data.get(pos..pos + 2).context("Short header")?.try_into()?) as usize)
}
fn long(data: &[u8], pos: usize) -> Result<usize> {
    Ok(u32::from_le_bytes(data.get(pos..pos + 4).context("Short header")?.try_into()?) as usize)
}

impl<'a> Archive<'a> {
    pub fn open(bytes: &'a [u8]) -> Result<Self> {
        let end = bytes.len().checked_sub(22).context("Short workbook")?;
        let pos = (end.saturating_sub(65535)..=end)
            .rev()
            .find(|&p| {
                &bytes[p..p + 4] == b"PK\x05\x06" && short(bytes, p + 20).ok() == Some(end - p)
            })
            .context("Missing central directory")?;
        let count = short(bytes, pos + 10)?;
        ensure!(
            long(bytes, pos + 4)? == 0 && short(bytes, pos + 8)? == count && count <= 2000,
            "Invalid archive"
        );
        let offset = long(bytes, pos + 16)?;
        ensure!(
            offset.checked_add(long(bytes, pos + 12)?) == Some(pos),
            "Invalid directory"
        );
        let mut directory = &bytes[offset..pos];
        let mut parts = BTreeMap::new();
        let mut total = 0usize;
        for _ in 0..count {
            ensure!(directory.starts_with(b"PK\x01\x02"), "Bad directory entry");
            let method = short(directory, 10)?;
            let packed = long(directory, 20)?;
            let size = long(directory, 24)?;
            total = total.checked_add(size).context("Workbook overflow")?;
            ensure!(
                total <= 64 * 1024 * 1024
                    && short(directory, 8)? & 1 == 0
                    && matches!(method, 0 | 8),
                "Unsupported workbook"
            );
            let name_end = 46 + short(directory, 28)?;
            let name = std::str::from_utf8(directory.get(46..name_end).context("Missing name")?)?;
            ensure!(
                !name.to_ascii_lowercase().ends_with("vbaproject.bin"),
                "Macro workbook"
            );
            let local = bytes
                .get(long(directory, 42)?..offset)
                .context("Bad header offset")?;
            ensure!(
                local.starts_with(b"PK\x03\x04")
                    && short(local, 6)? & 1 == 0
                    && short(local, 8)? == method,
                "Invalid local header"
            );
            let end_name = 30 + short(local, 26)?;
            ensure!(
                local.get(30..end_name) == Some(name.as_bytes()),
                "Mismatched name"
            );
            let start = end_name + short(local, 28)?;
            let bytes = local
                .get(start..)
                .and_then(|buf| buf.get(..packed))
                .context("Truncated part")?;
            let part = Part {
                bytes,
                size,
                deflated: method == 8,
                crc: long(directory, 16)? as u32,
            };
            ensure!(parts.insert(name, part).is_none(), "Duplicate part");
            directory = directory
                .get(name_end + short(directory, 30)? + short(directory, 32)?..)
                .context("Invalid entry")?;
        }
        ensure!(directory.is_empty(), "Extra entries");
        Ok(Self(parts))
    }

    pub fn part(&self, name: &str) -> Result<Option<String>> {
        let Some(part) = self.0.get(name) else {
            return Ok(None);
        };
        let mut out = Vec::new();
        if part.deflated {
            DeflateDecoder::new(part.bytes)
                .take(part.size as u64 + 1)
                .read_to_end(&mut out)?;
        } else {
            out.extend_from_slice(part.bytes);
        }
        let mut crc = Crc::new();
        crc.update(&out);
        ensure!(
            out.len() == part.size && crc.sum() == part.crc,
            "Corrupt part"
        );
        Ok(Some(String::from_utf8(out)?))
    }

    pub fn required(&self, name: &str) -> Result<String> {
        self.part(name)?.context("Missing workbook part")
    }
}
