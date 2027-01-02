"""Exercise the installed in-memory asset APIs with synthetic images only."""

from base64 import b64encode
from concurrent.futures import ThreadPoolExecutor
from importlib.resources import files
from io import BytesIO
from struct import pack
from threading import Barrier
from zlib import compress, crc32

import pytest
from pypdf import PdfReader

import fullbleed


CSS = "@page { size: 120pt 96pt; margin: 8pt } body { margin: 0 }"
BLOCKED = "ASSET_FILESYSTEM_BLOCKED"


def _png(rgb):
    def chunk(key, data):
        return pack(">I", len(data)) + key + data + pack(">I", crc32(key + data))

    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", pack(">IIBBBBB", 4, 4, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", compress((b"\0" + bytes(rgb) * 4) * 4))
        + chunk(b"IEND", b"")
    )


TEAL = _png((8, 113, 94))
GOLD = _png((245, 179, 23))
INLINE = "data:image/png;base64," + b64encode(TEAL).decode("ascii")


def _engine():
    return fullbleed.PdfEngine(document_timestamp="2026-12-25T00:00:00Z")


def _input(kind, src):
    if kind == "img":
        return f"<img src='{src}' width='36' height='36'>", CSS
    if kind == "table":
        return f"<table><tr><td><img src='{src}'></td></tr></table>", CSS
    return "<p>Sample</p>", CSS + (
        "p { width: 48pt; height: 48pt; background-repeat: no-repeat; "
        f"background-image: url('{src}'); background-size: 48pt 48pt }}"
    )


def _both(engine, html, css):
    pdf = engine.render_pdf_bundled_assets(html, css)
    (preview,) = engine.render_image_pages_bundled_assets(html, css, dpi=72)
    assert pdf.startswith(b"%PDF-") and preview.startswith(b"\x89PNG")
    return pdf, preview


def test_add_bytes_validates_and_preserves_named_assets():
    bundle = fullbleed.AssetBundle()
    item = bundle.add_bytes("logo.png", TEAL, fullbleed.AssetKind.Image)
    assert item.info() == {
        "name": "logo.png", "kind": "image", "bytes": len(TEAL), "trusted": False
    }
    sheet = bundle.add_bytes("label.css", CSS.encode(), "css", trusted=True)
    assert CSS in bundle.css() and sheet.info()["trusted"] is True
    font = files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf")
    face = bundle.add_bytes("Inter-Variable.ttf", font.read_bytes(), "font")
    assert face.info()["font"]
    engine = _engine()
    engine.register_bundle(bundle)
    pdf = engine.render_pdf_bundled_assets("<p style='font-family: Inter'>Job 204</p>")
    page = PdfReader(BytesIO(pdf)).pages[0]
    assert "Job 204" in page.extract_text()
    assert float(page.mediabox.width) == 120
    assert bundle.add_bytes("job.pdf", pdf, "pdf").info()["page_count"] == 1


def test_bad_bytes_leave_bundle_unchanged():
    bundle = fullbleed.AssetBundle()
    with pytest.raises(TypeError):
        bundle.add_bytes("brand.png", "brand.png", "image")
    for name, kind in ((" ", "image"), ("data", "bad-kind"), ("face.ttf", "font"),
                       ("document.pdf", "pdf")):
        with pytest.raises(ValueError):
            bundle.add_bytes(name, b"invalid", kind)
    assert bundle.assets_info() == []


def test_finalized_preview_keeps_rotated_bundled_image(tmp_path):
    css = CSS + """
        .badge { position: absolute; top: 16pt; left: 24pt;
                 width: 40pt; height: 32pt; transform: rotate(-12deg) }
        .badge img { width: 100%; height: 100% }
    """
    html = '<div class="badge"><img src="badge.png"></div>'

    def preview(stem, image):
        bundle = fullbleed.AssetBundle()
        bundle.add_bytes("badge.png", image, "image")
        engine = _engine()
        engine.register_bundle(bundle)
        path = tmp_path / f"{stem}.pdf"
        path.write_bytes(engine.render_pdf_bundled_assets(html, css))
        (png,) = engine.render_finalized_pdf_image_pages(str(path), 72)
        assert png.startswith(b"\x89PNG")
        return png

    # Same geometry, only the pixels change. Dropping the image during
    # finalized PDF replay used to produce two identical blank PNGs.
    assert preview("teal", TEAL) != preview("gold", GOLD)


@pytest.mark.parametrize("kind", ["img", "background", "table"])
def test_supplied_image_matches_inline_in_pdf_and_preview(kind, tmp_path):
    engine = _engine()
    bundle = fullbleed.AssetBundle()
    bundle.add_bytes("logo.png", TEAL, "image")
    engine.register_bundle(bundle)
    pdf, preview = _both(engine, *_input(kind, "logo.png"))
    assert (pdf, preview) == _both(engine, *_input(kind, INLINE))
    assert (pdf, preview) == _both(_engine(), *_input(kind, INLINE))
    assert b"/Subtype /Image" in pdf
    (tmp_path / f"{kind}.pdf").write_bytes(pdf)
    (tmp_path / f"{kind}.png").write_bytes(preview)


@pytest.mark.parametrize("kind", ["img", "background", "table"])
@pytest.mark.parametrize("address", ["relative", "absolute", "uri"])
def test_disk_fallback_fails_even_after_an_ordinary_render(
    tmp_path, monkeypatch, kind, address
):
    path = tmp_path / "sample.png"
    path.write_bytes(GOLD)
    monkeypatch.chdir(tmp_path)
    source = {"relative": path.name, "absolute": path.as_posix(), "uri": path.as_uri()}
    html, css = _input(kind, source[address])
    engine = _engine()
    control = engine.render_pdf(html, css)
    # The ordinary CSS background path accepts native paths. Some builds
    # ignore file URIs there. The scoped call must reject either fallback.
    if (address, kind) != ("uri", "background"):
        assert b"/Subtype /Image" in control
    for method in [engine.render_pdf_bundled_assets, engine.render_image_pages_bundled_assets]:
        with pytest.raises(ValueError, match=BLOCKED) as exc:
            method(html, css)
        assert "sample.png" not in str(exc.value)
    assert engine.render_pdf(html, css) == control
    pdf, preview = _both(engine, *_input(kind, INLINE))
    assert pdf != control and preview != engine.render_image_pages(html, css, dpi=72)[0]


def test_concurrent_scopes_keep_their_own_bundle_and_failure_state(tmp_path):
    path = tmp_path / "local.png"
    path.write_bytes(GOLD)
    local = _input("img", path.as_posix())
    named = _input("background", "brand.png")
    a, b = _engine(), _engine()
    for engine, image in ((a, TEAL), (b, GOLD)):
        bundle = fullbleed.AssetBundle()
        bundle.add_bytes("brand.png", image, "image")
        engine.register_bundle(bundle)
    expected = _both(a, *named), _both(b, *named), a.render_pdf(*local)
    assert expected[0][0] != expected[1][0] and expected[0][1] != expected[1][1]
    barrier = Barrier(4, timeout=20)

    def render(i):
        for _ in range(4):
            barrier.wait()
            if i == 3:
                with pytest.raises(ValueError, match=BLOCKED):
                    a.render_pdf_bundled_assets(*local)
            elif i == 2:
                assert a.render_pdf(*local) == expected[i]
            else:
                assert _both((a, b)[i], *named) == expected[i]

    with ThreadPoolExecutor(max_workers=4) as pool:
        list(pool.map(render, range(4)))
