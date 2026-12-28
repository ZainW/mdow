# Diagrams

```mermaid
stateDiagram-v2
  [*] --> Still
  Still --> Moving : push
  Moving --> Still : stop
  Moving --> Crash
  state Moving {
    [*] --> Slow
    Slow --> Fast
  }
  Crash --> [*]
```

```mermaid
erDiagram
  CUSTOMER ||--o{ ORDER : places
  ORDER ||--|{ LINE : contains
  CUSTOMER {
    string name
    int id PK
  }
```

```mermaid
gantt
  title A plan
  dateFormat YYYY-MM-DD
  section Design
  Sketch :done, a1, 2026-01-01, 10d
  Review :active, a2, after a1, 5d
  section Build
  Code :crit, b1, 2026-01-12, 14d
  Ship :milestone, 2026-01-28, 0d
```

```mermaid
pie showData
  title Pets
  "Dogs" : 386
  "Cats" : 85.9
  "Rats" : 15
```

The end.
