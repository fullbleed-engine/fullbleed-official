"""Create a tagged workshop notice using the published Fullbleed 2.5.52 package."""
from importlib.resources import files
from pathlib import Path

from fullbleed.accessibility import AccessibilityEngine
from fullbleed.ui import Document, List, ListItem, Paragraph, StyleSheet
from fullbleed.ui.accessibility import (
    A11yContract, ColumnHeader, DataCell, Heading, Section,
    SemanticTable, SemanticTableBody, SemanticTableHead, SemanticTableRow,
)

ROOT = Path(__file__).resolve().parent
WORKSHOPS = [
    ("10:00", "Start a seed tray", "Garden room"),
    ("11:00", "Mend a favorite shirt", "Studio 2"),
    ("13:00", "Make a small book", "Studio 1"),
]
STYLES = StyleSheet({
    "@page": {"size": "A4", "margin": "20mm"},
    "body": {
        "font_family": "Inter", "font_size": "11pt",
        "line_height": 1.5, "color": "#203a32",
    },
    "h1": {"font_size": "30pt", "line_height": 1.1, "margin": "0 0 12pt"},
    "h2": {"font_size": "17pt", "margin": "22pt 0 8pt"},
    "p": {"margin": "0 0 10pt"},
    ".intro": {"font_size": "13pt"},
    "table": {"width": "100%", "border_collapse": "collapse"},
    "caption": {"text_align": "left", "font_weight": 700, "margin_bottom": "8pt"},
    "th, td": {
        "text_align": "left", "padding": "9pt",
        "border_bottom": "1pt solid #9eafa5",
    },
    "th": {"color": "#ffffff", "background": "#203a32"},
    "li": {"margin_bottom": "5pt"},
})


@Document(title="Riverton workshop day", lang="en-US", bootstrap=False,
          styles=STYLES, include_component_styles=False)
def Notice():
    return Section(
        Heading("A day to make something", level=1, id="title"),
        Paragraph("Riverton Library · Saturday, 12 December 2026", class_name="intro"),
        Paragraph("Try a practical skill and take your work home."),
        Paragraph("Every workshop is free. Materials are provided."),
        Heading("Choose a workshop", level=2),
        SemanticTable(
            SemanticTableHead(SemanticTableRow(
                *[ColumnHeader(label) for label in ["Time", "Workshop", "Room"]]
            )),
            SemanticTableBody(*[
                SemanticTableRow(*[DataCell(value) for value in row])
                for row in WORKSHOPS
            ]),
            caption="Workshop schedule",
        ),
        Heading("Plan your visit", level=2),
        List(
            ListItem("Use the step-free entrance on Garden Street."),
            ListItem("Ask the welcome desk for large-print materials or a quiet space."),
            ListItem("You can join a session without booking in advance."),
        ),
        Paragraph("This notice describes a fictional event and venue."),
        labelledby="title",
    )


def main():
    notice = Notice()
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    engine = AccessibilityEngine(
        page_size="A4", document_title=notice.title, document_lang=notice.lang,
        document_css_href="notice.css", document_css_required=True,
        font_files=[str(font)], strict=True,
    )
    engine.render_bundle(
        body_html=notice.root.to_html(), css_text=notice.to_css(),
        out_dir=str(ROOT / "output"), stem="notice",
        a11y_report=A11yContract().validate(notice, mode="raise"),
        render_preview_png=True, run_verifier=True, run_pmr=False,
        run_pdf_ua_seed_verify=True,
    )
    print("Created output/notice.pdf, HTML/CSS, page previews and verification reports.")
    print("Review the reports and final document; generation is not an accessibility certification.")


if __name__ == "__main__":
    main()
