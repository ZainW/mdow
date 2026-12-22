# Implementation plan: rename a button

**Goal.** Change the label on one button from “Submit” to “Send”.

**Estimated effort.** 7 phases, 41 tasks, 1 word.

> [!IMPORTANT]
> Do not start Phase 2 until Phase 1 has been reviewed, revised and reviewed.

## Phase 0: Alignment

Before touching the button, we must agree on what a button _is_.

```mermaid
flowchart LR
  A[Submit] --> B{Is it a button?}
  B -->|Yes| C[Write a plan]
  B -->|No| C
  C --> D[Send]
```

## Risk register

| Risk                    | Likelihood | Mitigation          |
| ----------------------- | ---------- | ------------------- |
| Button is renamed       | High       | Accept              |
| Button is _not_ renamed | Medium     | Write a second plan |
| Someone reads this      | Low        | None needed         |

## Phase 1: Discovery

- [x] Locate the button
- [x] Summarise the button
- [ ] Rename the button

```ts
// Before
<Button>Submit</Button>

// After (Phase 6)
<Button>Send</Button>
```
