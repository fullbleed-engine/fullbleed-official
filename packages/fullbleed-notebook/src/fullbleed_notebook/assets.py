# SPDX-License-Identifier: MIT
"""Convert embedded pictures and optional formulas to self-contained print images."""

import base64
from io import BytesIO

from PIL import Image, ImageOps


class ExportError(ValueError):
    """The saved notebook cannot be printed with the requested options."""


class ExportWarning(UserWarning):
    """Some saved content has no supported print representation."""


class Pictures:
    """Bound the work done for each notebook. Never open a path from a cell."""

    def __init__(self):
        self.pixels = 0
        self.bytes = 0
        self.count = 0

    def _embed(self, image, size=""):
        self.count += 1
        self.pixels += image.width * image.height
        if self.count > 250 or self.pixels > 40_000_000:
            raise ExportError("Split the notebook into smaller sections with fewer images.")
        buf = BytesIO()
        image.save(buf, "PNG")
        self.bytes += buf.tell()
        if self.bytes > 48 * 1024 * 1024:
            raise ExportError("The decoded pictures are too large for one report.")
        data = base64.b64encode(buf.getvalue()).decode("ascii")
        return f'<img {size}src="data:image/png;base64,{data}">'

    def picture(self, data, mime):
        try:
            decoded = base64.b64decode("".join(data.split()), validate=True)
            fmt = {"image/png": "PNG", "image/jpeg": "JPEG"}[mime]
            with Image.open(BytesIO(decoded), formats=[fmt]) as image:
                if image.width * image.height > 16_000_000 or getattr(image, "n_frames", 1) != 1:
                    raise ExportError("Use a single frame of up to 16 megapixels per image.")
                pixels = ImageOps.exif_transpose(image).convert("RGBA")
                pixels.info.clear()
                return self._embed(pixels)
        except ExportError:
            raise
        except (OSError, ValueError, SyntaxError, Image.DecompressionBombError) as exc:
            raise ExportError(f"Invalid embedded {mime} picture.") from exc

    def formula(self, expression, display):
        # MathTextParser interprets the expression itself. Never invoke external TeX.
        import numpy as np
        from matplotlib.font_manager import FontProperties
        from matplotlib.mathtext import MathTextParser

        if len(expression) > 1000:
            raise ValueError("Expression too large")
        dpi = 216
        props = FontProperties(size=13 if display else 10, math_fontfamily="dejavusans")
        formula = "$" + expression.strip() + "$"
        layout = MathTextParser("path").parse(formula, dpi=dpi, prop=props)
        if layout.width > 3200 or layout.height > 1200:
            raise ValueError("Formula too wide or tall")
        result = MathTextParser("agg").parse(formula, dpi=dpi, prop=props)
        mask = Image.fromarray(np.asarray(result.image))
        image = Image.new("RGBA", mask.size, (24, 47, 57, 0))
        image.putalpha(mask)
        width = min(image.width * 72 / dpi, 472)
        return self._embed(image, f'style="width:{width:.2f}pt;height:auto" ')
