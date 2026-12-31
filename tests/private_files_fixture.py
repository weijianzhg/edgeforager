"""Make synthetic inputs only. Requires Pillow, DejaVu Sans and openpyxl."""
from datetime import datetime
from pathlib import Path
import sys
from PIL import Image, ImageDraw, ImageFont
from openpyxl import Workbook

root = Path(sys.argv[1])
root.mkdir(mode=0o700, exist_ok=True)
(root / "a.csv").write_text("symbol;quantity;balance\nSYNTHETIC;43;\"78,342.00\"\n", encoding="utf-8")
book = Workbook()
book.active.title = "Balances"
book.active.append(["Cash", 413, "=1+2"])
hidden = book.create_sheet("History")
hidden.sheet_state = "hidden"
hidden["B3"] = datetime(2026, 12, 30, 9, 15)
hidden["C3"] = -17.25
book.save(root / "b.xlsx")
image = Image.new("RGB", (1070, 170), "white")
ImageDraw.Draw(image).text((48, 25), "BALANCE 78342", font=ImageFont.truetype("DejaVuSans.ttf", 86), fill="black")
image.save(root / "c.png")
image.save(root / "d.pdf", resolution=120)
image.save(root / "e.jpg")
# Deliberately unfamiliar text layout. The researcher can write a parser
# without teaching the host a new document schema.
(root / "f.txt").write_text("desk~lots|SAMPLE^17\n", encoding="utf-8")
