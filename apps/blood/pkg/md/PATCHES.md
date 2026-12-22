Copied from Blood 0.0.19, `pkg/md` (see LICENSE). Mdow uses the event stream.

- Resolve ansi from the Blood registry.
- `Inlines.math_dollars(true)` makes `$` and `$$` delimit opaque `Inline.Math`
  events with comrak's whitespace, backslash and digit rules. Off by default.
- Expose the parser's entity and punctuation unescaper for fence info strings.
- `parse_reader` enables comrak's table delimiter, backtick and one-column
  rules, bare URI boundaries, trailing semicolon trimming, XMPP resource
  matching, empty task markers, and inline comment recognition. `reader_cells`
  applies the same pipe rules to body rows.
- `Inlines.footnotes(true)` reports `[^label]` as a separate event. The
  reader resolves it against definitions in the current document.
