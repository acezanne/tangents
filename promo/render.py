#!/usr/bin/env python3
"""Renders the compositions listed in assets.js to pictures, at twice their size, with headless Chrome.

    python3 promo/render.py            all of them
    python3 promo/render.py tile hero  those whose name contains one of the words

Needs Chrome (CHROME names another binary) and a network connection for the font. A .jpg is made from
the .png with macOS' sips.
"""
import json, os, subprocess, sys, tempfile
from pathlib import Path

PROMO = Path(__file__).resolve().parent
ROOT = PROMO.parent
CHROME = os.environ.get("CHROME", "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
JPG_QUALITY = "82"


def render(asset, tmp):
    out = ROOT / asset["out"]
    out.parent.mkdir(parents=True, exist_ok=True)
    png = Path(tmp) / "shot.png"
    png.unlink(missing_ok=True)
    page, _, query = asset["page"].partition("?")
    url = (PROMO / page).as_uri() + ("?" + query if query else "")
    w, h = asset["size"]
    subprocess.run(
        [CHROME, "--headless=new", "--disable-gpu", "--no-first-run", "--hide-scrollbars",
         f"--user-data-dir={tmp}/profile", "--force-device-scale-factor=2", f"--window-size={w},{h}",
         "--default-background-color=00000000", "--virtual-time-budget=8000", f"--screenshot={png}", url],
        check=True, capture_output=True, timeout=90)
    if out.suffix == ".jpg":
        subprocess.run(["sips", "-s", "format", "jpeg", "-s", "formatOptions", JPG_QUALITY, str(png), "--out", str(out)],
                       check=True, capture_output=True)
    else:
        out.write_bytes(png.read_bytes())
    print(f"{asset['out']}  {w * 2}x{h * 2}  {out.stat().st_size // 1024} KB")


def main():
    text = (PROMO / "assets.js").read_text()
    assets = json.loads(text[text.index("{"):text.rindex("}") + 1])["assets"]
    words = sys.argv[1:]
    chosen = [a for a in assets if not words or any(w in a["name"] for w in words)]
    if not chosen:
        sys.exit("no asset by that name: " + ", ".join(a["name"] for a in assets))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as tmp:
        for asset in chosen:
            render(asset, tmp)


if __name__ == "__main__":
    main()
