# Invoice starter

Open `output/invoice.pdf` after running `fullbleed demo`. If you used
`fullbleed new invoice`, generate the first PDF with `python report.py`.
This project uses fictional data, Python's standard library and the Inter
font bundled with Fullbleed.

## Change the invoice

Change the customer name in `data.json` and run `python report.py` in this
folder. If you started with `uvx`, run `uv run --with fullbleed report.py`.
The script replaces the generated PDF, HTML, CSS and previews in `output/`.
Keep your edits in the source files below.

- Edit `data.json` for the company, customer, dates, payment note, and line items.
- Edit `templates/invoice.html` for the document and `templates/item.html` for
  each line item. With Python's `string.Template` syntax, `${customer_name}`
  inserts a value, and `$$` produces a literal dollar sign. Text from the JSON is
  HTML-escaped. The renderer creates the row markup.
- Edit `templates/invoice.css` for layout, colors and typography. Try changing
  `#143e36` in `.total-amount` to `#34266b`. Replace the inline SVG in
  `templates/invoice.html` to use your own illustration.
- Run `python report.py` again. PDF previews are in `output/preview`, and
  `output/invoice_run_report.json` records the calculated amounts and artifacts.

Use decimal strings for quantities, unit prices, and `tax_rate`. Each line
amount is rounded to two decimal places using decimal half-up rounding. The
subtotal is the sum of those rounded lines. Tax is rounded once on the subtotal.
For example, `"tax_rate": "0.075"` means 7.5%. The sample uses zero tax. Adapt
these calculation rules in `report.py` to your application's invoice rules.

You can run the script from another working directory. Inputs and outputs are
resolved relative to `report.py`. The JSON does not execute code. Adding an
unknown template placeholder raises an error instead of silently dropping it.
