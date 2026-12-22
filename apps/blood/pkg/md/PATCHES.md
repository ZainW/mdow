Copied from Blood 0.0.19, `pkg/md` (see LICENSE). Mdow uses the event stream.

- Resolve ansi from the Blood registry.
- `Inlines.math_dollars(true)` makes `$` and `$$` delimit opaque `Inline.Math`
  events with comrak's whitespace, backslash and digit rules. Off by default.
- Expose the parser's entity and punctuation unescaper for fence info strings.
