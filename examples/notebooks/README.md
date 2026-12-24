# Try Fullbleed in a notebook

[Open in Google Colab](https://colab.research.google.com/github/fullbleed-engine/fullbleed-official/blob/master/examples/notebooks/first_invoice.ipynb)
or [view the notebook](first_invoice.ipynb).

Edit invoice data, render it with HTML/CSS and the bundled Inter font, inspect the
PDF, preview a page, and download the result. Colab needs a signed-in Google
account and a standard CPU runtime. This example does not need a paid plan or a
repository clone. You can also run it in a local Jupyter notebook with Python
3.10–3.15.

The first cell uses the Fullbleed installed in the active kernel. If the package
is missing, the cell installs 2.5.59 from the [Fullbleed wheel index](https://docs.fullbleed.dev/simple/fullbleed/).
Edit step 2 and rerun steps 2–5 to regenerate your invoice. Download it before
leaving Colab because the runtime files are temporary.

## Use a Conda kernel in Jupyter

In a terminal with Conda, create the [Fullbleed environment](https://docs.fullbleed.dev/conda/)
and register its Python interpreter with your existing Jupyter installation.

```sh
conda env create --solver libmamba -f https://docs.fullbleed.dev/conda/environment.yml
conda install -n fullbleed-demo --override-channels -c conda-forge ipykernel
conda run -n fullbleed-demo python -m ipykernel install --user --name fullbleed-demo --display-name "Python (Fullbleed)"
```

If you already created `fullbleed-demo`, skip the first command. Open
[the notebook](first_invoice.ipynb), choose **Python (Fullbleed)** and run all
cells. The first cell prints the version it found without running pip.

## Maintain the example

Notebook tools remain separate from the Fullbleed runtime dependencies. Install
them only in a development environment:

```bash
python -m pip install -r examples/notebooks/requirements-check.txt
python tools/check_quickstart_notebook.py --out target/notebook-check
```

The check executes the actual notebook through a Jupyter kernel, saves an
executed copy and outputs under the selected directory, and verifies the default
invoice's page count, extracted text, embedded font, PNG preview, and byte
reproducibility. Review the PNG after changing layout. Keep committed notebook
outputs empty.

The default check runs the setup cell and verifies that an existing version
stays installed. In a clean kernel it also exercises the wheel download.
CI uses `--require-installed` to run all cells against the wheel it built.
Use `--skip-install` to skip the setup cell entirely. These checks run in local
Jupyter kernels. Google’s hosted session and its download dialog are separate.
