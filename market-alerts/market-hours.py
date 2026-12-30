"""Refresh UTC five-minute session boundaries with uv run market-alerts/market-hours.py."""
# /// script
# dependencies = ["pandas-market-calendars==5.7.3"]
# ///
import json
from pathlib import Path
import pandas_market_calendars as calendars

windows = {}
for name in ("NYSE", "CMEGlobex_Grains", "CMEGlobex_EnergyAndMetals"):
    calendar = calendars.get_calendar(name)
    schedule = calendar.schedule("2026-01-01", "2029-01-05")
    # Include the grain morning pause. A late holiday open can follow the pause.
    pairs = []
    for _, row in schedule.iterrows():
        begin, end = row.market_open, row.market_close
        if "break_start" in row and begin < row.break_start < row.break_end < end:
            pairs.extend([begin, row.break_start, row.break_end, end])
        else:
            pairs.extend([begin, end])
    windows[name] = [int(t.timestamp() / 300) for t in pairs]
    assert windows[name] == sorted(windows[name])
dest = Path(__file__).with_name("sessions.json")
dest.write_text(json.dumps(windows, separators=(",", ":"))+"\n")
