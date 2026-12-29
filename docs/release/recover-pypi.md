# Publish reviewed GitHub release files to PyPI

The [2.5.56 build](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/50538445199)
produced 15 wheels and a source archive. PyPI reached the 10 GiB project limit
after accepting the 12 Linux and macOS wheels. The three Windows wheels and
source archive are also available from the [tagged release](https://github.com/fullbleed-engine/fullbleed-official/releases/tag/v2.5.56).
The [storage request](https://github.com/pypi/support/issues/13657) tracks the limit.

## Estimate space for a new version

Run the **Release** workflow on a branch with both publishing and recovery
off and the tag and commit fields blank. The summary compares the assembled
distribution set with the public PyPI inventory. To repeat the estimate,
extract the `release-dists` artifact into a new, empty `dist` directory and run

```sh
python tools/prepare_pypi_upload.py --limit-gib 10 --dist dist --dry-run
```

The estimate counts every local file as a new upload and includes yanked
files already on PyPI. Use the recovery command below for a partial upload.
If the inventory is unavailable, check again before publishing. Publishing
always repeats the capacity check and stops if there is insufficient space.

### Rebuild a wheel locally

The Python backend builds the shared library alone. For release wheels it
defaults to Cargo optimization level `s` and link-time optimization across
crates. The Rust package keeps its own build settings. To compare another
profile, set `CARGO_PROFILE_RELEASE_OPT_LEVEL` and `CARGO_PROFILE_RELEASE_LTO`
in your build environment. For example, on Linux or macOS, run

```sh
python build_backend/fullbleed_build_backend.py wheel --out target/compact
CARGO_PROFILE_RELEASE_OPT_LEVEL=3 CARGO_PROFILE_RELEASE_LTO=off \
  python build_backend/fullbleed_build_backend.py wheel --out target/comparison
```

Compare sizes, rendering times and output on the same host and inputs.
A different build profile can change speed as well as package size.

## Verify the 2.5.66 release

All 16 wheels and the source distribution came from [one tagged
build](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52405098829). The
[manifest](2.5.66-python.json) records the annotated tag, its commit
and the SHA-256 hashes for 120,217,354 bytes of distributions. This is
18,018,665 bytes smaller than the 2.5.65 set with the same platforms.

Compare the manifest with both PyPI indexes and check project storage.

```sh
python tools/prepare_pypi_upload.py --tag v2.5.66 --commit 343dbbda11750c00ed37ca659724e3338bca86c5 --limit-gib 10 --dry-run --out verified-2.5.66
```

The initial upload flag allows a new version only when it is absent from
the project inventory and the version endpoint returns 404. Once files
exist, the check verifies every published digest before it stages missing
files. A complete release needs no further upload.

## Verify the 2.5.65 upload

The [2.5.65 manifest](2.5.65-python.json) includes 15 wheels and the source
archive from the [original build](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52102991786)
and the [supplemental RISC-V wheel](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52172767822).
The [trusted publishing run](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52189521921)
uploaded all 17 files (138,236,019 bytes) to [PyPI](https://pypi.org/project/fullbleed/2.5.65/).
The [follow-up check](https://github.com/fullbleed-engine/fullbleed-official/actions/runs/52190321606)
found no missing files. To repeat the comparison from a clean checkout
of `master`, run

```sh
python tools/prepare_pypi_upload.py --tag v2.5.65 --commit b763d179005d9c89353cc848e2c562a0e7a9b2a3 --limit-gib 10 --dry-run --out verified-2.5.65
```

A complete set prints `All distributions already match. Nothing to upload.`
The reviewed manifest explicitly enabled the first upload. For that step,
the project inventory had to omit the version and the version endpoint
had to return HTTP 404. Once any file appears, both inventories must agree
and every uploaded file must match. A preview reports the estimated space even when the upload
would fail. Publishing always enforces the configured limit.

## Check a partial upload

Run this from the default branch with Python 3.10 or newer and Git. The
destination directory must be new.

```sh
python tools/prepare_pypi_upload.py --tag v2.5.56 --commit 43206c53d7e582aad9389124999219e430b81dac --limit-gib 10 --dry-run --out recovered
```

The [manifest](2.5.56-python.json) records the annotated tag object,
commit, original build run, sizes and SHA-256 digests from its verified
`release-dists` artifact. The tool checks both PyPI indexes, verifies all
published hashes and downloads only missing files from the GitHub release.
A mismatch, a yanked file or an unexpected name stops the process. A complete
release needs no upload. Never move a release tag to retry publication.

## Use trusted publishing

1. Open **Actions → Release → Run workflow** on `master`. Select
   `resume_upload`, set `release_tag` and `release_commit` to the values above
   and leave `publish_pypi` unchecked. Inspect the list and digests in the
   `release-dists` artifact and confirm that the publish job was skipped.
2. Check the project limit in PyPI settings. The workflow estimates usage
   from public file sizes including yanked files. PyPI remains authoritative.
   If PyPI has changed the project limit, set the GitHub Actions repository
   variable `PYPI_PROJECT_LIMIT_GIB` to the confirmed whole GiB limit.
   It defaults to 10. Leave room for the pending files.
3. Repeat the same dispatch with `publish_pypi` checked. The workflow
   repeats the checks using the current inventory. Only its separate
   publishing job has the trusted publisher identity.
4. Run the preview once more and confirm that it reports a complete set.
   Check Windows installation with pip using the public index.

For another partial version, add a reviewed manifest in the same directory
from the original verified build before dispatching. Keep previous manifests
unchanged. For a new version, use the normal release path unless the
reviewed manifest explicitly sets `allow_initial_upload` to `true`. Reserve
that option for a complete, independently verified set of release assets.
