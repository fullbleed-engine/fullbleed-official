# SPDX-License-Identifier: MIT
"""Offline tests for the release checks. Run with python -m unittest tools.pypi_upload_tests."""

from contextlib import redirect_stdout
import hashlib
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from urllib.error import HTTPError

from tools import prepare_pypi_upload as upload


class UploadTests(unittest.TestCase):
    def setUp(self):
        self.contents = b"published"
        self.tag = "v2.5.56"
        self.name = "fullbleed-2.5.56-cp310-abi3-win_amd64.whl"
        self.source = "fullbleed-2.5.56.tar.gz"
        self.entry = {
            "size": len(self.contents),
            "sha256": hashlib.sha256(self.contents).hexdigest(),
        }
        self.manifest = {"files": {self.name: self.entry, self.source: self.entry}}
        self.record = {
            "filename": self.name,
            "size": self.entry["size"],
            "digests": {"sha256": self.entry["sha256"]},
            "yanked": False,
        }

    def test_reviewed_manifest_covers_the_complete_build(self):
        manifest = json.loads((upload.MANIFESTS / "2.5.56-python.json").read_bytes())
        self.assertEqual(manifest["tag"], self.tag)
        self.assertEqual(len(manifest["files"]), 16)
        self.assertEqual(sum(item["size"] for item in manifest["files"].values()), 129859871)
        self.assertIn(self.source, manifest["files"])
        self.assertIn(self.name, manifest["files"])

    def test_stable_patch_keeps_the_full_python_platform_set(self):
        previous = json.loads((upload.MANIFESTS / "2.5.65-python.json").read_bytes())
        release = json.loads((upload.MANIFESTS / "2.5.66-python.json").read_bytes())
        self.assertIs(release["allow_initial_upload"], True)
        self.assertEqual(release["tag"], "v2.5.66")
        self.assertEqual(release["run_id"], 52405098829)
        files = upload.reviewed_files(release, "2.5.66")
        self.assertEqual(set(files), {
            name.replace("2.5.65", "2.5.66") for name in previous["files"]
        })
        self.assertEqual(sum(item["size"] for item in files.values()), 120217354)

    def test_reviewed_initial_upload_includes_supplemental_wheel(self):
        release = json.loads((upload.MANIFESTS / "2.5.65-python.json").read_bytes())
        self.assertIs(release["allow_initial_upload"], True)
        self.assertEqual(release["tag"], "v2.5.65")
        self.assertEqual(release["run_id"], 52102991786)
        files = release["files"]
        self.assertEqual(len(files), 17)
        self.assertEqual(sum(f["size"] for f in files.values()), 138236019)
        self.assertIn("fullbleed-2.5.65.tar.gz", files)
        riscv = "fullbleed-2.5.65-cp310-abi3-manylinux_2_39_riscv64.whl"
        self.assertEqual(files[riscv]["run_id"], 52172767822)
        self.assertEqual(len({f["sha256"] for f in files.values()}), len(files))

    @patch.object(upload, "load_json")
    def test_first_upload_needs_review_and_absence_from_both_indexes(self, load):
        reviewed = dict(self.manifest, allow_initial_upload=True)
        load.side_effect = HTTPError("https://pypi.org", 404, "missing", {}, None)
        self.assertEqual(upload.pending_files(reviewed, {}, "2.5.56"), reviewed["files"])
        for flag in (False, None, "true", 1):
            with self.subTest(flag=flag), self.assertRaises(HTTPError):
                upload.pending_files(dict(reviewed, allow_initial_upload=flag), {}, "2.5.56")
        with self.assertRaises(HTTPError):
            upload.pending_files(reviewed, {"2.5.56": [self.record]}, "2.5.56")
        for unsafe in ("../" + self.name, "other.tar.gz"):
            with self.assertRaises(ValueError):
                upload.pending_files(dict(reviewed, files={unsafe: self.entry}), {}, "2.5.56")
        load.side_effect = HTTPError("https://pypi.org", 503, "unavailable", {}, None)
        with self.assertRaises(HTTPError):
            upload.pending_files(reviewed, {}, "2.5.56")

    @patch.object(upload, "load_json")
    def test_reviewed_initial_upload_still_checks_existing_files(self, load):
        reviewed = dict(self.manifest, allow_initial_upload=True)
        load.return_value = {"info": {"version": "2.5.56"}, "urls": [self.record]}
        with self.assertRaises(ValueError):
            upload.pending_files(reviewed, {}, "2.5.56")
        with self.assertRaises(ValueError):
            upload.pending_files(reviewed, {"2.5.56": [dict(self.record, yanked=True)]}, "2.5.56")
        index = {"2.5.56": [self.record]}
        self.assertEqual(upload.pending_files(reviewed, index, "2.5.56"), {self.source: self.entry})
        load.return_value["urls"] = []
        with self.assertRaises(ValueError):
            upload.pending_files(reviewed, index, "2.5.56")

    def test_includes_yanked_files_at_capacity_boundary(self):
        releases = {"1.0": [{"size": 2**30 - 1, "yanked": True}]}
        upload.check_space(releases, 1, 1, enforce=True)
        with self.assertRaises(ValueError):
            upload.check_space(releases, 2, 1, enforce=True)
        upload.check_space(releases, 2, 1, enforce=False)

    @patch.object(upload, "load_json")
    def test_distribution_preview_reports_shortfall_and_real_upload_still_stops(self, load):
        load.return_value = {"releases": {"old": [{"size": 2**30 - 10, "yanked": True}]}}
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory)
            (path / self.name).write_bytes(b"x" * 9)
            args = ["check", "--dist", directory, "--limit-gib", "1"]
            with patch("sys.argv", args), redirect_stdout(io.StringIO()) as output:
                upload.main()
            self.assertIn("1 byte with", output.getvalue())
            (path / self.source).write_bytes(b"y" * 24)
            with patch("sys.argv", args + ["--dry-run"]), redirect_stdout(io.StringIO()) as output:
                upload.main()
            self.assertIn("by 23 bytes", output.getvalue())
            with patch("sys.argv", args), self.assertRaisesRegex(ValueError, "by 23 bytes"):
                upload.main()
            self.assertEqual({p.name for p in path.iterdir()}, {self.name, self.source})

    def test_exact_difference_and_idempotence(self):
        pending = upload.missing_files(self.manifest, [self.record], "2.5.56")
        self.assertEqual(pending, {self.source: self.entry})
        complete = [self.record, dict(self.record, filename=self.source)]
        self.assertEqual(upload.missing_files(self.manifest, complete, "2.5.56"), {})

    def test_rejects_conflicts_and_unknown_files(self):
        for inventory in (
            [], [self.record, self.record], [dict(self.record, yanked=True)],
            [dict(self.record, size=0)], [dict(self.record, digests={"sha256": "a" * 64})],
            [dict(self.record, filename="other.whl")],
        ):
            with self.subTest(inventory=inventory), self.assertRaises(ValueError):
                upload.missing_files(self.manifest, inventory, "2.5.56")

    def test_rejects_wrong_version_and_unsafe_manifest_paths(self):
        for name in ("../" + self.source, self.source.replace("56", "55"), self.name + "/x"):
            manifest = {"files": {self.name: self.entry, name: self.entry}}
            with self.subTest(name=name), self.assertRaises(ValueError):
                upload.missing_files(manifest, [self.record], "2.5.56")

    @patch.object(upload.subprocess, "check_output")
    def test_requires_same_annotated_tag_and_commit(self, command):
        manifest = {"tag": self.tag, "commit": "a" * 40, "tag_object": "b" * 40}
        ref = "refs/tags/" + self.tag
        command.return_value = f"{'b' * 40}\t{ref}\n{'a' * 40}\t{ref}^{{}}\n"
        upload.verify_tag(manifest, self.tag, "a" * 40)
        with self.assertRaises(ValueError):
            upload.verify_tag(manifest, self.tag, "d" * 40)
        command.return_value = command.return_value.replace("b" * 40, "c" * 40)
        with self.assertRaises(ValueError):
            upload.verify_tag(manifest, self.tag, "a" * 40)

    @patch.object(upload, "urlopen")
    def test_staging_is_atomic_and_never_reuses_a_directory(self, download):
        with tempfile.TemporaryDirectory() as root:
            out = Path(root) / "dist"
            download.side_effect = [io.BytesIO(self.contents), io.BytesIO(b"corrupted")]
            with self.assertRaises(ValueError):
                upload.stage_files(self.tag, self.manifest["files"], out)
            self.assertFalse(out.exists())
            download.side_effect = [io.BytesIO(self.contents)]
            upload.stage_files(self.tag, {self.name: self.entry}, out)
            self.assertEqual((out / self.name).read_bytes(), self.contents)
            with self.assertRaises(FileExistsError):
                upload.stage_files(self.tag, self.manifest["files"], out)
            self.assertEqual([p.name for p in out.iterdir()], [self.name])
