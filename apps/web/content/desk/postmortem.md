# Postmortem: the Friday deploy

_Severity 1. Duration: one entire weekend._

At 16:52 on Friday, somebody said “it’s a one-line change”.

## Timeline

| Time  | What happened                                       |
| ----- | --------------------------------------------------- |
| 16:52 | One line changes                                    |
| 16:53 | Every line changes                                  |
| 16:58 | The status page goes down, so the status is unknown |
| 17:04 | Laptop is closed, as if that helps                  |

## What went wrong

```mermaid
sequenceDiagram
  participant Dev
  participant Prod
  Dev->>Prod: Just a small fix
  Prod-->>Dev: 500
  Dev->>Prod: Revert
  Prod-->>Dev: 502
```

> [!WARNING]
> The rollback plan was a link to this document.

## Action items

1. No deploys on Friday
2. Define “Friday”
