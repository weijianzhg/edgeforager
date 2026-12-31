"""Bounded readers for the disposable document sandbox. No host paths or URLs."""
import argparse
import csv
import hashlib
import io
import json
from pathlib import Path
import resource
import subprocess
import sys
import tempfile
import zipfile

ROOT = Path(__file__).resolve().parent
MAX_TEXT = 16000


def run(*argv, timeout=24):
    result = subprocess.run(argv, check=True, stdin=subprocess.DEVNULL,
                            stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                            timeout=timeout, env={"PATH": "/usr/bin:/bin", "OMP_THREAD_LIMIT": "1"})
    return result.stdout.decode("utf-8", errors="replace")


def ocr(path):
    from PIL import Image
    with Image.open(path, formats=["PNG", "JPEG"]) as image:
        if image.width * image.height > 20_000_000 or getattr(image, "n_frames", 1) != 1:
            raise ValueError("unsupported image size")
        image.verify()
    data = run("tesseract", str(path), "stdout", "-l", "eng", "--psm", "6", "tsv")
    lines = {}
    for word in csv.DictReader(io.StringIO(data), delimiter="\t", quoting=csv.QUOTE_NONE):
        if word["level"] == "5" and word["text"]:
            key = tuple(word[k] for k in ("block_num", "par_num", "line_num"))
            line = lines.setdefault(key, {"text": "", "min_confidence": 100})
            line["text"] = (line["text"] + " " + word["text"]).strip()
            line["min_confidence"] = min(line["min_confidence"], float(word["conf"]))
    if not lines:
        raise ValueError("no reliable text")
    return list(lines.values())


def pdf(path, args):
    page = str(args.page)
    with tempfile.TemporaryDirectory() as temp:
        base = Path(temp) / "page"
        # Never execute JavaScript, open embedded attachments or retrieve links.
        if not args.ocr:
            run("pdftotext", "-layout", "-f", page, "-l", page, str(path), str(base))
            text = base.read_text(encoding="utf-8")
            if text.strip():
                return "pdf_text", text.splitlines()
        run("pdftoppm", "-png", "-singlefile", "-scale-to", "2200", "-f", page, "-l", page,
            str(path), str(base))
        return "ocr", ocr(base.with_suffix(".png"))


def workbook(path, args, result):
    from openpyxl import load_workbook
    with zipfile.ZipFile(path) as archive:
        entries = archive.infolist()
        if len(entries) > 2000 or sum(i.file_size for i in entries) > 64 * 1024**2:
            raise ValueError("workbook too large")
        if any(i.flag_bits & 1 or i.filename.lower().endswith("vbaproject.bin") for i in entries):
            raise ValueError("encrypted or macro workbook")
    book = load_workbook(path, read_only=True, data_only=False, keep_links=False)
    try:
        result["sheets"] = book.sheetnames[:64]
        sheet = book[args.sheet] if args.sheet else book.worksheets[0]
        result.update(sheet=sheet.title, visibility=sheet.sheet_state, formulas="literal, unevaluated")
        if sheet.max_column and sheet.max_column > 256:
            raise ValueError("too many columns")
        # An explicit bound also handles missing or misleading sheet dimensions.
        for row in sheet.iter_rows(max_col=257, values_only=True):
            cells = list(row)
            if cells[-1] is not None:
                raise ValueError("too many columns")
            while cells and cells[-1] is None:
                cells.pop()
            yield cells
    finally:
        book.close()


def read(file, args):
    path = ROOT / file["file"]
    if path.parent != ROOT or hashlib.sha256(path.read_bytes()).hexdigest() != file["sha256"]:
        raise ValueError("source changed")
    result = {"source": file["file"], "start": args.start, "rows": [], "more": False}
    ext = path.suffix
    if ext == ".xlsx":
        rows = workbook(path, args, result)
    elif ext == ".pdf":
        result["page"] = args.page
        result["method"], rows = pdf(path, args)
    elif ext in (".png", ".jpg", ".jpeg"):
        result["method"], rows = "ocr", ocr(path)
    else:
        text = path.read_text(encoding="utf-8-sig")
        if ext in (".csv", ".tsv"):
            rows = csv.reader(io.StringIO(text), delimiter="," if ext == ".csv" else "\t", strict=True)
        elif ext == ".json":
            rows = json.dumps(json.loads(text), indent=2, ensure_ascii=False).splitlines()
        else:
            rows = text.splitlines()
    if result.get("method") == "ocr":
        result["warning"] = "Approximate OCR. Verify signs, decimal places and totals independently."
    size = 0
    for n, row in enumerate(rows, 1):
        if n < args.start:
            continue
        length = len(json.dumps(row, default=str))
        if len(result["rows"]) >= args.limit or size + length > MAX_TEXT:
            if not result["rows"]:
                raise ValueError("oversize first row")
            result["more"] = True
            break
        result["rows"].append(row)
        size += length
    return result


def main():
    for kind, limit in [(resource.RLIMIT_AS, 768 * 1024**2), (resource.RLIMIT_CPU, 25),
                        (resource.RLIMIT_FSIZE, 32 * 1024**2)]:
        hard = resource.getrlimit(kind)[1]
        resource.setrlimit(kind, (limit if hard < 0 else min(limit, hard), hard))
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=["list", "read"])
    parser.add_argument("index", type=int, nargs="?")
    parser.add_argument("--start", type=int, default=1)
    parser.add_argument("--limit", type=int, default=50)
    parser.add_argument("--page", type=int, default=1)
    parser.add_argument("--sheet")
    parser.add_argument("--ocr", action="store_true")
    args = parser.parse_args()
    files = json.loads((ROOT / "sources.json").read_text())
    if args.action == "list":
        return [{"index": n, "name": f["name"], "file": f["file"], "bytes": f["bytes"]}
                for n, f in enumerate(files, 1)]
    if not (args.index and 1 <= args.index <= len(files) and 1 <= args.start <= 1000000
            and 1 <= args.limit <= 200 and 1 <= args.page <= 2000):
        parser.error("Check index, page (1–2000), start or limit (1–200)")
    return read(files[args.index - 1], args)


if __name__ == "__main__":
    try:
        print(json.dumps(main(), default=str, ensure_ascii=False, allow_nan=False))
    except Exception:
        sys.exit("Document read failed. Check the format, page, sheet and resource limits. Report missing evidence.")
