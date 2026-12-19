from __future__ import annotations

import json
from decimal import Decimal, InvalidOperation, ROUND_HALF_UP
from html import escape
from importlib.resources import files
from pathlib import Path
from string import Template

import fullbleed


ROOT = Path(__file__).resolve().parent
CENT = Decimal("0.01")


def number(value: object, label: str) -> Decimal:
    try:
        result = Decimal(str(value))
    except (InvalidOperation, ValueError) as exc:
        raise ValueError(f"{label} must be a finite decimal number.") from exc
    if not result.is_finite():
        raise ValueError(f"{label} must be a finite decimal number.")
    return result


def invoice_context(data: dict, root: Path = ROOT) -> tuple[dict[str, str], dict]:
    items = data.get("items")
    if not isinstance(items, list) or not items:
        raise ValueError("data.json must contain a non-empty items array.")
    rate = number(data.get("tax_rate", "0"), "tax_rate")
    if not Decimal(0) <= rate <= Decimal(1):
        raise ValueError("tax_rate must be a decimal fraction between 0 and 1.")
    row_template = Template((root / "templates/item.html").read_text(encoding="utf-8"))
    rows = []
    subtotal = Decimal(0)
    for index, item in enumerate(items, 1):
        quantity = number(item["quantity"], f"items[{index}].quantity")
        price = number(item["unit_price"], f"items[{index}].unit_price")
        if quantity <= 0:
            raise ValueError(f"items[{index}].quantity must be greater than zero.")
        amount = (quantity * price).quantize(CENT, rounding=ROUND_HALF_UP)
        subtotal += amount
        rows.append(row_template.substitute(
            description=escape(str(item["description"]), quote=True),
            quantity=format(quantity.normalize(), "f"),
            unit_price=f"{price:,.{max(2, -price.as_tuple().exponent)}f}", amount=f"{amount:,.2f}",
        ))
    tax = (subtotal * rate).quantize(CENT, rounding=ROUND_HALF_UP)
    total = subtotal + tax
    context = {key: escape(str(data[key]), quote=True) for key in (
        "company_name", "company_address", "invoice_number", "invoice_date", "due_date",
        "customer_name", "customer_address", "currency", "payment_note",
    )}
    context.update(rows="\n".join(rows), subtotal=f"{subtotal:,.2f}",
                   tax_percent=format((rate * 100).normalize(), "f"),
                   tax=f"{tax:,.2f}", total=f"{total:,.2f}")
    return context, {"item_count": len(items), "currency": str(data["currency"]),
                     "subtotal": f"{subtotal:.2f}", "tax": f"{tax:.2f}", "total": f"{total:.2f}"}


def create_engine(root: Path = ROOT) -> fullbleed.PdfEngine:
    engine = fullbleed.PdfEngine(
        page_width="8.5in",
        page_height="11in",
        margin="0.5in",
        document_lang="en",
        document_title="Invoice",
        font_files=[str(files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf"))],
    )
    if hasattr(engine, "document_css_href"):
        engine.document_css_href = "invoice.css"
    if hasattr(engine, "document_css_source_path"):
        engine.document_css_source_path = str(root / "templates/invoice.css")
    if hasattr(engine, "document_css_media"):
        engine.document_css_media = "all"
    if hasattr(engine, "document_css_required"):
        engine.document_css_required = True
    return engine


def render(root: Path = ROOT) -> dict:
    """Read the editable project and make the preview from the saved PDF."""
    root = root.resolve()
    data_path = root / "data.json"
    output = root / "output"
    html_path = output / "invoice.html"
    css_path = output / "invoice.css"
    pdf_path = output / "invoice.pdf"
    output.mkdir(parents=True, exist_ok=True)
    data = json.loads(data_path.read_text(encoding="utf-8"), parse_float=Decimal)
    context, calculated = invoice_context(data, root)
    html = Template((root / "templates/invoice.html").read_text(encoding="utf-8")).substitute(context)
    css = (root / "templates/invoice.css").read_text(encoding="utf-8")

    engine = create_engine(root)
    html_css_emit_status = "ok"
    emitted: dict[str, object] = {}
    if hasattr(engine, "emit_artifacts"):
        emitted = dict(
            engine.emit_artifacts(
                html,
                css,
                str(html_path),
                str(css_path),
                False,
            )
        )
    else:
        html_css_emit_status = "fallback (native emitter unavailable)"
        html_path.write_text(html, encoding="utf-8")
        css_path.write_text(css, encoding="utf-8")

    pdf_bytes = int(engine.render_pdf_to_file(html, css, str(pdf_path)))
    previews = engine.render_finalized_pdf_image_pages_to_dir(
        str(pdf_path), str(output / "preview"), 120, "invoice"
    )
    metadata = {}
    if hasattr(engine, "document_metadata"):
        metadata = dict(engine.document_metadata())

    run_report = {
        "schema": "fullbleed.new_template.invoice.run.v1",
        "ok": True,
        "html_path": str(html_path),
        "css_path": str(css_path),
        "css_source_path": str(root / "templates/invoice.css"),
        "pdf_path": str(pdf_path),
        "pdf_bytes": pdf_bytes,
        "data_path": str(data_path),
        "calculated": calculated,
        "preview_paths": list(previews),
        "html_css_emit_status": html_css_emit_status,
        "document_css_href": metadata.get("document_css_href"),
        "document_css_source_path": metadata.get("document_css_source_path"),
        "document_css_media": metadata.get("document_css_media"),
        "document_css_required": metadata.get("document_css_required"),
        "css_link_href": emitted.get("css_link_href"),
        "css_link_media": emitted.get("css_link_media"),
        "css_link_injected": emitted.get("css_link_injected"),
        "css_link_preexisting": emitted.get("css_link_preexisting"),
    }
    (output / "invoice_run_report.json").write_text(json.dumps(run_report, indent=2), encoding="utf-8")

    return run_report


def main() -> None:
    report = render()
    print(f"[ok] Wrote {report['pdf_path']} ({report['pdf_bytes']} bytes)")
    print(f"[ok] HTML artifact: {report['html_path']} ({report['html_css_emit_status']})")
    print(f"[ok] CSS artifact: {report['css_path']} ({report['html_css_emit_status']})")
    print(f"[ok] Run report: {ROOT / 'output/invoice_run_report.json'}")


if __name__ == "__main__":
    main()
