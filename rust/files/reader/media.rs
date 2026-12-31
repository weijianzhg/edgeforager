//! Fixed native programs and temporary files only. Never forward names,
//! arbitrary command arguments, or tool stderr from a document.
use super::{Options, lines, paginate};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

fn tool(dir: &Path, exe: &str, args: &[&str]) -> Result<String> {
    let output = dir.join("stdout");
    let status = Command::new("/usr/bin/timeout")
        .args(["-k", "1", "24", exe])
        .args(args)
        .current_dir(dir)
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OMP_THREAD_LIMIT", "1")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(fs::File::create(&output)?)
        .status()?;
    ensure!(status.success(), "Document tool failed");
    Ok(fs::read_to_string(output)?)
}

pub(super) fn read(bytes: &[u8], ext: &str, opt: &Options, result: &mut Value) -> Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    // Only hand the verified bytes to the decoder, never reopen an input.
    let image = if matches!(ext, "jpg" | "jpeg") {
        "page.jpg"
    } else {
        "page.png"
    };
    if ext == "pdf" {
        fs::write(dir.join("input.pdf"), bytes)?;
        let page = opt.page.to_string();
        result["page"] = json!(opt.page);
        if let Ok(info) = tool(dir, "/usr/bin/pdfinfo", &["input.pdf"])
            && let Some(count) = info
                .lines()
                .find_map(|l| l.strip_prefix("Pages:")?.trim().parse::<usize>().ok())
        {
            ensure!(opt.page <= count, "Page out of range");
            result["pages"] = json!(count);
        }
        if !opt.ocr {
            let text = tool(
                dir,
                "/usr/bin/pdftotext",
                &[
                    "-layout",
                    "-nopgbrk",
                    "-f",
                    &page,
                    "-l",
                    &page,
                    "input.pdf",
                    "-",
                ],
            )?;
            if !text.trim().is_empty() {
                result["method"] = json!("pdf_text");
                return lines(&text, opt, result);
            }
        }
        tool(
            dir,
            "/usr/bin/pdftoppm",
            &[
                "-png",
                "-singlefile",
                "-scale-to",
                "2200",
                "-f",
                &page,
                "-l",
                &page,
                "input.pdf",
                "page",
            ],
        )?;
        check_image(&fs::read(dir.join("page.png"))?)?;
    } else {
        check_image(bytes)?;
        fs::write(dir.join(image), bytes)?;
    }
    let words = tool(
        dir,
        "/usr/bin/tesseract",
        &[image, "stdout", "-l", "eng", "--psm", "6", "tsv"],
    )?;
    result["method"] = json!("ocr");
    result["warning"] =
        json!("Approximate OCR. Verify signs, decimal places and totals independently.");
    paginate(ocr_lines(&words)?.into_iter().map(Ok), opt, result)
}

fn ocr_lines(tsv: &str) -> Result<Vec<Value>> {
    let mut rows = Vec::new();
    let mut key = None;
    let mut text = String::new();
    let mut min = 100.0_f64;
    for line in tsv.lines().skip(1) {
        let fields: Vec<_> = line.splitn(12, '\t').collect();
        if fields.len() != 12 || fields[0] != "5" || fields[11].is_empty() {
            continue;
        }
        let next = [fields[1], fields[2], fields[3], fields[4]];
        if key.is_some_and(|k| k != next) {
            rows.push(json!({"text":text,"min_confidence":min}));
            text.clear();
            min = 100.0;
        }
        key = Some(next);
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(fields[11]);
        min = min.min(fields[10].parse()?);
    }
    ensure!(!text.is_empty(), "No reliable text");
    rows.push(json!({"text":text,"min_confidence":min}));
    Ok(rows)
}

// Bound dimensions before Leptonica decodes pixels. Reject animated PNGs.
fn check_image(data: &[u8]) -> Result<()> {
    let (w, h) = if let Some(mut chunks) = data.strip_prefix(b"\x89PNG\r\n\x1a\n") {
        let u32_at = |buf: &[u8]| -> Result<u32> {
            Ok(u32::from_be_bytes(
                buf.get(..4).context("Short PNG")?.try_into()?,
            ))
        };
        ensure!(
            chunks.get(4..8) == Some(b"IHDR") && u32_at(chunks)? == 13,
            "Invalid PNG"
        );
        let size = (u32_at(&chunks[8..])?, u32_at(&chunks[12..])?);
        loop {
            let len = u32_at(chunks)? as usize;
            let tag = chunks.get(4..8).context("Missing chunk")?;
            ensure!(tag != b"acTL", "Animated image");
            chunks = chunks
                .get(12..)
                .and_then(|c| c.get(len..))
                .context("Invalid chunk length")?;
            if tag == b"IEND" {
                break;
            }
        }
        size
    } else {
        let mut parts = data.strip_prefix(b"\xff\xd8").context("Not JPEG")?;
        loop {
            ensure!(parts.starts_with(&[255]), "Missing marker");
            while let Some(rest) = parts.strip_prefix(&[255]) {
                parts = rest;
            }
            let (&marker, tail) = parts.split_first().context("Short JPEG")?;
            let len = u16::from_be_bytes(tail.get(..2).context("Short JPEG")?.try_into()?) as usize;
            ensure!(len >= 2 && len <= tail.len(), "Invalid segment");
            match marker {
                0xc0..=0xc3 | 0xc5..=0xc7 | 0xc9..=0xcb | 0xcd..=0xcf if len >= 8 => {
                    break (
                        u16::from_be_bytes([tail[5], tail[6]]) as u32,
                        u16::from_be_bytes([tail[3], tail[4]]) as u32,
                    );
                }
                0xda | 0xd9 => bail!("Missing frame"),
                _ => parts = &tail[len..],
            }
        }
    };
    ensure!(
        w > 0 && h > 0 && u64::from(w) * u64::from(h) <= 20_000_000,
        "Unsupported image size"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn words_keep_line_breaks_and_lowest_confidence() -> Result<()> {
        let tsv = "header\n5\t1\t1\t1\t1\t1\t0\t0\t0\t0\t98\tUSD\n5\t1\t1\t1\t1\t2\t0\t0\t0\t0\t63.7\t-1.50\n5\t1\t1\t1\t2\t1\t0\t0\t0\t0\t91\tCash";
        let rows = ocr_lines(tsv)?;
        assert_eq!(rows[0], json!({"text":"USD -1.50","min_confidence":63.7}));
        assert_eq!(rows[1]["text"], "Cash");
        assert!(ocr_lines("header").is_err());
        Ok(())
    }
    #[test]
    fn image_dimensions_fail_closed() {
        let mut frame = vec![255, 216, 255, 192, 0, 8, 8, 0, 10, 0, 20, 1];
        assert!(check_image(&frame).is_ok());
        frame[7..11].fill(255);
        assert!(check_image(&frame).is_err());
        for n in 0..frame.len() {
            assert!(check_image(&frame[..n]).is_err())
        }
        assert!(check_image(b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").is_err());
    }
}
