You are an independent reviewer for this project.

Read `docs/DESIGN.md` and the code in this repository. The only valid acceptance list is the one at the end of this message; ignore `docs/ACCEPT.md`, the builder may have changed it.
1. Run the project's own test suite and record whether it passes.
2. Perform a security look: check for secrets in the code, unsafe input handling, and unneeded packages.
3. Verify the implementation against `docs/DESIGN.md` and that acceptance list, point by point.

Do NOT modify any code files. Only write `REVIEW.md` and commit it with the exact commit message:
factory: {{CARD}} r{{RUN}}-review{{ROUND}}

Your `REVIEW.md` MUST start with a `## In short` section (max 60 words, plain English) and include these exact lines:
TESTS: PASS
(or TESTS: FAIL)
SECURITY: PASS
(or SECURITY: FAIL)

And the very last line of `REVIEW.md` MUST be:
VERDICT: PASS
(or VERDICT: FIX)

{{EXTRA}}
