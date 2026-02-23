#!/usr/bin/env python3

"""Launch mpv at the current EXP TV programme.

This script uses ONLY the generated XMLTV (programme start/stop + programme url)
to select the currently-airing programme and compute the playback offset.

Examples:
  python3 contrib/mpv-now.py
  python3 contrib/mpv-now.py http://127.0.0.1:3000/xmltv.xml
  python3 contrib/mpv-now.py /path/to/xmltv.xml

Nix (no global installs):
  nix shell nixpkgs#python3 nixpkgs#mpv -c python3 contrib/mpv-now.py
"""

from __future__ import annotations

import argparse
import os
import shlex
import sys
import urllib.request
import xml.etree.ElementTree as ET
from datetime import datetime, timezone


DEFAULT_SOURCE = "http://127.0.0.1:3000/xmltv.xml"
XMLTV_TIME_FMT = "%Y%m%d%H%M%S %z"


def _load_source(source: str) -> bytes:
    if "://" in source:
        with urllib.request.urlopen(source) as r:
            return r.read()

    with open(source, "rb") as f:
        return f.read()


def _parse_xmltv_dt(s: str) -> datetime:
    s = s.strip()
    try:
        return datetime.strptime(s, XMLTV_TIME_FMT)
    except ValueError:
        # Fallback: no timezone specified -> assume UTC.
        dt = datetime.strptime(s, "%Y%m%d%H%M%S")
        return dt.replace(tzinfo=timezone.utc)


def _parse_at(value: str) -> datetime:
    v = value.strip()

    # Accept "Z".
    if v.endswith("Z"):
        v = v[:-1] + "+00:00"

    # RFC3339 / ISO8601.
    try:
        dt = datetime.fromisoformat(v)
        if dt.tzinfo is None:
            return dt.replace(tzinfo=timezone.utc)
        return dt
    except ValueError:
        pass

    # XMLTV format.
    return _parse_xmltv_dt(v)


def _programme_url(p: ET.Element) -> str | None:
    urls = p.findall("url")
    for u in urls:
        if u.attrib.get("system") == "exptv-content2":
            text = (u.text or "").strip()
            if text:
                return text
    for u in urls:
        text = (u.text or "").strip()
        if text:
            return text
    return None


def _programme_title(p: ET.Element) -> str:
    for t in p.findall("title"):
        text = (t.text or "").strip()
        if text:
            return text
    return "(no title)"


def _pick_current_programme(root: ET.Element, now: datetime, channel_id: str) -> ET.Element | None:
    best: ET.Element | None = None
    best_start: datetime | None = None

    for p in root.findall("programme"):
        if p.attrib.get("channel") != channel_id:
            continue

        start_s = p.attrib.get("start")
        stop_s = p.attrib.get("stop")
        if not start_s or not stop_s:
            continue

        try:
            start = _parse_xmltv_dt(start_s).astimezone(timezone.utc)
            stop = _parse_xmltv_dt(stop_s).astimezone(timezone.utc)
        except Exception:
            continue

        if start <= now < stop:
            if best_start is None or start > best_start:
                best = p
                best_start = start

    return best


def main() -> int:
    ap = argparse.ArgumentParser(description="Launch mpv for the current programme using XMLTV")
    ap.add_argument(
        "source",
        nargs="?",
        default=DEFAULT_SOURCE,
        help=f"XMLTV URL or file path (default: {DEFAULT_SOURCE})",
    )
    ap.add_argument("--channel", default="exptv", help="XMLTV channel id (default: exptv)")
    ap.add_argument(
        "--at",
        default=None,
        help="Override current time (RFC3339 like 2026-02-23T00:35:00Z, or XMLTV time)",
    )
    ap.add_argument("--dry-run", action="store_true", help="Print mpv command instead of exec")
    args = ap.parse_args()

    now = datetime.now(timezone.utc)
    if args.at:
        now = _parse_at(args.at).astimezone(timezone.utc)

    data = _load_source(args.source)
    root = ET.fromstring(data)

    p = _pick_current_programme(root, now, args.channel)
    if p is None:
        print(
            f"No programme found for channel={args.channel!r} at {now.isoformat()}",
            file=sys.stderr,
        )
        return 2

    start = _parse_xmltv_dt(p.attrib["start"]).astimezone(timezone.utc)
    stop = _parse_xmltv_dt(p.attrib["stop"]).astimezone(timezone.utc)
    title = _programme_title(p)
    url = _programme_url(p)
    if not url:
        print("Current programme has no <url>", file=sys.stderr)
        return 2

    offset_s = (now - start).total_seconds()
    if offset_s < 0:
        offset_s = 0
    offset_s = int(offset_s)

    mpv_args = [
        "mpv",
        f"--force-media-title=EXP TV - {title}",
        f"--start={offset_s}",
        url,
    ]

    if args.dry_run:
        print(" ".join(shlex.quote(a) for a in mpv_args))
        print(f"# now={now.isoformat()}")
        print(f"# start={start.isoformat()} stop={stop.isoformat()} offset_s={offset_s}")
        return 0

    os.execvp(mpv_args[0], mpv_args)
    raise RuntimeError("execvp returned")


if __name__ == "__main__":
    raise SystemExit(main())
