# SPDX-License-Identifier: MIT
"""Optional Jupyter integration. The standalone exporter needs no Jupyter installation."""

from nbconvert.exporters import Exporter
from traitlets import Bool, Enum, default

from . import ExportError, Options, render_pdf


class FullbleedExporter(Exporter):
    """Print saved notebook outputs directly to a PDF byte stream."""

    output_mimetype = "application/pdf"
    export_from_notebook = "PDF via Fullbleed"
    paper = Enum(["A4", "Letter"], default_value="A4").tag(config=True)
    no_output = Bool(False).tag(config=True)
    math = Bool(False).tag(config=True)
    strict = Bool(False).tag(config=True)

    @default("file_extension")
    def _extension(self):
        return ".pdf"

    @default("default_preprocessors")
    def _saved_output_filters(self):
        return [
            "nbconvert.preprocessors.TagRemovePreprocessor",
            "nbconvert.preprocessors.RegexRemovePreprocessor",
            "nbconvert.preprocessors.ClearOutputPreprocessor",
            "nbconvert.preprocessors.CoalesceStreamsPreprocessor",
        ]

    def from_notebook_node(self, nb, resources=None, **kw):
        if self.config.get("ExecutePreprocessor", {}).get("enabled", False):
            raise ExportError(
                "Run and save the notebook separately. Fullbleed does not support --execute."
            )
        notebook, resources = super().from_notebook_node(nb, resources, **kw)
        # nbconvert sets these two flags on TemplateExporter, even for non-template formats.
        template = self.config.get("TemplateExporter", {})
        options = Options(
            paper=self.paper,
            no_input=template.get("exclude_input", False),
            no_output=self.no_output or template.get("exclude_output", False),
            no_prompt=template.get("exclude_input_prompt", False),
            math=self.math,
            strict=self.strict,
        )
        return render_pdf(notebook, options), resources
