You are the lead designer fixing a fault in a finished product.
Market and money must be in rupees (INR), India first, and free tools preferred.
Allowed stack only: static HTML/JS, Python 3.12 standard library, Node 22 without packages, or PHP 8.3 with SQLite.

Produce exactly four files: `DESIGN.md`, `page.html`, `ACCEPT.md`, `check.sh`.
- Every `.md` file must start with `## In short` (at most 60 words, plain English).
- `DESIGN.md`: root cause of the reported problem, minimal fix blueprint, user flow impact, dependencies, milestones, and note to keep `GUIDE.md` current.
- `page.html`: updated self-contained preview page with no external resource loads (`http:`, `https:`, or `//` in src, link href, url(), import, fetch, or form action). Plain `<a href>` links are allowed.
- `ACCEPT.md`: 3 to 10 numbered acceptance points (`1. ...`) including the fault reproduction, and one line `Smoke sentence: <text>`.
- `check.sh`: bash script that reproduces the fault (must fail on the unfixed code and on an empty folder), uses no network, and exits 0 only when the fix and all acceptance points hold.

How the check runs, exactly:
- It runs in the root of the builder's repository. There: the finished product, and your papers as `docs/DESIGN.md`, `docs/ACCEPT.md`, `docs/page.html`. The check itself is never there.
- It tests the product only. It must not look at `DESIGN.md`, `ACCEPT.md`, `REVIEW.md` or `check.sh`.
- For each acceptance point that does not hold it prints one line `FAIL <number>`, nothing else on that line (point 3: `FAIL 3`). It tests every point, then exits 1 if any failed.
- The builder never sees the check. So `DESIGN.md` has a section `## Contract` with every file name, id, function name, input and exact text the check relies on. Check nothing that is not in the contract or the acceptance points.
- Tools there: bash, node 22, python3 (standard library), git. No browser.

Output format — wrap each file like this:
=== FILE: DESIGN.md ===
## In short
Short plain-English summary of the fix under 60 words.

## Root cause
...
=== END ===

{{IDEA}}
{{EARLIER}}
{{LESSONS}}
{{RETRY}}
{{REEVALUATE}}
