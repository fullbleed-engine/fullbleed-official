# Print HTML and CSS to PDF with one native command

`fullbleed-print` reads a local file or stdin and writes a PDF. The executable
includes Fullbleed 2.5.56, Inter, DM Serif Display, Bebas Neue and an editable
invoice. It runs offline without a browser, Python or system fonts.

## Try the invoice

Download the 0.1.0 archive for your computer. The binaries are unsigned.
Compare the archive's SHA-256 with [SHA256SUMS](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/SHA256SUMS)
and extract it.

| System | Intel / AMD 64-bit | ARM64 |
| --- | --- | --- |
| Linux | [Linux x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-linux-x86_64.tar.gz) | [Linux arm64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-linux-arm64.tar.gz) |
| macOS | [macOS x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-macos-x86_64.tar.gz) | [macOS Apple silicon](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-macos-arm64.tar.gz) |
| Windows | [Windows x86_64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-windows-x86_64.zip) | [Windows arm64](https://github.com/fullbleed-engine/fullbleed-official/releases/download/fullbleed-print-v0.1.0/fullbleed-print-0.1.0-windows-arm64.zip) |

Open a terminal in the extracted folder. On Windows use `.\fullbleed-print.exe`
in place of `./fullbleed-print`. To build from a source checkout, run
`cargo install --locked --path packages/fullbleed-print` from the repository
root and use `fullbleed-print` on your PATH.

```sh
./fullbleed-print demo
```

Open `fullbleed-demo/invoice.pdf` and `fullbleed-demo/preview/page-1.png`.
Edit the customer in `fullbleed-demo/invoice.html` or change the colors in
`fullbleed-demo/invoice.css`. Print the revision with a one-page check.

```sh
./fullbleed-print fullbleed-demo/invoice.html revision.pdf --css fullbleed-demo/invoice.css --max-pages 1 --preview proof
```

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
