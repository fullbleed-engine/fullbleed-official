# Print HTML, Markdown and Word documents to PDF with one native command

`fullbleed-print` reads a local file or stdin and writes a PDF. The executable
includes Fullbleed 2.5.62, Inter, DM Serif Display, Bebas Neue and an editable
invoice. HTML and CSS work offline without a browser, Python or system fonts.
For Markdown, Word and OpenDocument files, install Pandoc as a local reader.

## Get the command

[Install with Homebrew or Scoop](https://docs.fullbleed.dev/guides/html-to-pdf-cli/#install-fullbleed-print) ·
[Use Docker](#print-html-with-docker) · [Try an itinerary](#print-a-six-stop-itinerary)

Download the 0.3.1 archive for your computer. The binaries are unsigned.
Compare the archive's SHA-256 with [SHA256SUMS](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/SHA256SUMS)
and extract it.

| System | Intel / AMD 64-bit | ARM64 |
| --- | --- | --- |
| Linux | [Linux x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-linux-x86_64.tar.gz) | [Linux arm64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-linux-arm64.tar.gz) |
| macOS | [macOS x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-macos-x86_64.tar.gz) | [macOS Apple silicon](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-macos-arm64.tar.gz) |
| Windows | [Windows x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-windows-x86_64.zip) | [Windows arm64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-windows-arm64.zip) |

Open a terminal in the extracted folder. On Windows use `.\fullbleed-print.exe`
in place of `./fullbleed-print`. To build from a source checkout, run
`cargo install --locked --path packages/fullbleed-print` from the repository
root and use `fullbleed-print` on your PATH. Run it without arguments for help.

### Save a PDF next to the source

Every binary archive includes `northstar.html`, an editable invoice with
its print CSS inside. Try it from the extracted folder.

```sh
./fullbleed-print northstar.html
```

Open `northstar.pdf` beside `northstar.html`. This also works
with paths containing spaces or multiple dots, such as `"Drafts/June.v2.html"`.
On Windows you can drop a single trusted HTML file onto `fullbleed-print.exe`
in File Explorer. Use a terminal to see the page count or any error message.

A second run leaves the original PDF in place. To revise the report, give
the new output a name. Save a preview to check the print layout.

```sh
./fullbleed-print northstar.html invoice-v2.pdf --preview invoice-pages
```

### Start with the included invoice

```sh
./fullbleed-print demo
```

Open `fullbleed-demo/invoice.pdf` and `fullbleed-demo/preview/page-1.png`.
Edit the customer in `fullbleed-demo/invoice.html` or change the colors in
`fullbleed-demo/invoice.css`. Print the revision with a one-page check.

```sh
./fullbleed-print fullbleed-demo/invoice.html revision.pdf --css fullbleed-demo/invoice.css --max-pages 1 --preview proof
```

### Print a six-stop itinerary

[Save ride-card.html](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/ride-card.html)
and edit the places or times. The HTML includes its own A5 print styles.
Print it from the folder containing the executable.

```sh
./fullbleed-print ride-card.html --max-pages 1 --preview ride-pages --dpi 144
```

[Inspect the PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/ride-card.pdf) ·
[View the preview](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/ride-card.png) ·
[Generate the stops from JSON in Python](https://docs.fullbleed.dev/guides/printable-itinerary/)

## Print HTML with Docker

Download the image archive for your Linux container platform.
Choose [x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-docker-x86_64.tar.gz)
or [ARM64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/fullbleed-print-0.3.1-docker-arm64.tar.gz)
and verify the archive against [SHA256SUMS](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/SHA256SUMS).
Load it once with [docker image load](https://docs.docker.com/reference/cli/docker/image/load/).
For ARM64, change `x86_64` to `arm64` on the first line.

```sh
docker image load -i fullbleed-print-0.3.1-docker-x86_64.tar.gz
docker run --rm --pull=never --network=none --read-only fullbleed-print:0.3.1 /examples/ride-card.html - > ride.pdf
docker run --rm --pull=never --network=none --read-only -i fullbleed-print:0.3.1 < report.html > report.pdf
```

The second command prints the included example. For the third, use a trusted
HTML file with inline CSS and embedded images. The default command reads HTML
from stdin and writes PDF bytes to stdout. No host folder is mounted. Use a
POSIX shell, leave the terminal flag `-t` off and use fresh output names.
Redirection can replace existing files, even on failure.

The image runs the same Linux binary as a non-root user. It contains the
executable with its embedded fonts, notices and two HTML examples. For
Markdown and Office input, use the native command with Pandoc.

## Turn a draft into a report

[Download the editable report](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/field-notes.zip)
or [open its PDF](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.3.1/activity.pdf).
Install [Pandoc](https://pandoc.org/installing.html), make sure `pandoc --version`
works in your terminal and extract the sample into the executable's folder.

```sh
./fullbleed-print activity.docx report.pdf --preview pages
./fullbleed-print activity.md notes.pdf
./fullbleed-print activity.odt handout.pdf --css handout.css
```

Use `--from markdown`, `--from docx`, `--from odt` or `--from html` to override
the file extension or read that format from stdin. When you omit the output, use a recognized
extension or specify `--from`. Stdin always needs a destination. With an explicit
destination, stdin and unrecognized extensions default to HTML. The file
and its converted HTML each have a 16 MiB
limit including your CSS.

- Markdown (`.md` or `.markdown`) uses Pandoc 3.3 or newer. Keep local images
  beside the document or use relative paths. Remote image URLs are rejected.
  Raw HTML is disabled in this reader. Use HTML input for hand-written markup.
- Word (`.docx`) and OpenDocument (`.odt`) need Pandoc 3.6 or newer with its
  data files bundled. Use embedded images. For legacy `.doc` files, save as
  DOCX first.
- Pandoc reads the content and Fullbleed lays it out again. Headings, tables
  and images can move. Word page breaks, headers and exact page geometry
  may change. Check the previews before sharing.
- Print styles start with [manuscript.css](https://github.com/fullbleed-engine/fullbleed-official/blob/fullbleed-print-v0.3.1/packages/fullbleed-print/assets/manuscript.css).
  Add `--css FILE` to override those rules. Pandoc warnings stop the export.

## Use in scripts

```sh
printf '%s\n' '<h1>Receipt 1042</h1><p>Paid in full.</p>' | ./fullbleed-print - receipt.pdf
./fullbleed-print statement.html - --css print.css | your-pdf-consumer
```

Use `-` for stdin or binary stdout. Diagnostics go to stderr. Use a file path
for output in Windows PowerShell to preserve binary data. The command refuses
to send a PDF directly to a terminal. Shell redirection can overwrite files
before the command starts.

- **Trusted documents only.** HTML can read local images. Relative image paths
  start in the HTML file's directory or the working directory for stdin.
  Pass command-line paths relative to your working directory. Use static HTML
  and print CSS. The command does not visit websites or run JavaScript.
- **Styling.** Repeat `--css FILE` to append stylesheets in order. HTML and CSS
  must be UTF-8 and total at most 16 MiB. Use `@page` to set size and margins.
- **Fonts.** Repeat `--font FILE` to register .ttf or .otf files with distinct
  filenames, up to 64 MiB total. Select the family in CSS. Missing glyphs
  reported by the engine stop the export.
- **Limits.** `--max-pages N` checks the result after layout, before writing
  the PDF. The default is 1000, with a range of 1 to 10000. This does not cap
  memory or render time.
- **Proofs.** `--preview DIR` renders a PNG per page from the saved PDF. Use
  `--dpi 144` for larger proofs. The default is 96, with a range of 36 to 300.
  Use a file destination for the PDF. A failed preview can leave the PDF and
  partial previews on disk.
- **Outputs.** Use new file and directory names with existing parents.
  Exit 0 means success, 1 means a render or I/O error, and 2 means invalid
  arguments. Check the exit status before sending a document.

Run `./fullbleed-print --help` for all options or `--licenses` for notices.
For template variables, tagged PDF and batch jobs see the
[Fullbleed documentation](https://docs.fullbleed.dev/).
