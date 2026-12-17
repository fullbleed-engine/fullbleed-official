"""Check the clipping and compositing actually emitted in the saved PDF."""

from io import BytesIO

import fullbleed
from pypdf import PdfReader
from pypdf.generic import ContentStream
import pytest


HTML = '<div class="box"><div class="child">TEXT</div></div>'
CSS = """
    @page { size: 160px 140px; margin: 0 }
    * { margin: 0; padding: 0; box-sizing: border-box }
    body { padding: 16px; background: #aaccee }
    .box { width: 120px; height: 90px; background: #1144ee; border: 2px solid #111;
           clip-path: polygon(0 0, 100% 0, 100% 100%, 15% 100%) }
    .child { width: 80px; height: 44px; margin: 18px; background: #ee4411;
             font: 14px/30px Helvetica }
"""


def render(extra):
    engine = fullbleed.PdfEngine()
    return bytes(engine.render_pdf(HTML, CSS + extra))


def clip_groups(data):
    reader = PdfReader(BytesIO(data))
    assert len(reader.pages) == 1
    groups = []
    for ref in reader.pages[0]["/Resources"]["/XObject"].values():
        obj = ref.get_object()
        if obj["/Subtype"] != "/Form":
            continue
        ops = ContentStream(obj, reader).operations
        if any(op in (b"W", b"W*") for _, op in ops):
            group = obj.get("/Group")
            groups.append(group is not None and group["/S"] == "/Transparency" and bool(group["/I"].value))
    return groups


@pytest.mark.parametrize(("extra", "count"), [
    ("", 1),
    (".child { clip-path: inset(2px) }", 2),
    (".box { box-shadow: 8px 5px 0 rgba(199,39,0,.3) }", 1),
])
def test_plain_vector_clips_keep_the_path_without_an_offscreen_group(extra, count):
    data = render(extra)
    assert clip_groups(data) == [False] * count
    assert "TEXT" in PdfReader(BytesIO(data)).pages[0].extract_text()


@pytest.mark.parametrize("effect", [
    "opacity: .5",
    "mix-blend-mode: multiply",
    "isolation: isolate",
    "filter: blur(1px)",
    "backdrop-filter: blur(1px)",
    "mask-image: linear-gradient(black, transparent)",
])
def test_clip_with_composited_children_keeps_isolation(effect):
    groups = clip_groups(render(".child { " + effect + " }"))
    assert groups and all(groups)


def test_opacity_on_clipped_parent_is_applied_once_after_painting_the_child():
    pdfium = pytest.importorskip("pypdfium2")
    data = render(".box { opacity: .5 }")
    with pdfium.PdfDocument(data) as doc:
        page = doc[0]
        bitmap = page.render(scale=2 / .75)
        image = bitmap.to_pil().convert("RGB")
        bitmap.close()
        page.close()
    for x, y, expected in [
        (18, 80, (170, 204, 238)),  # outside polygon
        (30, 35, (93, 136, 238)),   # blue over the page
        (101, 64, (204, 136, 128)),  # red over the page, without blue showing through
    ]:
        assert image.getpixel((2 * x, 2 * y)) == pytest.approx(expected, abs=2)
