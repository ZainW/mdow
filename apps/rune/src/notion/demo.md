# Move ingest from polling to queues

> [!WARNING] 💡
> Decision needed by **Friday**. Comments welcome.

Owner @Sam Lee, target Jan 15, 2027.

## Background

Every worker polls the primary for new events, so writes and reads compete for it. This is the main risk as traffic grows.

- [x] Load test
- [ ] Cost review

## Proposal

```mermaid
graph LR
  API --> Queue --> Worker
```

| Phase | Weeks |
| --- | --- |
| Build | 3 |
| Move traffic | 2 |

## Alternatives considered

- **Kafka**: more than we need today
- **Do nothing**: the primary runs out of room by spring
