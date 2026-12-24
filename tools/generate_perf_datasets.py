#!/usr/bin/env python3
"""Generate deterministic local datasets for Fcompare's CLI performance baseline.

The datasets are written under target/perf-baseline/datasets by default (already
git-ignored) and are intentionally regenerated from fixed algorithms/seeds so a
later optimization run can be compared against the same workload.
"""
from __future__ import annotations

import argparse
import json
import random
import shutil
import zipfile
from pathlib import Path

TEXT_SMALL_BYTES = 64 * 1024
TEXT_LARGE_BYTES = 8 * 1024 * 1024
TEXT_HUGE_BYTES = 64 * 1024 * 1024
BINARY_BYTES = 16 * 1024 * 1024
ARCHIVE_PART_BYTES = 24 * 1024
ARCHIVE_PARTS = 2048
ARCHIVE_MODIFIED_PARTS = {0, 500, 1000, 1500}


def tree_bytes(path: Path) -> int:
    return sum(p.stat().st_size for p in path.rglob("*") if p.is_file())


def reset_dir(path: Path) -> None:
    if path.exists():
        shutil.rmtree(path)
    path.mkdir(parents=True)


def write_text_pair(root: Path, name: str, target_bytes: int, change_every: int) -> dict:
    out = root / name
    reset_dir(out)
    left = bytearray()
    right = bytearray()
    index = 0
    changed = 0
    while len(left) < target_bytes:
        line = (
            f"{index:08d} | deterministic perf payload for fcompare text baseline "
            f"alpha bravo charlie delta echo foxtrot golf hotel india juliet sample {index % 997:03d}\n"
        ).encode("ascii")
        left.extend(line)
        if index > 0 and index % change_every == 0:
            right.extend(line.replace(b"alpha", b"ALPHA", 1))
            changed += 1
        else:
            right.extend(line)
        index += 1
    left_path = out / "left.txt"
    right_path = out / "right.txt"
    left_path.write_bytes(left)
    right_path.write_bytes(right)
    return {
        "id": name.replace("-", "_"),
        "description": f"text: {len(left) / (1024 * 1024):.2f} MiB each side, {index} lines, {changed} changed lines",
        "mode": "text",
        "left": f"{name}/left.txt",
        "right": f"{name}/right.txt",
        "input_bytes": len(left) + len(right),
        "workload": {"lines": index, "changed_lines": changed, "change_every": change_every},
    }


def write_binary_pair(root: Path) -> dict:
    out = root / "binary-16m"
    reset_dir(out)
    block = bytes(((i * 73 + (i >> 5) * 29 + (i % 251)) & 0xFF) for i in range(65536))
    left = block * (BINARY_BYTES // len(block))
    right = bytearray(left)
    changed = 0
    for pos in range(0, BINARY_BYTES, 1024 * 1024):
        right[pos] ^= 0xFF
        right[min(pos + 1, BINARY_BYTES - 1)] ^= 0x0F
        changed += 1
    (out / "left.bin").write_bytes(left)
    (out / "right.bin").write_bytes(right)
    return {
        "id": "binary_16m",
        "description": f"hex: {BINARY_BYTES / (1024 * 1024):.0f} MiB binary each side, {changed} modified 1 MiB blocks",
        "mode": "hex",
        "left": "binary-16m/left.bin",
        "right": "binary-16m/right.bin",
        "input_bytes": len(left) + len(right),
        "workload": {"bytes": BINARY_BYTES, "modified_regions": changed},
    }


def file_content(label: str, size: int) -> bytes:
    seed = f"fcompare deterministic payload {label}\n".encode("ascii")
    data = (seed * (size // len(seed) + 1))[:size]
    return data


def write_folder_many(root: Path) -> dict:
    out = root / "folder-many"
    left_root = out / "left"
    right_root = out / "right"
    reset_dir(out)
    left_root.mkdir()
    right_root.mkdir()
    left_count = 0
    right_count = 0
    changed = 0
    deleted_left = {5, 250, 900, 1700}
    for d in range(20):
        ld = left_root / f"dir_{d:02d}"
        rd = right_root / f"dir_{d:02d}"
        ld.mkdir()
        rd.mkdir()
        for f in range(100):
            idx = d * 100 + f
            content = file_content(f"many/{d:02d}/{f:03d}", 2048)
            if idx not in deleted_left:
                (ld / f"file_{f:03d}.dat").write_bytes(content)
                left_count += 1
            if idx % 17 == 0 and idx > 0:
                modified = b"CHANGED!" + content[8:]
                (rd / f"file_{f:03d}.dat").write_bytes(modified)
                changed += 1
            else:
                (rd / f"file_{f:03d}.dat").write_bytes(content)
            right_count += 1
    # Extra right-only files, including one new directory.
    extra_dir = right_root / "extra_dir"
    extra_dir.mkdir()
    for k in range(5):
        (extra_dir / f"added_{k}.dat").write_bytes(file_content(f"added/{k}", 1024))
        right_count += 1
    return {
        "id": "folder_many",
        "description": f"folder: {left_count} left files / {right_count} right files in 20 dirs (+1 right-only dir); {changed} content changes, 4 left-only files, 5 right-only files",
        "mode": "folder",
        "left": "folder-many/left",
        "right": "folder-many/right",
        "input_bytes": tree_bytes(left_root) + tree_bytes(right_root),
        "workload": {"left_files": left_count, "right_files": right_count, "changed": changed},
    }


def write_folder_deep(root: Path) -> dict:
    out = root / "folder-deep"
    left_root = out / "left"
    right_root = out / "right"
    reset_dir(out)
    left_root.mkdir()
    right_root.mkdir()
    lcur = left_root
    rcur = right_root
    depth_count = 20
    files = 0
    changed = 0
    for depth in range(depth_count):
        lcur = lcur / f"level_{depth:02d}"
        rcur = rcur / f"level_{depth:02d}"
        lcur.mkdir(parents=True, exist_ok=True)
        rcur.mkdir(parents=True, exist_ok=True)
        for k in range(3):
            content = file_content(f"deep/{depth:02d}/{k}", 512)
            (lcur / f"file_{k}.txt").write_bytes(content)
            files += 1
            if depth % 5 == 0 and k == 1:
                (rcur / f"file_{k}.txt").write_bytes(b"MODIFIED" + content[8:])
                changed += 1
            else:
                (rcur / f"file_{k}.txt").write_bytes(content)
    (rcur / "deep_extra.txt").write_bytes(file_content("deep-extra", 256))
    return {
        "id": "folder_deep",
        "description": f"folder: {files} files per side nested {depth_count} directory levels deep (+1 right-only at leaf); {changed} content changes",
        "mode": "folder",
        "left": "folder-deep/left",
        "right": "folder-deep/right",
        "input_bytes": tree_bytes(left_root) + tree_bytes(right_root),
        "workload": {"depth": depth_count, "files_per_side": files, "changed": changed},
    }


def archive_entry(name: str, size: int, part: int) -> bytes:
    # Deterministic, essentially incompressible payload so the ZIP pairs occupy
    # a realistic amount of disk space without making dataset generation slow.
    return random.Random(20261225 + part).randbytes(size)


def write_zip_entry(zf: zipfile.ZipFile, name: str, data: bytes) -> None:
    info = zipfile.ZipInfo(name, date_time=(2024, 1, 1, 0, 0, 0))
    info.compress_type = zipfile.ZIP_DEFLATED
    info.external_attr = 0o644 << 16
    zf.writestr(info, data)


def write_archive_large(root: Path) -> dict:
    out = root / "archive-large"
    reset_dir(out)
    left_zip = out / "left.zip"
    right_zip = out / "right.zip"
    uncompressed = 0
    modified_parts = 0
    with zipfile.ZipFile(left_zip, "w") as lzf, zipfile.ZipFile(right_zip, "w") as rzf:
        for part in range(ARCHIVE_PARTS):
            name = f"data/part-{part:02d}.txt"
            data = archive_entry(name, ARCHIVE_PART_BYTES, part)
            write_zip_entry(lzf, name, data)
            uncompressed += len(data)
            if part in ARCHIVE_MODIFIED_PARTS:
                write_zip_entry(rzf, name, b"MODIFIED-ZIP-CONTENT" + data[21:])
                modified_parts += 1
            else:
                write_zip_entry(rzf, name, data)
        extra = file_content("archive/extra", 4096)
        write_zip_entry(rzf, "extra/added.txt", extra)
        uncompressed += len(extra)
    return {
        "id": "archive_large",
        "description": f"archive: {ARCHIVE_PARTS} files (~{uncompressed / (1024 * 1024):.1f} MiB uncompressed) each side; {modified_parts} modified entries + 1 right-only entry",
        "mode": "archive",
        "left": "archive-large/left.zip",
        "right": "archive-large/right.zip",
        "input_bytes": tree_bytes(out),
        "workload": {
            "parts": ARCHIVE_PARTS,
            "part_bytes": ARCHIVE_PART_BYTES,
            "uncompressed_bytes_both": uncompressed,
            "modified_parts": modified_parts,
        },
    }


def parse_args() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--out",
        type=Path,
        default=Path(__file__).resolve().parent.parent / "target" / "perf-baseline" / "datasets",
        help="output directory (default: target/perf-baseline/datasets)",
    )
    return parser.parse_args()


def main() -> int:
    args = parse_args()
    root: Path = args.out.resolve()
    root.mkdir(parents=True, exist_ok=True)
    scenarios = []
    scenarios.append(write_text_pair(root, "text-small", TEXT_SMALL_BYTES, 50))
    scenarios.append(write_text_pair(root, "text-large", TEXT_LARGE_BYTES, 1000))
    scenarios.append(write_text_pair(root, "text-huge", TEXT_HUGE_BYTES, 5000))
    scenarios.append(write_binary_pair(root))
    scenarios.append(write_folder_many(root))
    scenarios.append(write_folder_deep(root))
    scenarios.append(write_archive_large(root))
    manifest = {
        "format": 1,
        "generator": "tools/generate_perf_datasets.py",
        "scenarios": scenarios,
    }
    (root / "manifest.json").write_text(
        json.dumps(manifest, indent=2, ensure_ascii=False) + "\n", encoding="utf-8"
    )
    print(f"Generated {len(scenarios)} scenarios at {root}")
    for scenario in scenarios:
        print(
            f"  {scenario['id']:<16} mode={scenario['mode']:<7} "
            f"input={scenario['input_bytes'] / (1024 * 1024):.2f} MiB  {scenario['description']}"
        )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
