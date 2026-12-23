# Set up the proof

A customer orders 24 prints. Before the first sheet goes through the press,
make a proof that someone else can check without opening the order system.

## Start a sample job

With [uv](https://docs.astral.sh/uv/) installed, open a terminal in an empty
folder. Generate a sample invoice and its source files.

```sh
uvx --default-index https://docs.fullbleed.dev/simple fullbleed@2.5.60 demo
```

Open `fullbleed-demo/output/invoice.pdf`. Read the order from top to bottom,
then find the same information in the source.

| To change | Open inside fullbleed-demo |
| --- | --- |
| Client name or quantity | data.json |
| Label on a line item | templates/invoice.html |
| Type size or color | templates/invoice.css |

## Mark a change

Pick one field, such as the customer name. Write down the old value and the
replacement. If the next proof changes in more than one place, check where
the template uses that field.

!!! tip "Keep the original"
    Save a copy of the first PDF before you render again. Place the two
    proofs side by side at the same zoom.

Next, [print one ticket](guide/ticket.md) on a smaller sheet. If you already
have a PDF, go straight to the [review checklist](guide/checks.md#review).
