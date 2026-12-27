# Contributing to Fullbleed

Fullbleed is an MIT-licensed print-document engine. Contributions can be small:
a reproducible layout bug, a clearer guide, a document example, or a focused fix.

Start with the [quickstart](https://docs.fullbleed.dev/getting-started/quickstart/)
and [example PDFs](https://docs.fullbleed.dev/examples/). Ask usage questions in
[Discussions](https://github.com/fullbleed-engine/fullbleed-official/discussions).
Use [issues](https://github.com/fullbleed-engine/fullbleed-official/issues/new/choose)
for reproducible bugs and feature proposals. Search existing threads first.

## Report a useful bug

Include the Fullbleed version, language runtime or browser version, operating
system and architecture. Give the smallest runnable example and the steps to
reproduce the problem. Describe what you expected and what happened. For layout
problems, identify the page and attach a screenshot or PDF with fictional data.

If you can reproduce the problem in the [playground](https://docs.fullbleed.dev/playground/),
you can [share the HTML and CSS by link](https://docs.fullbleed.dev/guides/playground-walkthrough/#share-a-ticket).

1. Remove private details, including comments and embedded data. Anyone with
   the link can read the source, and the URL may stay in browser history.
2. Choose **Share → Copy link**. Open the link in a new tab, review the code,
   then choose **Render PDF** to confirm the problem still occurs.
3. Paste the link into the issue. Include the engine version shown beneath
   the preview. For local files or a larger document, **Download project**
   creates a ZIP. Check every file before attaching it to a public issue.

If the problem only occurs in your application, include the relevant code and
command. For Python, these commands provide useful diagnostics.

```bash
python -m fullbleed --version
python -m fullbleed doctor --json
python -m fullbleed inspect pdf output.pdf --json
```

Fullbleed implements static document layout. Check the [CSS coverage](docs/css-coverage.md)
when reporting a difference from a browser. For profile or accessibility issues,
include the validator name/version, exact profile, and report when available.

## Set up a source checkout

Use Python 3.10 or newer and a stable Rust toolchain with Cargo. Native builds
also need the platform's C/C++ linker tools. See the
[Rust installation guide](https://www.rust-lang.org/tools/install) for setup.

```bash
git clone https://github.com/fullbleed-engine/fullbleed-official.git
cd fullbleed-official
python -m venv .venv
```

Activate with `.venv\Scripts\Activate.ps1` in PowerShell or
`source .venv/bin/activate` on macOS/Linux. Then build and install the current
checkout into that environment:

```bash
python -m pip install --upgrade pip
python -m pip install --only-binary=:all: -r requirements-test.txt
python -m pip install --no-deps --force-reinstall .
python -m fullbleed doctor --strict --json
```

The install builds a wheel through the in-tree build backend. Repeat the install
after native changes so tests do not load an older extension. The test requirements
include pytest, JSON Schema validation, and independent PDF, image, and font readers
used by the suite. CI uses the same requirements file for the current checkout.
These are development tools; installing Fullbleed itself does not require them.

### Linux RISC-V wheels

On a 64-bit RISC-V Linux build host with the Rust GNU toolchain, the backend
accepts `--target riscv64`. This selects `riscv64gc-unknown-linux-gnu` and
produces a local `linux_riscv64` wheel by default. For a policy build in the
[PyPA manylinux 2.39 environment](https://github.com/pypa/manylinux),
run

```bash
python build_backend/fullbleed_build_backend.py wheel --out dist \
  --target riscv64 --compatibility manylinux_2_39
auditwheel show dist/*-manylinux_2_39_riscv64.whl
```

The compatibility option sets a label. Build against an appropriate sysroot
and check the shared libraries before distributing a wheel. A local build on
newer glibc may require newer symbols. Existing scripts that specify the full
Rust target and `--plat-name manylinux_2_39_riscv64` still work.

The [RISC-V workflow](.github/workflows/riscv64-wheel.yml) shows the cross
linker configuration for Ubuntu 24.04. It installs the wheel offline in a
RISC-V container under QEMU and retains the ELF and auditwheel reports,
a small PDF and a PNG for each tested Python version. Emulation checks the
install and rendering path. Use native hardware for performance measurements.

## Make and check a change

Keep each pull request focused on one behavior. Add a regression test when fixing
an engine or CLI bug; documentation corrections usually only need their examples
and links checked. Run the relevant tests first, then broaden validation as needed.

For Python tests, select the newly installed native engine explicitly:

```powershell
# PowerShell
$env:FULLBLEED_TEST_INSTALLED_NATIVE = "1"
python -m pytest tests/test_fullbleed_cli_pdf_profiles.py -q
```

```bash
# macOS/Linux shell
export FULLBLEED_TEST_INSTALLED_NATIVE=1
python -m pytest tests/test_fullbleed_cli_pdf_profiles.py -q
```

Replace the example test path with the tests for your change. For experimental
component authoring and styling, for example:

```bash
python -m pytest tests/test_fullbleed_ui_experimental.py tests/test_fullbleed_ui_experimental_styles.py -q
```

Run the full Python suite in the same activated shell:

```bash
python -m pytest -q -ra
```

`-ra` includes skip reasons. Missing test tools can cause collection errors or skip
independent output checks, so install the complete requirements file above before
reporting a full-suite result.

For Rust changes, run:

```bash
cargo fmt --all --check
cargo test --locked
cargo test --locked --features python,svg_raster
```

CI also builds and installs wheels, checks supported Python versions, runs
document examples and goldens, and retains print-profile verification evidence.
Describe which local checks passed in your PR, including anything you could not run.

## Find the right part of the project

| Area | Location |
| --- | --- |
| Rust layout and PDF engine | `src/` |
| Python API and UI components | `python/fullbleed/` |
| Python CLI | `python/fullbleed_cli/` |
| Python tests and document goldens | `tests/`, `goldens/` |
| Runnable document projects | `examples/` |
| Optional MCP integration | `packages/fullbleed-mcp/` |
| Published website guides | [fullbleed-engine/docs](https://github.com/fullbleed-engine/docs) |

Preserve deterministic output and structured diagnostics. Keep browsers, system
PDF stacks, system-font requirements, and AI-vendor dependencies out of the core.
Keep optional integration dependencies in their own packages.

Capability facts and parser schemas belong in shared runtime definitions. Do not
hand-edit `fullbleed-agent-contract.json`, `cli_schema.md`, or `llms.txt`. After
building and installing your changed wheel, regenerate them with:

```bash
python tools/generate_agent_contract.py --python python --json
python tools/generate_agent_contract.py --python python --check --json
```

For bundled Skill changes, use the validator and publishing dry run documented in
[agent discovery](docs/agent-discovery.md). Release procedures and the limits of
conformance claims are recorded in [release documentation](docs/release/README.md).
Keep claims tied to retained evidence.

Contributions are distributed under the repository's [MIT license](LICENSE).
