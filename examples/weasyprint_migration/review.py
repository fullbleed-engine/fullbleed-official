# /// script
# requires-python = ">=3.10"
# dependencies = ["fullbleed==2.5.53", "pypdfium2==5.14.0", "Pillow==12.3.0"]
# ///
"""Compare a reference PDF with a Fullbleed render or a second PDF, locally.

Only use trusted files. The report contains rendered document content.
The optional comparison dependencies belong to this example, not the engine.
"""
from __future__ import annotations

import argparse
import base64
from collections import Counter
from contextlib import closing
from difflib import unified_diff
from hashlib import sha256
from importlib import metadata, resources
from io import BytesIO
import json
import math
import os
from pathlib import Path
import tempfile
import unicodedata

import fullbleed
from PIL import Image, ImageChops, ImageOps
import pypdfium2 as pdfium


def render_html(source: Path, css: Path | None, fonts: list[Path]) -> tuple[bytes, list]:
    source = source.resolve(strict=True)
    html = source.read_text(encoding="utf-8-sig")
    rules = css.read_text(encoding="utf-8-sig") if css else ""
    files = [str(f.resolve(strict=True)) for f in fonts]
    if not files:
        files.append(str(resources.files("fullbleed_assets") / "fonts" / "NotoSans-Regular.ttf"))
    engine = fullbleed.PdfEngine(font_files=files)
    # Resolve local assets relative to the template in this standalone process.
    previous = Path.cwd()
    try:
        os.chdir(source.parent)
        return engine.render_pdf_with_glyph_report(html, rules)
    finally:
        os.chdir(previous)


def marker_status(text, bitmap, image: Image.Image, phrase: str) -> str:
    """Look for an on-page match whose text rectangle has some variation."""
    position = bitmap.get_posconv(text.page)
    status = "missing"
    with closing(text.search(phrase, match_case=True)) as search:
        while hit := search.get_next():
            if status == "missing":
                status = "outside page"
            for i in range(text.count_rects(*hit)):
                left, bottom, right, top = text.get_rect(i)
                x1, y1 = position.to_bitmap(left, top)
                x2, y2 = position.to_bitmap(right, bottom)
                x1, x2 = sorted((x1, x2))
                y1, y2 = sorted((y1, y2))
                box = max(x1, 0), max(y1, 0), min(x2, image.width), min(y2, image.height)
                if box[0] < box[2] and box[1] < box[3]:
                    # A rule or patterned background can also supply contrast.
                    if any(lo < hi for lo, hi in image.crop(box).getextrema()):
                        return "contrast found"
                    status = "flat background"
    return status


def read_page(document, index, dpi, markers):
    if index >= len(document):
        return None, "", None
    with closing(document[index]) as page:
        size = page.get_size()
        scale = dpi / 72
        pixels = [math.ceil(d * scale) for d in size]
        if min(pixels) <= 0 or math.prod(pixels) > 16_000_000:
            raise ValueError(f"Page {index + 1} has invalid dimensions or exceeds 16 MP. Lower --dpi.")
        with closing(page.get_textpage()) as text, closing(page.render(scale=scale)) as bitmap:
            image = bitmap.to_pil().convert("RGB")
            contents = unicodedata.normalize("NFC", text.get_text_bounded())
            checks = [marker_status(text, bitmap, image, m) for m in markers]
            return image, contents, {"points": list(size), "markers": checks}


def png(image):
    if image is None:
        return None
    data = BytesIO()
    image.save(data, format="PNG")
    return base64.b64encode(data.getvalue()).decode("ascii")


def difference(a, b):
    """Mark every differing RGB pixel, using the original canvas size."""
    red, green, blue = ImageChops.difference(a, b).split()
    mask = ImageChops.lighter(red, ImageChops.lighter(green, blue)).point([0] + [255] * 255)
    count = mask.histogram()[255]
    muted = ImageOps.colorize(b.convert("L"), "#9ca7ac", "#ffffff")
    muted.paste("#cb3a22", (0, 0, b.width, b.height), mask)
    return muted, count


def describe(left, right, max_diff):
    a, old, before = left
    b, new, after = right
    row = dict(before=before, after=after, changed_pixels=None, pixels=None,
               same_text=None, reasons=[])
    issues = row["reasons"]
    mask = None
    excerpt = []
    if before is None:
        issues.append("Extra page")
    elif after is None:
        issues.append("Missing page")
    else:
        if any(abs(x - y) > 0.01 for x, y in zip(before["points"], after["points"])):
            issues.append("Page dimensions changed")
        row["same_text"] = old.split() == new.split()
        if not row["same_text"]:
            issues.append("Extracted text changed")
            # Limit the excerpt, never the actual comparison.
            delta = unified_diff(lines(old), lines(new), n=0, lineterm="")
            next(delta, None)
            next(delta, None)
            for line in delta:
                if line.startswith("@@"):
                    continue
                excerpt.append(line[0] + " " + line[1:181])
                if len(excerpt) == 10:
                    break
        elif not new.strip():
            issues.append("No extractable text")
        if a.size == b.size:
            mask, count = difference(a, b)
            row.update(changed_pixels=count, pixels=a.width * a.height)
            if max_diff is not None and count * 100 > max_diff * row["pixels"]:
                issues.append("Pixel difference exceeds limit")
        else:
            issues.append("Raster sizes differ")
    if after:
        for i, status in enumerate(after["markers"]):
            if status != "contrast found":
                issues.append(f"Candidate marker {i + 1} / {status}")
    return row, dict(images=[png(a), png(b), png(mask)], excerpt=excerpt)


def lines(text):
    return [" ".join(line.split()) for line in text.splitlines() if line.strip()]


def unique_lines(pages):
    """Only suggest a destination if the complete line occurs exactly once."""
    counts = Counter(line for page in pages for line in page)
    return {line: i for i, page in enumerate(pages, 1) for line in page if counts[line] == 1}


def compare(before, after, *, dpi=96, markers=(), max_diff=None):
    rows, views = [], []
    before_lines, after_lines = [], []
    with pdfium.PdfDocument(before) as old, pdfium.PdfDocument(after) as new:
        counts = [len(old), len(new)]
        if not all(counts):
            raise ValueError("Both documents must have at least one page")
        for i in range(max(counts)):
            left = read_page(old, i, dpi, markers)
            right = read_page(new, i, dpi, markers)
            before_lines.append(lines(left[1]))
            after_lines.append(lines(right[1]))
            row, view = describe(left, right, max_diff)
            rows.append(dict(page=i + 1, **row))
            views.append(view)
    dest = unique_lines(after_lines)
    for line, source in unique_lines(before_lines).items():
        target = dest.get(line)
        if target and source != target:
            for index, other in ((source, target), (target, source)):
                row = rows[index - 1]
                row["moved_lines"] = row.get("moved_lines", 0) + 1
                if row["moved_lines"] <= 3:
                    views[index - 1].setdefault("moves", []).append([source, target, line[:140], other])
    return dict(page_counts=counts, pages=rows, dpi=dpi, max_diff=max_diff), views


def run(args):
    reference = args.baseline.read_bytes()
    missing = []
    if args.html:
        candidate, missing = render_html(args.html, args.css, args.font)
    else:
        candidate = args.pdf.read_bytes()
    report, images = compare(reference, candidate, dpi=args.dpi, markers=args.require_each,
                             max_diff=args.max_diff)
    report["missing_codepoints"] = sorted({f"U+{m['codepoint']:04X}" for m in missing}) if args.html else None
    report["ok"] = not (missing or any(page["reasons"] for page in report["pages"]))
    report["sha256"] = [sha256(data).hexdigest() for data in (reference, candidate)]
    report["versions"] = {name: metadata.version(name) for name in ("fullbleed", "pypdfium2", "Pillow")}
    report["rendered_html"] = bool(args.html)
    payload = dict(report, views=images, markers=args.require_each,
                   names=[args.baseline.name, (args.html or args.pdf).name])
    # The JSON lives inside an inert script element. Never let document content
    # terminate that element. The viewer uses textContent for all dynamic text.
    encoded = json.dumps(payload, ensure_ascii=True).replace("<", r"\u003c")
    html = VIEWER.replace("__DATA__", encoded)
    if args.out:
        out = args.out
        out.mkdir(parents=True, exist_ok=False)
    else:
        out = Path(tempfile.mkdtemp(prefix="pdf-review-", dir=Path.cwd()))
    if args.html:
        (out / "candidate.pdf").write_bytes(candidate)
    (out / "review.html").write_text(html, encoding="utf-8")
    (out / "checks.json").write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print(f"Reference {report['page_counts'][0]} pages, candidate {report['page_counts'][1]} pages")
    for p in report["pages"]:
        reason = ", ".join(p["reasons"]) or "Text and page checks passed"
        delta = f"{100 * p['changed_pixels'] / p['pixels']:.2f}% pixels changed" if p["pixels"] else "no pixel comparison"
        print(f"Page {p['page']}  {reason}  ({delta})")
    if missing:
        print("Missing glyphs", *report["missing_codepoints"])
    print("Open", (out / "review.html").resolve())
    return 0 if report["ok"] else 1


def main(argv=None):
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("baseline", type=Path, help="Existing reference PDF")
    choice = cli.add_mutually_exclusive_group(required=True)
    choice.add_argument("--html", type=Path, help="Trusted UTF-8 template to render with Fullbleed")
    choice.add_argument("--pdf", type=Path, help="Already-rendered candidate PDF")
    cli.add_argument("--css", type=Path, help="Additional UTF-8 stylesheet for --html")
    cli.add_argument("--font", action="append", type=Path, default=[],
                     help="Font file for --html. Repeat for each face. Defaults to bundled Noto Sans Regular.")
    cli.add_argument("--require-each", action="append", default=[], metavar="TEXT",
                     help="Check for matching text and contrast on every candidate page. Repeatable.")
    cli.add_argument("--dpi", type=int, default=96, help="Raster resolution in dots per inch")
    cli.add_argument("--max-diff", type=float, metavar="PERCENT",
                     help="Fail above this percentage of changed RGB pixels on any page")
    cli.add_argument("--out", type=Path, help="New output directory. Defaults to a fresh pdf-review-* directory.")
    args = cli.parse_args(argv)
    if args.pdf and (args.css or args.font):
        cli.error("--css and --font require --html")
    if any(not text.strip() or "\0" in text for text in args.require_each):
        cli.error("--require-each needs nonempty text")
    if not 1 <= args.dpi <= 600 or (args.max_diff is not None and not 0 <= args.max_diff <= 100):
        cli.error("Use 1 to 600 dpi and a percentage between 0 and 100.")
    try:
        return run(args)
    except (OSError, ValueError, RuntimeError, pdfium.PdfiumError) as error:
        cli.error(str(error))


VIEWER = r"""<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">
<title>PDF comparison | Fullbleed</title>
<style>
*{box-sizing:border-box}
:root{--ink:#142f2f;--muted:#536666;--line:#cbd3cf;--paper:#fafaf7;--rust:#96351c}
body{color:var(--ink);background:var(--paper);margin:0;font:15px/1.5 system-ui,sans-serif}
header{border-bottom:1px solid var(--line);padding:14px 0}
.wrap{width:min(1160px,94%);margin:auto}
.bar,.brand,nav,.modes,.labels,.title,.move{display:flex;align-items:center;gap:10px;flex-wrap:wrap}
.bar,.title{justify-content:space-between}
.brand{font-weight:750;font-size:17px;letter-spacing:-.5px}
small,.fine,footer{color:var(--muted);font-size:13px}
.title{padding:25px 0 19px;gap:12px}
h1{font:normal clamp(31px,4vw,48px)/1.1 Georgia,serif;letter-spacing:-1.5px;margin:0}
h2{font-size:15px;margin:0}
p{margin:4px 0}
button,select{font:600 14px system-ui;background:transparent;color:inherit;padding:10px 14px;border:1px solid #a8b7b2;border-radius:5px;cursor:pointer;min-height:42px}
button:hover,select:hover{background:#e1eae6}
button[aria-pressed=true]{background:var(--ink);color:white;border-color:var(--ink)}
button:disabled{opacity:.4;cursor:default}
button:focus-visible,select:focus-visible,input:focus-visible,summary:focus-visible{outline:3px solid #ce511e;outline-offset:3px}
[hidden]{display:none!important}
nav{gap:6px}
nav button{padding:8px 13px;font-size:18px}
.flag{border-left:4px solid #197455;background:#e5f1e9;padding:12px 16px;margin-bottom:18px}
.flag.warn{background:#ffebdc;border-color:#c34b23;color:#782e1a}
details{margin:6px 0}
summary{font-weight:600;cursor:pointer}
pre{white-space:pre-wrap;overflow-wrap:anywhere;margin:8px 0;font-size:14px}
#excerpt span{display:block;padding:2px 8px;background:#fff9ee}
#excerpt .add{background:#e4f5eb;color:#185044}
#excerpt .cut{color:#8d2f18}
.modes{gap:4px}
#pct{font-variant-numeric:tabular-nums;font-size:14px}
#slide{margin:13px 0 5px;justify-content:center;font-size:14px}
input{accent-color:var(--rust);width:min(60%,460px)}
.labels{margin:16px 0 9px;align-items:flex-start}
.labels>div{flex:1 1 0;min-width:0;overflow-wrap:anywhere}
.labels span{font:600 11px system-ui;letter-spacing:1.2px;color:var(--muted);display:block;margin-bottom:3px}
.labels strong{font-size:15px;font-weight:650}
.labels small{display:block}
#desk{background:#e5e9e5;border:1px solid var(--line);border-radius:6px;padding:18px;overflow:auto}
#pages{display:grid;gap:16px;grid-template-columns:repeat(2,minmax(0,1fr));margin:auto}
#pages.solo{display:block;width:min(100%,710px);position:relative}
img{display:block;width:100%;height:auto;background:white}
#pages img{box-shadow:0 1px 6px #10261b20}
#pages.zoom{width:170%}
#pages.solo.zoom{width:max(130%,960px)}
#moves button{font-size:13px;text-align:left;color:inherit;border:0;padding:5px 0;min-height:32px;text-decoration:underline;display:block;overflow-wrap:anywhere}
#more{overflow-wrap:anywhere}
#pages.wipe #right{position:absolute;left:0;top:0;clip-path:inset(0 0 0 var(--split))}
#line{position:absolute;left:var(--split);width:2px;background:#ce511e;top:0;bottom:0;pointer-events:none}
.blank{padding:35px 8px;text-align:center;border:1px dashed #839993;color:var(--muted)}
footer{padding:20px 0 40px;max-width:78ch}
@media(max-width:620px){
 .title{padding:16px 0}header{padding:10px 0}.brand{font-size:15px}.wrap{width:92%}
 .bar{gap:8px}button,select{padding:8px;font-size:13px}.modes{gap:3px}
 #desk{padding:6px}#pages{gap:6px}#pages.zoom{width:280%}
 .flag{padding:10px;font-size:14px}.labels strong{font-size:13px}#slide{font-size:12px}
}
</style>
</head>
<body>
<header><div class="bar wrap">
<div class="brand"><svg aria-hidden="true" width="24" height="24" viewBox="0 0 24 24">
<path d="M2 7V2H7 M17 2H22V7 M22 17V22H17 M7 22H2V17" fill="none" stroke="currentColor" stroke-width="2"/>
<path fill="#c34b23" d="M6 6h12v12h-7v-5H6z"/></svg>Fullbleed</div><small id="meta"></small></div></header>
<main class="wrap">
<div class="title"><div><h1>PDF comparison</h1><p id="summary" class="fine"></p></div>
<nav aria-label="Page"><button id="prev" aria-label="Previous page">&#8592;</button>
<select id="which" aria-label="Choose page"></select>
<button id="next" aria-label="Next page">&#8594;</button></nav></div>
<div class="flag" id="notice" aria-live="polite">
<h2 id="status"></h2><p id="more"></p><div id="moves"></div>
<details id="details" open><summary>Text changes <small> &nbsp; − reference &nbsp; + candidate</small></summary><pre id="excerpt"></pre></details>
</div>
<div class="bar">
<div class="modes" role="group" aria-label="Display">
<button id="pair">Side by side</button><button id="wipe">Wipe</button><button id="diff">Changes</button>
<button id="zoom" aria-pressed="false">Zoom</button></div>
<span id="pct"></span></div>
<div class="move" id="slide"><label for="amount">Reference</label><input type="range" id="amount" aria-label="Reference width" min="0" max="100" value="50"><label for="amount">Candidate</label></div>
<div class="labels"><div><span>REFERENCE</span><strong id="name0"></strong><small id="dims0"></small></div>
<div><span>CANDIDATE</span><strong id="name1"></strong><small id="dims1"></small></div></div>
<div id="desk" tabindex="0" aria-label="Page previews">
<div id="pages">
<img id="left" alt="Reference page"><div class="blank" id="noLeft">No reference page</div>
<img id="right" alt="Candidate page"><div class="blank" id="noRight">No candidate page</div>
<img id="changes" alt="Different pixels highlighted in red"><div id="line" hidden></div>
</div></div>
<footer>
<p id="markerNote"></p>
<p>Text comparison collapses whitespace. The Changes view marks different RGB pixels in red at the selected resolution.
Different font rendering can change pixels without changing words. Inspect the pages before accepting a template.</p>
<p id="version"></p></footer>
</main>
<script id="data" type="application/json">__DATA__</script>
<script>
'use strict';
const data=JSON.parse(document.getElementById('data').textContent);
const el=id=>document.getElementById(id);
const set=(id,value)=>{el(id).textContent=value};
const modes=['pair','wipe','diff'];
let current=0, mode='pair', zoom=false;
const flags=data.pages.filter(row=>row.reasons.length).length;
set('meta',data.dpi+' dpi  /  Local report');
set('version',Object.entries(data.versions).filter(([k])=>k!=='fullbleed'||data.rendered_html).map(([k,v])=>k+' '+v).join('   ·   '));
set('summary',data.page_counts.join(' → ')+' pages   ·   '+flags+' flagged'+(data.max_diff===null?'   ·   Pixels for review':'   ·   Pixel limit '+data.max_diff+'%'));
if(data.markers.length)set('markerNote','Marker checks look for case-sensitive text and some contrast in its rectangle. Other marks can supply contrast. Verify actual legibility on the page.');
data.pages.forEach((p,i)=>el('which').add(new Option('Page '+p.page+' of '+data.pages.length+(p.reasons.length?' *':''),i)));
function view(){
 const mask=data.views[current].images[2];
 if(!mask)mode='pair';
 modes.forEach(k=>{
   el(k).setAttribute('aria-pressed',String(k===mode));
   el(k).disabled=k!=='pair'&&!mask;
 });
 el('zoom').setAttribute('aria-pressed',String(zoom));
 el('pages').className=mode+(mode==='pair'?'':' solo')+(zoom?' zoom':'');
 el('line').hidden=el('slide').hidden=mode!=='wipe';
 el('changes').hidden=mode!=='diff';
 el('left').hidden=mode==='diff'||!data.pages[current].before;
 el('right').hidden=mode==='diff'||!data.pages[current].after;
 el('noLeft').hidden=!!data.pages[current].before;
 el('noRight').hidden=!!data.pages[current].after;
 el('pages').style.setProperty('--split',el('amount').value+'%');
}
function draw(){
 const p=data.pages[current], v=data.views[current];
 el('which').value=current;
 el('prev').disabled=current===0;
 el('next').disabled=current===data.pages.length-1;
 const reasons=p.reasons.slice();
 if(data.missing_codepoints?.length)reasons.push('Document has missing glyphs ('+data.missing_codepoints.join(', ')+')');
 el('notice').classList.toggle('warn',!!reasons.length);
 set('status','Page '+p.page+'   /   '+(reasons.join(' · ')||'Text and page checks passed'));
 const notes=data.markers.map((m,i)=>'Marker '+(i+1)+' “'+m+'”  ·  '+(p.after?.markers[i]||'no page'));
 if(!v.images[2])notes.push('Wipe and Changes need two equal-sized images.');
 set('more',notes.join('   /   '));
 el('moves').replaceChildren();
 for(const [from,to,text,other] of v.moves||[]){
   const button=document.createElement('button');
   button.textContent='Page '+from+' → '+to+'   /   '+text;
   button.setAttribute('aria-label','Go to page '+other+' for the line '+text);
   button.onclick=()=>{current=other-1;draw();el('which').focus()};
   el('moves').append(button);
 }
 el('details').hidden=!v.excerpt.length;
 el('excerpt').replaceChildren();
 v.excerpt.forEach(line=>{
   const item=document.createElement('span');
   item.className=line.startsWith('+')?'add':'cut';
   item.textContent=line;
   el('excerpt').append(item);
 });
 set('pct',p.pixels?(100*p.changed_pixels/p.pixels).toFixed(2)+'% of pixels changed':'No pixel comparison');
 ['left','right','changes'].forEach((name,i)=>{
   if(v.images[i])el(name).src='data:image/png;base64,'+v.images[i];
   else el(name).removeAttribute('src');
 });
 [p.before,p.after].forEach((doc,i)=>{
   set('name'+i,data.names[i]);
   set('dims'+i,doc?doc.points.map(p=>p.toFixed(2)).join(' × ')+' pt':'Page absent');
 });
 el('desk').scrollLeft=0;
 view();
}
modes.forEach(k=>el(k).onclick=()=>{mode=k;view()});
el('amount').oninput=view;
el('zoom').onclick=()=>{zoom=!zoom;view()};
el('prev').onclick=()=>{current--;draw()};
el('next').onclick=()=>{current++;draw()};
el('which').onchange=e=>{current=Number(e.target.value);draw()};
draw();
</script></body></html>"""


if __name__ == "__main__":
    raise SystemExit(main())
