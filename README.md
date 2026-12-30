# Abhinav Verma Solutions — Software Factory

## What it is
A system that turns a plain-English idea into a small, working software product — and keeps checking its own work along the way. A person describes what they want in ordinary words. The system then plans it, builds it, has an independent reviewer check it, and hands each important decision back to the owner as a simple card with three choices: Approve, Reject, or Try Again. Nothing moves forward on its own at the steps that matter.

## Who it is for and the gap it fills
Solo founders and small teams without an in-house tech team run into the same wall: they have an idea but no path from idea to a working, trustworthy product. Hiring a developer is expensive and slow for a first test. Using AI tools directly means no one is checking the AI's own work, and no one is keeping track of what was approved and what wasn't.

This system fills that gap by owning the steps a solo founder usually has nobody to own:
- Turning a one-line idea into a real plan
- Building it in stages, not all at once
- Having a second, independent check look at the result before it counts as "done"
- Giving the owner a clear approve / reject / try-again decision at each important step, instead of a wall of logs
- Looking after the product afterwards (routine upkeep, catching things that quietly break)
- Drafting (never sending) first sales and marketing material, so a human still decides what goes out

## How it helps
- Plain decision cards instead of technical detail: the owner always knows what is being asked and why
- A second opinion before anything is called finished — one AI builds, a different check looks for problems
- A full record of every decision, so nothing is approved by accident
- It can also work on an app you already have: the change arrives on its own branch, and your files are not touched (new in 0.2.0: tested, not yet tried on a real app)
- Routine upkeep happens on a schedule, not only when something breaks
- Sales and marketing material is drafted for a human to review — it never goes out by itself

## How it works (simple flow)

```mermaid
flowchart LR
    A[Idea in plain words] --> B[Plan the approach]
    B --> C{Owner decision:\nworth building?}
    C -- Approve --> D[Build it, in stages]
    C -- Reject --> Z[Stop]
    D --> E[Independent check]
    E --> F{Owner decision:\nbuild it?}
    F -- Approve --> G[Build the real product]
    F -- Try again --> D
    G --> H[Independent review]
    H --> I{Owner decision:\ngo live?}
    I -- Approve --> J[Live, with ongoing upkeep]
    I -- Reject --> Z
    J --> K[Draft sales & marketing\nfor human review only]
```

Every arrow into a decision box stops there until the owner answers. Nothing after an unanswered decision runs.

![From idea to live product: the Software Factory workflow, showing plain-English idea, automated strategy plan, owner decision gates, staged development, independent verification, production build, and upkeep plus human-reviewed sales drafts](assets/how-it-works.png)

![Bridge the solo founder gap: the gaps of missing execution roadmap, unchecked AI outputs and operational neglect after launch, next to how the Software Factory covers them with staged planning, independent dual-AI verification, and owner approvals and upkeep](assets/gap-it-fills.png)

## Current status
Honest status: this is in active development. It has not yet been proven end to end in daily, real-world use. There are no customers, no revenue figures, and no testimonials yet — this README will be updated if and when that changes, and no numbers are invented here.

## What comes next
- Finish proving the full idea-to-live path on a first real small product
- Expand the independent-check step with more automated tests
- Keep refining the plain-English decision cards based on real use

## See also
This repository describes the Software Factory and includes a cleaned copy of its source code in [`factory/`](factory/). Server addresses in the code are placeholders, so it will not run unchanged on another setup.

## Licence
Released under the [MIT License](LICENSE). You may use, copy and change it, as long as the copyright notice stays with it.
