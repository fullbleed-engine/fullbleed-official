# Generate a PDF in a separate Python process

A print shop has two jobs in flight. Both documents refer to `proof.svg`.
*Last Light* needs the red sunset on the right. *High Summer* needs the gold
sun on the left. Each call to `render_pdf` starts a fresh Python process
and sends just that job's HTML, CSS, artwork and font through a pipe.

## Run the print shop

Use Python 3.10 or later in a virtual environment. In the downloaded
project, run these commands from the directory containing `press.py` and
`fullbleed_worker.py`.

```sh
python -m pip install fullbleed==2.5.66
python press.py proof
```

For a repository checkout, copy
[`python/fullbleed/isolated.py`](../../python/fullbleed/isolated.py) beside
`press.py` as `fullbleed_worker.py` before running the commands. If you have
built and installed a wheel from this source tree, the script can use its
`fullbleed.isolated` module directly. The 2.5.66 wheel needs the standalone file.

Open `proof/press-341.pdf` and `proof/press-342.pdf`. Compare the artwork,
ink names and pull lists. The shop pulls 130 sheets for the first job and 85
for the second, including ten setup sheets each. Edit `JOBS` in
[`press.py`](press.py) and choose a new output directory for each run.

## Use it in an application

Keep one renderer per service process. This example lets two requests run at
once. A third gets `BUSY` immediately and can retry later. Each request has
five seconds of worker time.

```python
from fullbleed_worker import Renderer, RenderError

renderer = Renderer(max_workers=2, max_input_bytes=2_000_000, max_output_bytes=4_000_000)

def build_pdf(html, css, logo):
    try:
        return renderer.render_pdf(html, css, assets={"logo.png": logo}, timeout=5)
    except RenderError as exc:
        if exc.code == "BUSY":
            raise RuntimeError("Try again when a print slot is free.") from exc
        raise
```

For one-off jobs, `from fullbleed_worker import render_pdf` gives you the
same method with four shared slots. The defaults are 8 MiB of input, 16 MiB
of PDF output and ten seconds per worker. The input limit counts UTF-8 HTML
and CSS, filenames and asset bytes. Send at most 128 uniquely named PNG,
JPEG, SVG, TTF or OTF assets. Use short ASCII filenames without directories.
Only supply files the current document is allowed to use.

| Error code | What to do |
| --- | --- |
| `BUSY` | Retry later or reduce concurrent calls. |
| `TIMEOUT` | The worker was stopped. Simplify the job or adjust the time limit. |
| `INPUT_TOO_LARGE` | Shorten the source or reduce the asset bytes. |
| `OUTPUT_TOO_LARGE` | The worker discarded the PDF. Reduce the print run or artwork size. |
| `ASSET_FILESYSTEM_BLOCKED` | Pass the missing image as bytes or a data URI. |
| `RENDER_FAILED` | Check the document and supplied fonts and images. |
| `WORKER_UNAVAILABLE` | Check that `python -I -c "import fullbleed"` succeeds in your environment. |
| `WORKER_FAILED` | The process stopped or produced an incomplete response. Inspect the host before retrying. |

The timeout starts after process creation. Input preparation, startup and
cleanup can add time. Output size is checked after rendering, so it cannot
limit peak memory. Process isolation adds startup cost on every call. For
trusted jobs that can share an engine, see the
[threaded example](../../docs/python-concurrency.md).

The worker uses Fullbleed's bundled-image policy even when no assets are
supplied. Ordinary `PdfEngine.render_pdf` calls can still read local images.
Escape user text in templates. The worker does not sandbox arbitrary HTML,
sanitize links, or enforce OS memory and CPU quotas. Use a separate,
resource-limited environment with appropriate permissions for untrusted input.
