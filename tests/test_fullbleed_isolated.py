# SPDX-License-Identifier: MIT
"""Check the installed module with real processes, named assets and failure recovery."""

from concurrent.futures import ThreadPoolExecutor
from importlib.resources import files
from io import BytesIO
from threading import Barrier, Event
import time

from PIL import Image
from pypdf import PdfReader
import pytest

from fullbleed import AssetBundle, PdfEngine, isolated


def _text(data):
    (page,) = PdfReader(BytesIO(data)).pages
    return " ".join(page.extract_text().split())


def _png():
    image = BytesIO()
    Image.new("RGB", (5, 7), "#e85119").save(image, format="PNG")
    return image.getvalue()


def test_render_pdf_matches_in_process_with_binary_assets():
    html = '<h1>Summer café</h1>\n<img src="logo.png" width="24" height="30">'
    css = "@page {size: 240pt 180pt; margin: 8pt} h1 {font: 15pt Inter}"
    assets = {
        "logo.png": _png(),
        "Inter-Variable.ttf": files("fullbleed_assets").joinpath("fonts/Inter-Variable.ttf").read_bytes(),
    }
    result = isolated.render_pdf(html, css, assets=assets)
    assert "Summer café" in _text(result)
    engine = PdfEngine()
    bundle = AssetBundle()
    for name, data in assets.items():
        bundle.add_bytes(name, data, "font" if name.endswith(".ttf") else "image")
    engine.register_bundle(bundle)
    assert engine.render_pdf_bundled_assets(html, css) == result
    assert len(PdfReader(BytesIO(result)).pages[0].images) == 1


@pytest.mark.parametrize("markup", ['<img src="{}">', '<div style="width:60pt;height:60pt;background-image:url({})"></div>'])
def test_missing_bytes_never_fall_back_to_disk(markup, tmp_path):
    path = tmp_path / "customer-internal.png"
    path.write_bytes(_png())
    html = markup.format(path.as_uri())
    with pytest.raises(isolated.RenderError) as caught:
        isolated.render_pdf(html)
    assert caught.value.code == "ASSET_FILESYSTEM_BLOCKED"
    assert path.name not in str(caught.value)
    assert isolated.render_pdf(markup.format("public.png"), assets={"public.png": _png()}).startswith(b"%PDF-")


def test_limits_are_on_utf8_bytes_including_asset_names():
    html = "<p>café</p>"
    css = "p {color: teal}"
    assets = {"logo.png": _png()}
    size = len((html + css + "logo.png").encode()) + len(assets["logo.png"])
    engine = isolated.Renderer(max_input_bytes=size)
    expected = engine.render_pdf(html, css, assets=assets)
    for text, sheet, images in [(html + " ", css, assets), (html, css + " ", assets),
                                (html, css, {"xlogo.png": _png()}), ("é" * size, "", {})]:
        with pytest.raises(isolated.RenderError) as caught:
            engine.render_pdf(text, sheet, assets=images)
        assert caught.value.code == "INPUT_TOO_LARGE"
    exact = isolated.Renderer(max_output_bytes=len(expected))
    assert exact.render_pdf(html, css, assets=assets) == expected
    smaller = isolated.Renderer(max_output_bytes=len(expected) - 1)
    with pytest.raises(isolated.RenderError) as caught:
        smaller.render_pdf(html, css, assets=assets)
    assert caught.value.code == "OUTPUT_TOO_LARGE"


def test_invalid_configuration_and_assets_do_not_start_a_worker(monkeypatch):
    def forbidden(*args):
        pytest.fail("should fail before starting a child")

    monkeypatch.setattr(isolated, "_invoke", forbidden)
    for field in ("max_workers", "max_input_bytes", "max_output_bytes"):
        for limit in (-1, 0, True, 0.5):
            with pytest.raises(ValueError):
                isolated.Renderer(**{field: limit})
    for value in (True, 0, -2, "1", float("nan"), float("inf")):
        with pytest.raises(ValueError):
            isolated.render_pdf("", timeout=value)
    for assets in ({"a.png": "name"}, ["image"], {"x/y.png": b""}, {"t.txt": b"ok"},
                   {"logo.png": b"", "Logo.PNG": b""}, {f"{i}.svg": b"" for i in range(129)}):
        with pytest.raises((ValueError, TypeError)):
            isolated.render_pdf("", assets=assets)
    with pytest.raises(TypeError):
        isolated.render_pdf(b"test")
    with pytest.raises(TypeError):
        isolated.render_pdf("test", css=1)


def test_worker_exit_and_incomplete_response_release_the_slot(monkeypatch, tmp_path):
    renderer = isolated.Renderer(max_workers=1)
    script = tmp_path / "interrupted.py"
    with monkeypatch.context() as patch:
        patch.setattr(isolated, "_FILE", script)
        for rc, output in [(13, "%PDF-1.4\n%%EOF"), (0, "%PDF-1.4\nunfinished"), (0, "debug output")]:
            script.write_text(
                "import sys\nsys.stdin.buffer.read()\n"
                f"print({output!r})\nprint('private note', file=sys.stderr)\nraise SystemExit({rc})\n",
                encoding="utf-8",
            )
            with pytest.raises(isolated.RenderError) as caught:
                renderer.render_pdf("another private note")
            assert caught.value.code == "WORKER_FAILED"
            assert "private" not in str(caught.value)
    assert _text(renderer.render_pdf("<p>Recovered</p>")) == "Recovered"


def test_deadline_terminates_the_actual_interpreter_during_pipe_write(monkeypatch, tmp_path):
    renderer = isolated.Renderer(max_workers=1)
    script = tmp_path / "paused.py"
    pid = tmp_path / "child.txt"
    script.write_text(
        "from pathlib import Path\nimport time, os\n"
        "Path(__file__).with_name('child.txt').write_text(str(os.getpid()))\n"
        "time.sleep(30)\n", encoding="utf-8",
    )
    launched = []
    popen = isolated.subprocess.Popen

    def capture(*args, **kwargs):
        proc = popen(*args, **kwargs)
        launched.append(proc)
        return proc

    with monkeypatch.context() as patch:
        patch.setattr(isolated, "_FILE", script)
        patch.setattr(isolated.subprocess, "Popen", capture)
        start = time.monotonic()
        with pytest.raises(isolated.RenderError) as caught:
            # More than the pipe can hold. The child never reads stdin.
            renderer.render_pdf("a" * 4_000_000, timeout=3)
        assert caught.value.code == "TIMEOUT"
        assert time.monotonic() - start < 15
        (child,) = launched
        assert int(pid.read_text()) == child.pid
        assert child.returncode not in (0, None)
    assert _text(renderer.render_pdf("<p>Recovered</p>")) == "Recovered"


def test_busy_without_queueing(monkeypatch):
    renderer = isolated.Renderer(max_workers=1)
    entered, release = Event(), Event()
    invoke = isolated._invoke

    def pause(data, timeout):
        entered.set()
        assert release.wait(timeout=15)
        return invoke(data, timeout)

    monkeypatch.setattr(isolated, "_invoke", pause)
    with ThreadPoolExecutor(1) as pool:
        first = pool.submit(renderer.render_pdf, "<p>First</p>")
        try:
            assert entered.wait(timeout=10)
            with pytest.raises(isolated.RenderError) as caught:
                renderer.render_pdf("<p>Second</p>")
            assert caught.value.code == "BUSY"
        finally:
            release.set()
        assert _text(first.result()) == "First"
    assert _text(renderer.render_pdf("<p>Next</p>")) == "Next"


def test_four_calls_keep_separate_bundles_and_documents():
    ready = Barrier(4)
    renderer = isolated.Renderer(max_workers=4)

    def job(index):
        content = f'<p>Dispatch {index}</p><img src="seal.svg" width="24" height="24">'
        seal = (f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24">'
                f'<circle cx="12" cy="12" r="{index + 2}" fill="#992011"/></svg>').encode()
        ready.wait(timeout=15)
        pdf = renderer.render_pdf(content, assets={"seal.svg": seal}, timeout=20)
        bundle = AssetBundle()
        bundle.add_bytes("seal.svg", seal, "svg")
        engine = PdfEngine()
        engine.register_bundle(bundle)
        assert pdf == engine.render_pdf_bundled_assets(content)
        return _text(pdf)

    with ThreadPoolExecutor(4) as pool:
        assert list(pool.map(job, range(4))) == [f"Dispatch {n}" for n in range(4)]


def test_request_and_host_values_stay_out_of_worker_command(monkeypatch):
    marker = "synthetic-124-value"
    monkeypatch.setenv("APP_TEST_VALUE", marker)
    monkeypatch.setenv("PYTHONPATH", marker)
    popen = isolated.subprocess.Popen
    observed = []

    def capture(command, **kwargs):
        observed.append((command, kwargs["env"]))
        return popen(command, **kwargs)

    monkeypatch.setattr(isolated.subprocess, "Popen", capture)
    assert _text(isolated.render_pdf(f"<p>{marker}</p>")) == marker
    (invocation,) = observed
    assert "-I" in invocation[0]
    assert marker not in repr(invocation)
    assert "PYTHONPATH" not in invocation[1]


def test_unavailable_wheel_fails_closed(monkeypatch):
    command, env = isolated._command()
    # Without site-packages, the child cannot import Fullbleed.
    command.insert(1, "-S")
    monkeypatch.setattr(isolated, "_command", lambda: (command, env))
    with pytest.raises(isolated.RenderError) as caught:
        isolated.render_pdf("<p>Example</p>")
    assert caught.value.code == "WORKER_UNAVAILABLE"
