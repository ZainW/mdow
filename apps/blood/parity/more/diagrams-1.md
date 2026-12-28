# Diagrams

```mermaid
flowchart LR
  A[Start] --> B{Choice}
  B -->|yes| C(Rounded)
  B -.->|no| D([Stadium])
  C ==> E[(Database)]
  D --> F((Circle))
  subgraph Group
    E --> G[[Subroutine]]
    F --> H>Flag]
  end
  G --> I{{Hexagon}}
  H --> J[/Slanted/]
```

```mermaid
graph TD
  A[Write] --> B[Read]
  B --> C[Edit]
  C --> A
  B --> D[Publish]
  classDef hot fill:#f96,stroke:#333
  class D hot
```

```mermaid
sequenceDiagram
  participant A as Alice
  actor B as Bob
  A->>B: Hello Bob
  activate B
  B-->>A: Hi Alice
  deactivate B
  Note over A,B: A shared note
  loop Every minute
    A->>B: Ping
  end
  alt well
    B->>A: Good
  else ill
    B-xA: Bad
  end
```

```mermaid
classDiagram
  Animal <|-- Duck
  Animal <|-- Fish
  Animal : +int age
  Animal : +isMammal() bool
  class Duck{
    +String beak
    +swim()
  }
  Fish "1" --> "many" Scale : has
```

The end.
