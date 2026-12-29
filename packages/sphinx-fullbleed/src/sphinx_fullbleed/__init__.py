"""The fullbleed builder for Sphinx."""

from importlib.metadata import version

from .builder import FullbleedBuilder


def setup(app):
    app.add_builder(FullbleedBuilder)
    app.add_config_value("fullbleed_filename", "handbook.pdf", "fullbleed", types=[str])
    app.add_config_value("fullbleed_title", "", "fullbleed", types=[str])
    app.add_config_value("fullbleed_paper", "A4", "fullbleed", types=[str])
    app.add_config_value("fullbleed_cover_image", "", "fullbleed", types=[str])
    app.add_config_value("fullbleed_css", "", "fullbleed", types=[str])
    app.add_config_value("fullbleed_fonts", [], "fullbleed", types=[list, tuple])
    return {
        "version": version("sphinx-fullbleed"),
        "parallel_read_safe": True,
        # Registering this builder does not change any other builder's writes.
        "parallel_write_safe": True,
    }
