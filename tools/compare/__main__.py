#!/usr/bin/env python3
"""Unified visual parity comparison CLI for Bevy (`bevy_threejs` + `bevy_threert`).

Usage:
    python3 tools/compare three-parity   [--scene NAME] [--out DIR]
    python3 tools/compare three-examples [name ...] [--list] [--limit N] [--out DIR]
    python3 tools/compare threert        [--scene NAME] [--out DIR]
"""

from __future__ import annotations

import argparse
import concurrent.futures
import json
import os
import re
import shutil
import subprocess
import sys
from pathlib import Path

if __package__:
    from . import report
else:
    sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
    from compare import report

REPO_ROOT = Path(__file__).resolve().parents[2]
SCRIPT_MODULE_RE = re.compile(
    r"""<script\b[^>]*type\s*=\s*['"]module['"][^>]*>(.*?)</script>""",
    re.IGNORECASE | re.DOTALL,
)
GUI_IMPORT_RE = re.compile(r"""^\s*import\s+\{[^}]*\}\s+from\s+['"][^'"]*lil-gui[^'"]*['"];?\s*$""", re.MULTILINE)
STATS_IMPORT_RE = re.compile(r"""^\s*import\s+(\w+)\s+from\s+['"][^'"]*stats\.module\.js['"];?\s*$""", re.MULTILINE)
INSPECTOR_IMPORT_RE = re.compile(r"""^\s*import\s+\{[^}]*Inspector[^}]*\}\s+from\s+['"][^'"]*Inspector\.js['"];?\s*$""", re.MULTILINE)

INSPECTOR_STUB = """
class _NoopParam {
  add() { return this; }
  addColor() { return this; }
  addFolder() { return this; }
  name() { return this; }
  min() { return this; }
  max() { return this; }
  step() { return this; }
  onChange() { return this; }
  onFinishChange() { return this; }
  listen() { return this; }
  open() { return this; }
  close() { return this; }
  hide() { return this; }
  show() { return this; }
  destroy() {}
}
import { InspectorBase as _ThreeInspectorBase } from 'three/webgpu';
class Inspector extends _ThreeInspectorBase {
  createParameters() { return new _NoopParam(); }
  createTab() { return new _NoopParam(); }
  createNode() { return new _NoopParam(); }
}
"""

GUI_STUB = """
class GUI {
  add() { return this; }
  addColor() { return this; }
  addFolder() { return this; }
  name() { return this; }
  min() { return this; }
  max() { return this; }
  step() { return this; }
  onChange() { return this; }
  onFinishChange() { return this; }
  listen() { return this; }
  open() { return this; }
  close() { return this; }
  hide() { return this; }
  show() { return this; }
  destroy() {}
}
"""

STATS_STUB = """
class Stats {
  constructor() { this.dom = document.createElement('div'); }
  update() {}
  begin() {}
  end() {}
}
"""


def _cargo_bin(profile: str, name: str) -> Path:
    return REPO_ROOT / "target" / profile / "examples" / name


def _ensure_bin(pkg: str, example: str, profile: str) -> Path:
    b = _cargo_bin(profile, example)
    if b.exists():
        return b
    cmd = ["cargo", "build", "-p", pkg, "--example", example]
    if profile == "release":
        cmd.append("--release")
    subprocess.run(cmd, cwd=REPO_ROOT, check=True)
    return b


def _run_three_parity(args: argparse.Namespace) -> int:
    out_dir = (REPO_ROOT / args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    bin_path = _ensure_bin("bevy_threejs", "compare", args.profile)

    cmd = [
        str(bin_path),
        "--width", str(args.width),
        "--height", str(args.height),
        "--frames", str(args.frames),
        "--out", str(out_dir),
        "--three-dir", str((REPO_ROOT / args.three_dir / "build").resolve()),
    ]
    if args.scene:
        cmd.extend(["--scene", args.scene])
    if getattr(args, "compat_dir", ""):
        cmd.extend(["--compat-dir", str((REPO_ROOT / args.compat_dir).resolve())])

    proc = subprocess.run(cmd, cwd=REPO_ROOT)
    rep_json = out_dir / "report.json"
    if rep_json.exists():
        data = json.loads(rep_json.read_text(encoding="utf-8"))
        cards: list[report.Card] = []
        passed = 0
        for sc in data.get("scenes", []):
            name = sc["name"]
            ok = bool(sc.get("passed"))
            mad = float(sc.get("mad_255", 0.0))
            psnr = float(sc.get("psnr_db", 0.0))
            de = float(sc.get("mean_delta_e", 0.0))
            if ok:
                passed += 1
            bucket = "close" if ok and de < 2.0 else ("medium" if ok else "failed")
            cards.append(
                report.Card(
                    name=name,
                    bucket=bucket,
                    badge=f"{'PASS' if ok else 'FAIL'} · MAD {mad:.3f}/255 · PSNR {psnr:.2f} dB · SSIM {float(sc.get('ssim', 0.0)):.4f} · dE {de:.3f}",
                    ref_rel=f"{name}_chrome.png",
                    ref_label="Chrome WebGPU",
                    cand_rel=f"{name}_bevy.png",
                    cand_label="bevy_threejs (wgpu 30)",
                    diff_rel=f"{name}_diff.png",
                    error="\n".join(sc.get("errors", [])),
                )
            )
        html_path = report.write_report(
            out_dir,
            "bevy_threejs vs Chrome WebGPU Parity",
            f"{passed}/{len(cards)} scenes passed ({args.width}x{args.height}, {args.frames} frames)",
            cards,
        )
        print(f"HTML report -> {html_path}")
    return proc.returncode


def _extract_webgpu_example(html_path: Path) -> str | None:
    text = html_path.read_text(encoding="utf-8", errors="ignore")
    m = SCRIPT_MODULE_RE.search(text)
    if not m:
        return None
    code = m.group(1)
    if GUI_IMPORT_RE.search(code):
        code = GUI_IMPORT_RE.sub("", code)
        code = GUI_STUB + "\n" + code
    if STATS_IMPORT_RE.search(code):
        code = STATS_IMPORT_RE.sub("", code)
        code = STATS_STUB + "\n" + code
    if INSPECTOR_IMPORT_RE.search(code):
        code = INSPECTOR_IMPORT_RE.sub("", code)
        code = INSPECTOR_STUB + "\n" + code

    return code


def _run_three_examples(args: argparse.Namespace) -> int:
    three_root = (REPO_ROOT / args.three_dir).resolve()
    examples_dir = three_root / "examples"
    all_html = sorted(examples_dir.glob("webgpu_*.html"))
    names = [p.stem for p in all_html]
    if args.names:
        wanted = set(args.names)
        names = [n for n in names if n in wanted or any(w in n for w in wanted)]
    if args.limit > 0:
        names = names[: args.limit]
    if args.list:
        for n in names:
            print(n)
        return 0

    out_dir = (REPO_ROOT / args.out).resolve()
    scripts_dir = out_dir / "scripts"
    scripts_dir.mkdir(parents=True, exist_ok=True)
    cap_bin = _ensure_bin("bevy_threejs", "capture", args.profile)

    def run_one(name: str) -> tuple[report.Card, dict]:
        html_path = examples_dir / f"{name}.html"
        code = _extract_webgpu_example(html_path)
        if not code:
            c = report.Card(name=name, bucket="failed", badge="NO MODULE", error="No <script type='module'> found")
            return c, {"name": name, "passed": False, "errors": ["No module"]}
        js_path = scripts_dir / f"{name}.js"
        js_path.write_text(code, encoding="utf-8")
        out_png = out_dir / f"{name}_bevy.png"
        chrome_png = out_dir / f"{name}_chrome.png"
        diff_png = out_dir / f"{name}_diff.png"
        meta_json = out_dir / f"{name}.json"
        if args.resume and meta_json.exists() and out_png.exists() and diff_png.exists():
            m = json.loads(meta_json.read_text(encoding="utf-8"))
            ok = bool(m.get("passed"))
            mad = float(m.get("mad_255", 0.0))
            psnr = float(m.get("psnr_db", 0.0))
            ssim = float(m.get("ssim", 0.0))
            de = float(m.get("mean_delta_e", 0.0))
            bucket = "close" if de < 5.0 else ("medium" if de < 25.0 else "far")
            c = report.Card(
                name=name,
                bucket=bucket,
                badge=f"{'PASS' if ok else 'DIFF'} · MAD {mad:.3f}/255 · PSNR {psnr:.2f} dB · SSIM {ssim:.4f} · dE {de:.3f}",
                ref_rel=chrome_png.name,
                ref_label="Chrome WebGPU",
                cand_rel=out_png.name,
                cand_label="bevy_threejs (wgpu 30)",
                diff_rel=diff_png.name,
            )
            m["name"] = name
            return c, m

        cmd = [
            str(cap_bin),
            "--script", str(js_path),
            "--three-dir", str(three_root / "build"),
            "--assets-dir", str(examples_dir),
            "--width", str(args.width),
            "--height", str(args.height),
            "--frames", str(args.frames),
            "--out", str(out_png),
            "--chrome-out", str(chrome_png),
            "--diff-out", str(diff_png),
            "--json-out", str(meta_json),
        ]
        try:
            proc = subprocess.run(cmd, capture_output=True, text=True, timeout=args.timeout)
        except subprocess.TimeoutExpired:
            c = report.Card(name=name, bucket="failed", badge="TIMEOUT", error=f"Timed out after {args.timeout}s")
            return c, {"name": name, "passed": False, "errors": [f"Timed out after {args.timeout}s"]}

        if proc.returncode == 0 and out_png.exists() and meta_json.exists():
            m = json.loads(meta_json.read_text(encoding="utf-8"))
            ok = bool(m.get("passed"))
            mad = float(m.get("mad_255", 0.0))
            psnr = float(m.get("psnr_db", 0.0))
            ssim = float(m.get("ssim", 0.0))
            de = float(m.get("mean_delta_e", 0.0))
            bucket = "close" if de < 5.0 else ("medium" if de < 25.0 else "far")
            c = report.Card(
                name=name,
                bucket=bucket,
                badge=f"{'PASS' if ok else 'DIFF'} · MAD {mad:.3f}/255 · PSNR {psnr:.2f} dB · SSIM {ssim:.4f} · dE {de:.3f}",
                ref_rel=chrome_png.name,
                ref_label="Chrome WebGPU",
                cand_rel=out_png.name,
                cand_label="bevy_threejs (wgpu 30)",
                diff_rel=diff_png.name,
            )
            m["name"] = name
            return c, m

        err = (proc.stderr or proc.stdout or f"exit {proc.returncode}").strip()
        c = report.Card(
            name=name,
            bucket="failed",
            badge="FAILED",
            cand_rel=out_png.name if out_png.exists() else None,
            cand_label="bevy_threejs",
            error=err[-1200:],
        )
        return c, {"name": name, "passed": False, "errors": [err[-300:]]}

    cards: list[report.Card] = []
    scene_rows: list[dict] = []
    with concurrent.futures.ThreadPoolExecutor(max_workers=max(1, args.jobs)) as pool:
        for card, row in pool.map(run_one, names):
            print(f"  {card.name:<44} {card.badge}")
            cards.append(card)
            scene_rows.append(row)

    (out_dir / "report.json").write_text(
        json.dumps({"reference": "Chrome WebGPU", "scenes": scene_rows}, indent=2),
        encoding="utf-8",
    )
    ok_count = sum(1 for r in scene_rows if r.get("passed"))
    html_path = report.write_report(
        out_dir,
        "bevy_threejs vs Chrome WebGPU (Upstream three.js r187 Examples)",
        f"{ok_count}/{len(cards)} examples passed pixel diff vs Chrome WebGPU ({args.width}x{args.height}, {args.frames} frames)",
        cards,
    )
    print(f"\n{ok_count}/{len(cards)} upstream examples passed pixel diff. HTML report -> {html_path}")
    return 0 if ok_count == len(cards) else 1


def _run_threert(args: argparse.Namespace) -> int:
    out_dir = (REPO_ROOT / args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    bin_path = _ensure_bin("bevy_threert", "compare", args.profile)

    cmd = [str(bin_path), "--out", str(out_dir)]
    if args.scene:
        cmd.extend(["--scene", args.scene])
    if getattr(args, "compat_dir", ""):
        cmd.extend(["--compat-dir", str((REPO_ROOT / args.compat_dir).resolve())])
    proc = subprocess.run(cmd, cwd=REPO_ROOT)

    rep_json = out_dir / "report.json"
    if rep_json.exists():
        data = json.loads(rep_json.read_text(encoding="utf-8"))
        cards: list[report.Card] = []
        passed = 0
        for sc in data.get("scenes", []):
            name = sc["name"]
            ok = bool(sc.get("passed"))
            if ok:
                passed += 1
            psnr = float(sc.get("psnr_db", 0.0))
            de = float(sc.get("mean_delta_e", 0.0))
            bucket = "close" if ok else "failed"
            cards.append(
                report.Card(
                    name=name,
                    bucket=bucket,
                    badge=f"{'PASS' if ok else 'FAIL'} · PSNR {psnr:.2f} dB · dE {de:.2f}",
                    ref_rel=f"{name}_threert.png",
                    ref_label="ThreeRT LiveCore",
                    cand_rel=f"{name}_bevy.png",
                    cand_label="bevy_threert",
                    diff_rel=f"{name}_diff.png",
                    error="\n".join(sc.get("errors", [])),
                )
            )
        html_path = report.write_report(
            out_dir,
            "bevy_threert vs ThreeRT Path Tracer Parity",
            f"{passed}/{len(cards)} path-tracing scenes passed",
            cards,
        )
        print(f"HTML report -> {html_path}")
    return proc.returncode




def _run_canvas(args: argparse.Namespace) -> int:
    out_dir = (REPO_ROOT / args.out).resolve()
    out_dir.mkdir(parents=True, exist_ok=True)
    bin_path = _ensure_bin("bevy_threejs", "canvas_compare", args.profile)

    cmd = [
        str(bin_path),
        "--scenes-dir", str((REPO_ROOT / args.scenes_dir).resolve()),
        "--out", str(out_dir),
    ]
    if args.scene:
        cmd.extend(["--scene", args.scene])
    if getattr(args, "compat_dir", ""):
        cmd.extend(["--compat-dir", str((REPO_ROOT / args.compat_dir).resolve())])
    proc = subprocess.run(cmd, cwd=REPO_ROOT)

    rep_json = out_dir / "report.json"
    if rep_json.exists():
        data = json.loads(rep_json.read_text(encoding="utf-8"))
        cards: list[report.Card] = []
        passed = 0
        for sc in data.get("scenes", []):
            name = sc["name"]
            ok = bool(sc.get("passed"))
            mad = float(sc.get("mad_255", 0.0))
            psnr = float(sc.get("psnr_db", 0.0))
            de = float(sc.get("mean_delta_e", 0.0))
            if ok:
                passed += 1
            bucket = "close" if ok and de < 2.0 else ("medium" if ok else "failed")
            cards.append(
                report.Card(
                    name=name,
                    bucket=bucket,
                    badge=f"{'PASS' if ok else 'FAIL'} · MAD {mad:.3f}/255 · PSNR {psnr:.2f} dB · SSIM {float(sc.get('ssim', 0.0)):.4f} · dE {de:.3f}",
                    ref_rel=f"{name}_chrome.png",
                    ref_label="Chrome Canvas 2D",
                    cand_rel=f"{name}_bevy.png",
                    cand_label="bevy_canvas2d (vello_cpu + parley)",
                    diff_rel=f"{name}_diff.png",
                    error="\n".join(sc.get("errors", [])),
                )
            )
        html_path = report.write_report(
            out_dir,
            "bevy_canvas2d vs Chrome HTML5 Canvas 2D Parity",
            f"{passed}/{len(cards)} Canvas 2D scenes passed",
            cards,
        )
        print(f"HTML report -> {html_path}")
    return proc.returncode


def main() -> int:
    p = argparse.ArgumentParser(description="Unified visual parity compare tool for Bevy (three.js + ThreeRT).")
    sub = p.add_subparsers(dest="suite", required=True)

    p1 = sub.add_parser("three-parity", help="Run 12-scene bevy_threejs vs Chrome WebGPU parity suite + HTML report")
    p1.add_argument("--scene", default="", help="Substring filter")
    p1.add_argument("--three-dir", default="../three.js", help="Path to three.js checkout")
    p1.add_argument("--out", default="target/compare/three-parity", help="Output directory")
    p1.add_argument("--width", type=int, default=512)
    p1.add_argument("--height", type=int, default=320)
    p1.add_argument("--frames", type=int, default=2)
    p1.add_argument("--profile", choices=["debug", "release"], default="debug")

    p_compat = sub.add_parser("three-compat", help="Run all 40 ThreeRT tests/three-compat/*.js scenes vs Chrome WebGPU + HTML report")
    p_compat.add_argument("--scene", default="", help="Substring filter")
    p_compat.add_argument("--compat-dir", default="../ThreeRT/tests/three-compat", help="Path to ThreeRT three-compat dir")
    p_compat.add_argument("--three-dir", default="../three.js", help="Path to three.js checkout")
    p_compat.add_argument("--out", default="target/compare/three-compat", help="Output directory")
    p_compat.add_argument("--width", type=int, default=400)
    p_compat.add_argument("--height", type=int, default=250)
    p_compat.add_argument("--frames", type=int, default=2)
    p_compat.add_argument("--profile", choices=["debug", "release"], default="release")

    p2 = sub.add_parser("three-examples", help="Run real upstream three.js/examples/webgpu_*.html examples + HTML report")
    p2.add_argument("names", nargs="*", help="Example names or substrings (default: all webgpu_*.html)")
    p2.add_argument("-l", "--list", action="store_true", help="List discovered webgpu_* examples")
    p2.add_argument("--limit", type=int, default=0, help="Max examples to run")
    p2.add_argument("--three-dir", default="../three.js", help="Path to three.js checkout")
    p2.add_argument("--out", default="target/compare/three-examples", help="Output directory")
    p2.add_argument("--width", type=int, default=400)
    p2.add_argument("--height", type=int, default=250)
    p2.add_argument("--frames", type=int, default=4)
    p2.add_argument("--jobs", type=int, default=2)
    p2.add_argument("--timeout", type=int, default=30)
    p2.add_argument("--resume", action="store_true", help="Reuse cached <name>.json results")
    p2.add_argument("--profile", choices=["debug", "release"], default="debug")

    p_c2d = sub.add_parser("canvas", help="Run 10-scene bevy_canvas2d vs Chrome HTML5 Canvas 2D parity suite + HTML report")
    p_c2d.add_argument("--scene", default="", help="Substring filter")
    p_c2d.add_argument("--scenes-dir", default="tools/compare/canvas_scenes")
    p_c2d.add_argument("--out", default="target/compare/canvas")
    p_c2d.add_argument("--profile", choices=["debug", "release"], default="debug")

    p3 = sub.add_parser("threert", help="Run 15-scene bevy_threert vs ThreeRT path-tracing parity suite + HTML report")
    p3.add_argument("--scene", default="", help="Substring filter")
    p3.add_argument("--out", default="target/compare/threert", help="Output directory")
    p3.add_argument("--profile", choices=["debug", "release"], default="release")

    args = p.parse_args()
    if args.suite in ("three-parity", "three-compat"):
        return _run_three_parity(args)
    if args.suite == "three-examples":
        return _run_three_examples(args)
    if args.suite == "canvas":
        return _run_canvas(args)
    return _run_threert(args)


if __name__ == "__main__":
    raise SystemExit(main())
