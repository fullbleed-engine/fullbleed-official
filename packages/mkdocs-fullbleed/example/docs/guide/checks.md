# Check the run

A four-inch ticket and a twelve-page invoice need different checks. Start
with the numbers the customer or operator will use.

## Review

| Proof | What to look for |
| --- | --- |
| Ticket | Job P041, 24 copies, correct pickup day |
| Paper | 4 by 6 inches at actual size |
| Invoice | Quantity and price agree with the order |
| Preview | No clipped job numbers or missing characters |

## Try a longer invoice

[Open the sample run](https://github.com/fullbleed-engine/fullbleed-official/releases/download/v2.5.60/print_run.pdf)
and search for `P0023`. The row starts the second sheet. Read the heading
above it and check that each amount sits under the right label.

1. Search for the first job, `P0001`.
2. Move to the next sheet and check the repeated headings.
3. Find `P0300` on the last sheet and compare the total with **$54,060.00**.

!!! note "When the data changes"
    A longer description may move a job to the next sheet. Check that every
    job appears once, in order, even when the page count changes.

Use the [Python check](https://docs.fullbleed.dev/guides/invoices/#check-jobs)
to verify a complete run. Return to [the sample job](../index.md#start-a-sample-job)
to make another proof.
