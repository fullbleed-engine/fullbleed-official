"""Optional. Rebuild the synthetic baseline in a separate WeasyPrint 70 environment."""
from importlib.resources import files
from pathlib import Path

from weasyprint import CSS, HTML
from weasyprint.text.fonts import FontConfiguration

HERE = Path(__file__).resolve().parent


def main():
    config = FontConfiguration()
    font = files("fullbleed_assets") / "fonts" / "NotoSans-Regular.ttf"
    sheet = CSS(
        string='@font-face {font-family: "Noto Sans"; src:url("'
        + Path(str(font)).as_uri()
        + '"); font-weight:400;}',
        font_config=config,
    )
    source = (HERE / "transfer.html").read_text(encoding="utf-8")
    pdf = HTML(string=source, base_url=HERE.as_uri() + "/").write_pdf(
        stylesheets=[sheet], font_config=config
    )
    with Path("regenerated.pdf").open("xb") as output:
        output.write(pdf)


if __name__ == "__main__":
    main()
