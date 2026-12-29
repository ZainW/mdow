# Diagrams

```mermaid
xychart-beta
  title "Sales"
  x-axis [jan, feb, mar, apr]
  y-axis "Money" 0 --> 100
  bar [30, 60, 45, 90]
  line [20, 50, 60, 80]
```

```mermaid
sankey-beta
Coal,Power,40
Gas,Power,25
Power,Homes,45
Power,Lost,20
```

```mermaid
block-beta
  columns 3
  a["A"] b["B"] c["C"]
  d["Wide"]:2 e["E"]
  a --> d
```

```mermaid
requirementDiagram
  requirement fast {
    id: 1
    text: opens at once
    risk: high
    verifymethod: test
  }
  element app {
    type: program
  }
  app - satisfies -> fast
```

```mermaid
flowchart LR
  A[Start --> B{
```

The end.
