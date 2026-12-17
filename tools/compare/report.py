"""Interactive HTML report generator modeled on bee/tools/compare."""

from __future__ import annotations

import html
import string
from dataclasses import dataclass
from pathlib import Path

TEMPLATE_PATH = Path(__file__).resolve().parent / "assets" / "report.html"


@dataclass
class Card:
    name: str
    bucket: str  # "close" | "medium" | "far" | "black" | "failed"
    badge: str
    ref_rel: str | None = None
    ref_label: str = "Reference"
    cand_rel: str | None = None
    cand_label: str = "Bevy"
    diff_rel: str | None = None
    error: str = ""
    details: str = ""


def write_report(out_dir: Path, title: str, summary_line: str, cards: list[Card]) -> Path:
    counts = {"close": 0, "medium": 0, "far": 0, "black": 0, "failed": 0}
    card_html: list[str] = []
    for c in cards:
        counts[c.bucket] = counts.get(c.bucket, 0) + 1
        body_parts: list[str] = []
        if c.ref_rel:
            body_parts.append(
                f'<figure><a href="{html.escape(c.ref_rel)}"><img src="{html.escape(c.ref_rel)}" loading="lazy"></a>'
                f"<figcaption>{html.escape(c.ref_label)}</figcaption></figure>"
            )
        if c.cand_rel:
            body_parts.append(
                f'<figure><a href="{html.escape(c.cand_rel)}"><img src="{html.escape(c.cand_rel)}" loading="lazy"></a>'
                f"<figcaption>{html.escape(c.cand_label)}</figcaption></figure>"
            )
        if c.diff_rel:
            body_parts.append(
                f'<figure><a href="{html.escape(c.diff_rel)}"><img src="{html.escape(c.diff_rel)}" loading="lazy"></a>'
                f"<figcaption>Diff (Reference | Bevy | 4x CIELAB)</figcaption></figure>"
            )
        if c.error:
            body_parts.append(f'<div class="errbox">{html.escape(c.error)}</div>')
        det = f"<details><summary>Details</summary><pre>{html.escape(c.details)}</pre></details>" if c.details else ""
        card_html.append(
            f'<section class="card" data-bucket="{html.escape(c.bucket)}">'
            f"<header><strong>{html.escape(c.name)}</strong>"
            f'<span class="badge {html.escape(c.bucket)}">{html.escape(c.badge)}</span></header>'
            f'<div class="row">{"".join(body_parts)}</div>{det}</section>'
        )

    tpl = string.Template(TEMPLATE_PATH.read_text(encoding="utf-8"))
    rendered = tpl.safe_substitute(
        title=html.escape(title),
        summary_line=html.escape(summary_line),
        total=len(cards),
        close=counts["close"],
        medium=counts["medium"],
        far=counts["far"],
        black=counts["black"],
        failed=counts["failed"],
        cards="\n".join(card_html),
    )
    report_path = out_dir / "report.html"
    report_path.write_text(rendered, encoding="utf-8")
    return report_path
