---
name: software-factory
description: Use when the owner has an idea, fix or project for the Factory.
version: 1.0.0
---

# Software Factory

Use the Software Factory when the owner wants to turn an idea into a tested product, run a quick experiment, fix a finished product, vet a new tool, or run weekly upkeep.

## Commands
- `factory new "<idea>" [--experiment]` — start a project
- `factory brief [<slug>]` — short plain summary (at most 25 lines)
- `factory show [<slug>]` — show the waiting decision card with its id and seen hash
- `factory log <slug>` — project events in plain words
- `factory decide <card> approve|reject|again|undo --seen <hash> [--note ..] [--chat "<her words>"]`
- `factory note <slug> "<direction>"` — add direction for all later steps
- `factory retry <card>` — retry a failed step
- `factory pause [<slug>]` / `factory resume [<slug>]` — pause or resume
- `factory stop <slug> --chat "<her words>"` — stop a project
- `factory live <slug> --url <https://...> | --not-now` — mark live or close
- `factory fix <slug-or-app> "<problem>"`, `factory tool "<name>" --why "<need>"`, `factory sell <slug> | --stop`
- `factory apps` — list connected apps and other git repos under `~/Projects`
- `factory connect <folder> [--name <name>] --chat "<her words>"` — connect an existing app
- `factory disconnect <name>` — disconnect an app (refused while it has an open project)
- `factory change <app> "<want>"` — request a change on a connected app
- `factory report <app> "<problem>" [--from <label>]` — file a problem report (waits on `d-start`)

## Rules
1. Only the owner's own words count as approval. Always quote her exact words in `--chat`; every `decide`, `stop`, `connect`, and `undo` is refused without them.
2. Never answer a decision card on her behalf.
3. Present a card in plain English: question, short finding, your advice, what it touches, how to undo, and cost.
4. Going live, sales, tool installs, and health repairs are carried out by Hermes only after her yes.
5. `factory report` is safe to call from scripts or apps: it only creates a waiting `d-start` card and runs nothing before her approval.
6. Finished changes on existing apps land on branch `factory/<slug>` only; nothing is merged or published automatically.
