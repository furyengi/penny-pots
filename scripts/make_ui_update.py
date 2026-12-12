#!/usr/bin/env python3
"""Pack the screens (app/ui) into ui.json, the file the app downloads to update
its screens without a new APK.

Usage: make_ui_update.py VERSION > ui.json
VERSION is when the screens last changed, in unix seconds; the APK build uses
the same number for its built-in screens, so the app only takes newer ones.
"""
import json
import pathlib
import re
import sys

root = pathlib.Path(__file__).resolve().parent.parent
version = int(sys.argv[1])
lib = (root / "crates/core/src/lib.rs").read_text()
api = int(re.search(r"pub const API_VERSION: u32 = (\d+);", lib).group(1))
files = {n: (root / "app/ui" / n).read_text() for n in ("index.html", "app.js", "style.css")}
json.dump({"version": version, "api": api, "files": files}, sys.stdout, ensure_ascii=False)
