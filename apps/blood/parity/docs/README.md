---
title: Harbour field guide
tags: [harbour, tides]
---

# Harbour field guide

A short guide to keeping a small harbour, with **bold**, *italic*, ***both***, ~~struck~~, `inline code`, a [link to the notes](notes/memo.md), an [outside link](https://example.com) and a bare one: https://example.com/tides. It has a footnote[^tide], some <kbd>Ctrl</kbd>+<kbd>K</kbd>, H<sub>2</sub>O, x<sup>2</sup>, a <mark>marked phrase</mark> and an inline formula, $h(t) = a \cos(\omega t + \varphi)$, in the middle of a line that wraps onto the next.

## Before the tide

1. Check the moorings
2. Read the gauge
   - at the *north* wall
   - at the **south** wall
     - twice in winter
3. Write it down

- [x] Lamps trimmed
- [ ] Ropes coiled
- [ ] Ledger signed

> The sea is a patient clerk.
>
> > It keeps every record twice.

### Alerts

> [!NOTE]
> The gauge reads in metres.

> [!TIP]
> Coil ropes with the sun.

> [!IMPORTANT]
> Two people on the wall after dark.

> [!WARNING]
> The north steps are slick.

> [!CAUTION]
> Never moor to the lamp post.

## Tables

| Berth | Vessel | Draught (m) | Paid |
|:------|:------:|------------:|------|
| A1 | *Marrow* | 1.20 | yes |
| A2 | **Petrel** with a rather long name | 2.45 | `no` |
| B1 | [Teal](notes/plan.md) | 0.90 | yes |

## Code

```rust
/// The height of the tide, in metres.
fn height(hours: f64) -> f64 {
    let omega = std::f64::consts::TAU / 12.42;
    2.4 * (omega * hours).cos() + 3.1 // mean level
}
```

```python
def berth(name: str, draught: float = 1.0) -> dict:
    return {"name": name, "draught": draught, "paid": None}
```

```diff
- let depth = 3;
+ let depth = 4;
```

```
plain text, with a line long enough that it has to scroll sideways or wrap inside the reading column of the page
```

    indented code

## Mathematics

$$
h(t) = \sum_{n=1}^{N} a_n \cos\left(\frac{2\pi t}{T_n} + \varphi_n\right)
$$

$$
\begin{pmatrix} a & b \\ c & d \end{pmatrix}^{-1} = \frac{1}{ad - bc} \begin{pmatrix} d & -b \\ -c & a \end{pmatrix}
$$

## Diagram

```mermaid
flowchart LR
    A[Vessel sighted] --> B{Berth free?}
    B -->|yes| C[Signal in]
    B -->|no| D[Anchor off]
    D --> B
```

```mermaid
sequenceDiagram
    Pilot->>Harbour: Request berth
    Harbour-->>Pilot: A2 is free
```

## Pictures

![Dusk over the wall](pictures/dusk.png)

![The logo](pictures/logo.svg) ![A tall view](pictures/tall.jpg)

![Missing](pictures/none.png)

<details>
<summary>Winter hours</summary>

Lamps are lit at **four**.

</details>

<details open>
<summary>Summer hours</summary>

Lamps are lit at **nine**.

</details>

* * *

Term
: What it means

The end.<br>Really.

[^tide]: Tides here run about twelve hours and twenty-five minutes apart.
