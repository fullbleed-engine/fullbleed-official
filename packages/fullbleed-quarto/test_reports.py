# SPDX-License-Identifier: MIT
"""Exercise the post-render hook separately from the Quarto process."""

from contextlib import redirect_stdout
from io import StringIO
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from _extensions.fullbleed import print_report as hook

HEAD = '<html lang="en"><head><meta name="fullbleed-format" content="report-v1">'
GOOD = HEAD + "<title>Station 9</title></head><body>Done</body></html>"


class ReportTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.out = Path(tmp.name).resolve() / "A report"
        self.out.mkdir()
        self.src = self.out / "west.html"
        self.pdf = self.src.with_suffix(".pdf")
        self.src.write_text(GOOD, encoding="utf-8")
        env = patch.dict(os.environ, {
            "QUARTO_PROJECT_OUTPUT_DIR": str(self.out),
            "QUARTO_PROJECT_OUTPUT_FILES": str(self.src),
            "QUARTO_PROJECT_SCRIPT_QUIET": "1",
        })
        env.start()
        self.addCleanup(env.stop)
        os.environ.pop("QUARTO_USE_FILE_FOR_PROJECT_OUTPUT_FILES", None)

    def test_title_language_and_entities(self):
        meta = hook.Report(GOOD.replace("Station 9", "Map &amp; key"))
        self.assertEqual((meta.enabled, meta.title, meta.lang), (True, "Map & key", "en"))

    def test_repeated_render_and_quiet(self):
        with redirect_stdout(StringIO()) as log:
            hook.print_reports()
            before = self.pdf.read_bytes()
            hook.print_reports()
        self.assertEqual(before, self.pdf.read_bytes())
        self.assertTrue(before.startswith(b"%PDF-"))
        self.assertEqual(log.getvalue(), "")

    def test_script_requires_a_quarto_render(self):
        del os.environ["QUARTO_PROJECT_OUTPUT_FILES"]
        with self.assertRaisesRegex(ValueError, "quarto render"):
            hook.print_reports()

    def test_unrelated_html_and_old_files(self):
        extra = self.out / "stale.html"
        extra.write_text(GOOD, encoding="utf-8")
        self.src.write_text("<h1>Ordinary HTML</h1>", encoding="utf-8")
        hook.print_reports()
        self.assertFalse(list(self.out.glob("*.pdf")))

    def test_output_manifest_and_unicode(self):
        other = self.out / "Été à Paris.html"
        other.write_text(GOOD, encoding="utf-8")
        path = self.out / "list.txt"
        path.write_text(f"{self.src}\n{other}\n", encoding="utf-8")
        os.environ["QUARTO_USE_FILE_FOR_PROJECT_OUTPUT_FILES"] = str(path)
        hook.print_reports()
        self.assertEqual(other.with_suffix(".pdf").read_bytes(), self.pdf.read_bytes())

    def test_different_pdf_format_cannot_be_overwritten(self):
        self.pdf.write_bytes(b"other format")
        os.environ["QUARTO_PROJECT_OUTPUT_FILES"] += "\n" + str(self.pdf)
        with self.assertRaisesRegex(ValueError, "another output"):
            hook.print_reports()
        self.assertEqual(self.pdf.read_bytes(), b"other format")

    def test_unsupported_media_and_stylesheets(self):
        for tag in ['<img src="plot.png">', '<img src="data:image/webp;base64,abc">',
                    '<link rel="stylesheet" href="paper.css">', "<canvas>", "<iframe>"]:
            with self.subTest(tag=tag):
                self.assertTrue(hook.Report(HEAD + tag).problems)
        self.assertFalse(hook.Report(HEAD + '<img src="data:image/png;base64,abc">').problems)

    def test_output_must_be_inside_output_directory(self):
        os.environ["QUARTO_PROJECT_OUTPUT_FILES"] = str(self.out.parent / "other.html")
        with self.assertRaisesRegex(ValueError, "unexpected output"):
            hook.print_reports()

    def test_bad_next_file_leaves_last_pdf_and_no_staging_files(self):
        self.pdf.write_bytes(b"first version")
        other = self.out / "x.html"
        other.write_text(HEAD + '<img src="missing.png">', encoding="utf-8")
        os.environ["QUARTO_PROJECT_OUTPUT_FILES"] += "\n" + str(other)
        with self.assertRaisesRegex(ValueError, "x.html"):
            hook.print_reports()
        self.assertFalse(list(self.out.glob("*.tmp")))
        self.assertEqual(self.pdf.read_bytes(), b"first version")
        self.assertFalse(other.with_suffix(".pdf").exists())

    def test_missing_glyph_identifies_the_code_point(self):
        self.src.write_text(GOOD.replace("Done", "\u6539"), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, r"U\+6539"):
            hook.print_reports()
        self.assertFalse(self.pdf.exists())


if __name__ == "__main__":
    unittest.main()
