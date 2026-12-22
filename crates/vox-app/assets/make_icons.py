#!/usr/bin/env python3
"""icon.svg から icon.ico と icon.png を作り直す (Python 3 の標準ライブラリだけを使う)。

使い方 (リポジトリのどこからでもよい):

    python crates/vox-app/assets/make_icons.py

resvg の CLI が PATH にあること (`cargo install resvg --version 0.51.0`)。 詳しくは README.md を読む。
"""

import shutil
import struct
import subprocess
import sys
import tempfile
from pathlib import Path

# ICO に入れる大きさ。 どれも正方形
SIZES = (16, 20, 24, 32, 40, 48, 64, 256)

ASSETS_DIR = Path(__file__).resolve().parent
SVG_PATH = ASSETS_DIR / "icon.svg"
ICO_PATH = ASSETS_DIR / "icon.ico"
PNG_PATH = ASSETS_DIR / "icon.png"


def render(resvg: str, size: int, out_path: Path) -> bytes:
    """SVG から size x size の PNG を直接描く (縮めたり広げたりしない)。"""
    subprocess.run(
        [resvg, "-w", str(size), "-h", str(size), str(SVG_PATH), str(out_path)],
        check=True,
    )
    return out_path.read_bytes()


def build_ico(pictures: list[tuple[int, bytes]]) -> bytes:
    """PNG の絵を、そのまま ICO にまとめる。 256 は、見出しの幅と高さで 0 と書く。"""
    count = len(pictures)
    header = struct.pack("<HHH", 0, 1, count)
    entries = b""
    body = b""
    offset = 6 + 16 * count
    for size, png in pictures:
        dimension = 0 if size == 256 else size
        entries += struct.pack(
            "<BBBBHHII", dimension, dimension, 0, 0, 1, 32, len(png), offset + len(body)
        )
        body += png
    return header + entries + body


def main() -> int:
    resvg = shutil.which("resvg")
    if resvg is None:
        print("resvg was not found on PATH. Install it with `cargo install resvg --version 0.51.0`.", file=sys.stderr)
        return 1
    with tempfile.TemporaryDirectory() as temp_dir:
        pictures = [
            (size, render(resvg, size, Path(temp_dir) / f"icon-{size}.png"))
            for size in SIZES
        ]
    ICO_PATH.write_bytes(build_ico(pictures))
    # icon.png は 256 の絵をそのまま写す
    PNG_PATH.write_bytes(dict(pictures)[256])
    print(f"wrote {ICO_PATH.name} ({len(SIZES)} sizes) and {PNG_PATH.name}")
    return 0


if __name__ == "__main__":
    sys.exit(main())
