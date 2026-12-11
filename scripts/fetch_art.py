#!/usr/bin/env python3
"""
Autonomous CC0 Museum Artwork Curator for DrieIce.

Queries public-domain museum APIs (Art Institute of Chicago, Wikimedia Commons
Met/NGA CC0 archives, and Met Museum API fallback), validates that every plate
is a genuine high-contrast monochrome print/engraving (>= 600px, low color
saturation), optimizes dimensions via macOS `sips`, and writes provenance
metadata to `public/assets/art/manifest.json`.
"""

from __future__ import annotations

import json
import os
import struct
import subprocess
import sys
import tempfile
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path
from typing import Any

USER_AGENT = "DrieIceBrowserArtCurator/0.1 (local desktop browser CC0 archive)"
HEADERS = {"User-Agent": USER_AGENT, "Accept": "application/json"}

REPO_ROOT = Path(__file__).resolve().parent.parent
ART_DIR = REPO_ROOT / "public" / "assets" / "art"
MANIFEST_PATH = ART_DIR / "manifest.json"


# Curated museum plate specs: each slot lists primary + fallback CC0 museum API sources.
PLATE_SPECS: list[dict[str, Any]] = [
    {
        "slot": "hero",
        "filename": "hero-engraving.jpg",
        "max_dim": 1080,
        "min_dim": 720,
        "quality": 70,
        "sources": [
            {
                "provider": "wikimedia",
                "file_title": "File:Melencolia I MET DP815742.jpg",
                "thumb_width": 1200,
                "fallback_meta": {
                    "title": "Melencolia I",
                    "artist": "Albrecht Dürer",
                    "date": "1514",
                    "institution": "The Metropolitan Museum of Art",
                    "object_id": "MET DP815742",
                    "medium": "Engraving on laid paper",
                },
            },
            {
                "provider": "wikimedia",
                "file_title": "File:Albrecht Dürer, Melencolia I, 1514, NGA 6640.jpg",
                "thumb_width": 1200,
                "fallback_meta": {
                    "title": "Melencolia I",
                    "artist": "Albrecht Dürer",
                    "date": "1514",
                    "institution": "National Gallery of Art",
                    "object_id": "NGA 6640",
                    "medium": "Engraving on laid paper",
                },
            },
            {
                "provider": "artic",
                "artwork_id": 28260,
                "iiif_width": 843,
            },
        ],
    },
    {
        "slot": "arch",
        "filename": "arch-plate.jpg",
        "max_dim": 840,
        "min_dim": 620,
        "quality": 70,
        "sources": [
            {
                "provider": "wikimedia",
                "file_title": "File:The Pier with a Lamp, from Carceri d'invenzione (Imaginary Prisons) MET DP828181.jpg",
                "thumb_width": 1000,
                "fallback_meta": {
                    "title": "The Pier with a Lamp, Plate XV from Carceri d'Invenzione",
                    "artist": "Giovanni Battista Piranesi",
                    "date": "1761",
                    "institution": "The Metropolitan Museum of Art",
                    "object_id": "MET DP828181",
                    "medium": "Etching and engraving on laid paper",
                },
            },
            {
                "provider": "artic",
                "artwork_id": 7380,
                "iiif_width": 843,
            },
        ],
    },
    {
        "slot": "systems",
        "filename": "systems-plate.jpg",
        "max_dim": 840,
        "min_dim": 620,
        "quality": 70,
        "sources": [
            {
                "provider": "wikimedia",
                "file_title": "File:Perspectiva Corporum Regularium MET DP239933, rhombic triacontahedron.jpg",
                "thumb_width": 1000,
                "fallback_meta": {
                    "title": "Perspectiva Corporum Regularium (Rhombic Triacontahedron)",
                    "artist": "Wenzel Jamnitzer (etched by Jost Amman)",
                    "date": "1568",
                    "institution": "The Metropolitan Museum of Art",
                    "object_id": "MET DP239933",
                    "medium": "Copperplate engraving on laid paper",
                },
            },
            {
                "provider": "wikimedia",
                "file_title": "File:Perspectiva Corporum Regularium MET MM22929.jpg",
                "thumb_width": 1000,
                "fallback_meta": {
                    "title": "Perspectiva Corporum Regularium (Polyhedra Plate)",
                    "artist": "Wenzel Jamnitzer (etched by Jost Amman)",
                    "date": "1568",
                    "institution": "The Metropolitan Museum of Art",
                    "object_id": "MET MM22929",
                    "medium": "Copperplate engraving on laid paper",
                },
            },
            {
                "provider": "artic",
                "artwork_id": 51094,  # Jacques de Gheyn II — The Anatomical Lesson of Professor Pauw (1615)
                "iiif_width": 843,
            },
        ],
    },
    {
        "slot": "astro",
        "filename": "astro-plate.jpg",
        "max_dim": 840,
        "min_dim": 620,
        "quality": 70,
        "sources": [
            {
                "provider": "wikimedia",
                "file_title": "File:The Celestial Map- Northern Hemisphere MET DP102235.jpg",
                "thumb_width": 1000,
                "fallback_meta": {
                    "title": "The Celestial Map: Northern Hemisphere",
                    "artist": "Albrecht Dürer",
                    "date": "1515",
                    "institution": "The Metropolitan Museum of Art",
                    "object_id": "MET DP102235",
                    "medium": "Woodcut on laid paper",
                },
            },
            {
                "provider": "wikimedia",
                "file_title": "File:Albrecht Dürer, The Northern Celestial Hemisphere, 1515, NGA 43181.jpg",
                "thumb_width": 1000,
                "fallback_meta": {
                    "title": "The Northern Celestial Hemisphere",
                    "artist": "Albrecht Dürer",
                    "date": "1515",
                    "institution": "National Gallery of Art",
                    "object_id": "NGA 43181",
                    "medium": "Woodcut on laid paper",
                },
            },
            {
                "provider": "artic",
                "artwork_id": 80192,  # Eloy Bonnejonne — Astronomy
                "iiif_width": 843,
            },
        ],
    },
]


def http_get_json(url: str) -> dict[str, Any]:
    req = urllib.request.Request(url, headers=HEADERS)
    with urllib.request.urlopen(req, timeout=25) as resp:
        return json.loads(resp.read().decode("utf-8"))


def http_download(url: str, dest: Path) -> None:
    req = urllib.request.Request(url, headers={"User-Agent": USER_AGENT})
    with urllib.request.urlopen(req, timeout=30) as resp:
        data = resp.read()
    if len(data) < 4096:
        raise ValueError(f"Downloaded payload too small ({len(data)} bytes) from {url}")
    dest.write_bytes(data)


def resolve_artic(source: dict[str, Any]) -> tuple[str, dict[str, str]]:
    artwork_id = source["artwork_id"]
    fields = "id,title,artist_title,date_display,medium_display,is_public_domain,image_id"
    api_url = f"https://api.artic.edu/api/v1/artworks/{artwork_id}?fields={fields}"
    payload = http_get_json(api_url)
    item = payload.get("data") or {}
    if not item.get("is_public_domain"):
        raise ValueError(f"AIC artwork {artwork_id} is not marked public domain")
    image_id = item.get("image_id")
    if not image_id:
        raise ValueError(f"AIC artwork {artwork_id} has no image_id")
    iiif_base = (payload.get("config") or {}).get("iiif_url", "https://www.artic.edu/iiif/2")
    width = source.get("iiif_width", 843)
    image_url = f"{iiif_base}/{image_id}/full/{width},/0/default.jpg"
    meta = {
        "title": str(item.get("title") or "Untitled Print"),
        "artist": str(item.get("artist_title") or "Unknown Artist"),
        "date": str(item.get("date_display") or "n.d."),
        "institution": "Art Institute of Chicago",
        "object_id": f"AIC-{artwork_id}",
        "license": "CC0 1.0 Public Domain",
        "medium": str(item.get("medium_display") or "Intaglio print"),
    }
    return image_url, meta


def resolve_wikimedia(source: dict[str, Any]) -> tuple[str, dict[str, str]]:
    title = source["file_title"]
    thumb_width = source.get("thumb_width", 1000)
    params = urllib.parse.urlencode(
        {
            "action": "query",
            "titles": title,
            "prop": "imageinfo",
            "iiprop": "url|size|mime|extmetadata",
            "iiurlwidth": str(thumb_width),
            "format": "json",
        }
    )
    api_url = f"https://commons.wikimedia.org/w/api.php?{params}"
    payload = http_get_json(api_url)
    pages = (payload.get("query") or {}).get("pages") or {}
    page = next(iter(pages.values()), None)
    if not page or "imageinfo" not in page:
        raise ValueError(f"Wikimedia file not found: {title}")
    info = page["imageinfo"][0]
    ext = info.get("extmetadata") or {}
    license_short = (ext.get("LicenseShortName") or {}).get("value", "")
    if not any(tok in license_short.lower() for tok in ("cc0", "public domain")):
        raise ValueError(f"Wikimedia license '{license_short}' is not CC0 / Public Domain for {title}")

    image_url = info.get("thumburl") or info.get("url")
    if not image_url:
        raise ValueError(f"No download URL returned for {title}")

    fb = source["fallback_meta"]
    meta = {
        "title": fb["title"],
        "artist": fb["artist"],
        "date": fb["date"],
        "institution": fb["institution"],
        "object_id": fb["object_id"],
        "license": "CC0 1.0 Public Domain" if "cc0" in license_short.lower() else "Public Domain",
        "medium": fb["medium"],
    }
    return image_url, meta


def sips_dimensions(path: Path) -> tuple[int, int]:
    out = subprocess.check_output(
        ["sips", "-g", "pixelWidth", "-g", "pixelHeight", str(path)],
        text=True,
        stderr=subprocess.STDOUT,
    )
    width = height = 0
    for line in out.splitlines():
        if "pixelWidth:" in line:
            width = int(line.split(":", 1)[1].strip())
        elif "pixelHeight:" in line:
            height = int(line.split(":", 1)[1].strip())
    if width <= 0 or height <= 0:
        raise ValueError(f"Could not read dimensions via sips for {path}")
    return width, height


def validate_monochrome_print(path: Path) -> tuple[float, float]:
    """
    Validate image format via `file` and inspect mean HSV saturation + luminance
    dynamic range using a 96px BMP sample generated via `sips` (zero pip deps).
    """
    file_desc = subprocess.check_output(["file", "-b", str(path)], text=True).strip()
    if not any(tok in file_desc for tok in ("JPEG", "PNG")):
        raise ValueError(f"Invalid image file type: {file_desc}")

    with tempfile.TemporaryDirectory() as tmp:
        bmp_path = Path(tmp) / "sample.bmp"
        subprocess.run(
            ["sips", "-Z", "96", "-s", "format", "bmp", str(path), "--out", str(bmp_path)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        raw = bmp_path.read_bytes()
        if raw[:2] != b"BM":
            raise ValueError("Failed to decode BMP sample for saturation check")
        pixel_offset = struct.unpack_from("<I", raw, 10)[0]
        width, height = struct.unpack_from("<ii", raw, 18)
        bpp = struct.unpack_from("<H", raw, 28)[0]
        abs_h = abs(height)
        bytes_per_px = bpp // 8
        row_stride = ((width * bpp + 31) // 32) * 4

        sat_sum = 0.0
        lums: list[float] = []
        count = 0
        for y in range(abs_h):
            row_start = pixel_offset + y * row_stride
            for x in range(width):
                idx = row_start + x * bytes_per_px
                if idx + 3 > len(raw):
                    continue
                b, g, r = raw[idx], raw[idx + 1], raw[idx + 2]
                mx = max(r, g, b)
                mn = min(r, g, b)
                sat = 0.0 if mx == 0 else (mx - mn) / mx
                lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0
                sat_sum += sat
                lums.append(lum)
                count += 1

        if count == 0:
            raise ValueError("Empty BMP sample")
        mean_sat = sat_sum / count
        lums.sort()
        p05 = lums[int(0.05 * len(lums))]
        p95 = lums[int(0.95 * len(lums))]
        contrast_span = p95 - p05

        if mean_sat > 0.28:
            raise ValueError(f"Image saturation too high ({mean_sat:.3f}); looks like a color photo")
        if contrast_span < 0.25:
            raise ValueError(f"Image contrast too flat ({contrast_span:.3f})")
        return mean_sat, contrast_span


def optimize_jpeg(src: Path, dest: Path, max_dim: int, min_dim: int, quality: int) -> tuple[int, int]:
    w, h = sips_dimensions(src)
    if max(w, h) < 600:
        raise ValueError(f"Source image too small ({w}x{h} < 600px)")

    # Compute target max dimension while ensuring min(w, h) stays >= min_dim when possible.
    scale = max_dim / max(w, h)
    if min(w, h) * scale < min_dim and min(w, h) >= min_dim:
        target_max = int(round(max(w, h) * (min_dim / min(w, h))))
    else:
        target_max = min(max_dim, max(w, h))

    cmd = [
        "sips",
        "-Z",
        str(target_max),
        "-s",
        "format",
        "jpeg",
        "-s",
        "formatOptions",
        str(quality),
    ]
    gray_profile = Path("/System/Library/ColorSync/Profiles/Generic Gray Gamma 2.2 Profile.icc")
    if gray_profile.exists():
        cmd.extend(["-m", str(gray_profile)])
    cmd.extend([str(src), "--out", str(dest)])

    subprocess.run(
        cmd,
        check=True,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
    )
    out_w, out_h = sips_dimensions(dest)
    if min(out_w, out_h) < 600:
        raise ValueError(f"Optimized image smaller than 600px ({out_w}x{out_h})")
    return out_w, out_h


def fetch_plate(spec: dict[str, Any]) -> dict[str, Any]:
    slot = spec["slot"]
    dest = ART_DIR / spec["filename"]
    last_err: Exception | None = None

    for source in spec["sources"]:
        provider = source["provider"]
        try:
            if provider == "artic":
                image_url, meta = resolve_artic(source)
            elif provider == "wikimedia":
                image_url, meta = resolve_wikimedia(source)
            else:
                raise ValueError(f"Unknown provider: {provider}")

            with tempfile.TemporaryDirectory() as tmp:
                raw_path = Path(tmp) / "raw.img"
                http_download(image_url, raw_path)
                mean_sat, contrast = validate_monochrome_print(raw_path)
                w, h = optimize_jpeg(
                    raw_path,
                    dest,
                    max_dim=spec["max_dim"],
                    min_dim=spec["min_dim"],
                    quality=spec["quality"],
                )
            size_kb = dest.stat().st_size / 1024.0
            print(
                f"[OK] {slot:7s} -> {spec['filename']:18s} | {w}x{h} | {size_kb:6.1f} KB | "
                f"sat={mean_sat:.3f} contrast={contrast:.2f} | {meta['artist']} — {meta['title']} ({meta['institution']})"
            )
            return {
                "filename": spec["filename"],
                "title": meta["title"],
                "artist": meta["artist"],
                "date": meta["date"],
                "institution": meta["institution"],
                "object_id": meta["object_id"],
                "license": meta["license"],
                "medium": meta["medium"],
                "width": w,
                "height": h,
            }
        except Exception as exc:
            last_err = exc
            print(f"[WARN] {slot} source ({provider}) failed: {exc}", file=sys.stderr)

    raise RuntimeError(f"All sources failed for plate '{slot}': {last_err}")


def main() -> int:
    ART_DIR.mkdir(parents=True, exist_ok=True)
    manifest: dict[str, Any] = {}
    for spec in PLATE_SPECS:
        manifest[spec["slot"]] = fetch_plate(spec)

    MANIFEST_PATH.write_text(json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    print(f"\nWrote museum provenance manifest -> {MANIFEST_PATH}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
