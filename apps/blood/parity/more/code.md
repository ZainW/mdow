# Code

```rust
/// Adds one.
pub fn add<T: Into<u64>>(x: T) -> u64 {
    let y: u64 = x.into(); // widened
    println!("{y:>8} and {}", 'c');
    y + 1
}
```

```python
@dataclass
class Point:
    """A point."""
    x: float = 0.0

    def norm(self) -> float:
        return (self.x ** 2) ** 0.5  # root
```

```ts
export const load = async (id: string): Promise<User | null> => {
  const res = await fetch(`/api/users/${id}`, { method: "GET" });
  return res.ok ? ((await res.json()) as User) : null;
};
```

```json
{ "name": "mdow", "version": 1.25, "private": true, "tags": ["a", null] }
```

```diff
- const before = 1;
+ const after = 2;
  unchanged();
```

```bash
#!/bin/bash
for f in *.md; do echo "$f" | tr a-z A-Z; done
```

```css
.card:hover { color: #ff8800; margin: 0 auto 1.5rem; }
```

```html
<a class="link" href="/">Home <!-- comment --></a>
```

```sql
SELECT id, COUNT(*) FROM users WHERE name LIKE 'a%' GROUP BY id;
```

```
No language, and a line that is much too long to fit in the reading column, so that it has to scroll sideways or wrap: abcdefghijklmnopqrstuvwxyz 0123456789
```

```unknown-language
plain words
```
