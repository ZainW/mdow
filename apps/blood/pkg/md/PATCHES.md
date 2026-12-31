Copied from Blood v0.0.28 (`c3b7430d145ebedb7248e0b92a86780d14c8c211`), `pkg/md` (see LICENSE). Mdow uses
the event stream.

- The terminal renderer is gone (`render_ansi.blood`, `Renderer.ansi`, `to_ansi`, `RenderMode.Ansi`),
  and `ansi` with it. The output was chosen as it ran, so every parse kept both renderers in the program.
  `package.blood` keeps upstream's `html` dependency for named character references, from the toolchain.
  The ANSI assertions in the other tests are gone with it.
- `Inlines.math_dollars(true)` makes `$` and `$$` delimit opaque `Inline.Math`
  events with comrak's whitespace, backslash and digit rules. Off by default.
- Expose the parser's entity and punctuation unescaper for fence info strings.
- `parse_reader` enables comrak's table delimiter, backtick and one-column
  rules, bare URI boundaries, trailing semicolon trimming, XMPP resource
  matching, empty task markers, and inline comment recognition. `reader_cells`
  applies the same pipe rules to body rows. Stop accepting rows once a
  document has padded more than `max(500000, input bytes)` missing cells.
- `Inlines.index_notes` enables separate events for defined `[^label]` references. The
  reader resolves it against `Note`/`EndNote` event ranges in the current
  document. Definitions share the surrounding Markdown reference map.
- Reader mode emits description details as `Item` events flagged `description`
  so that continuation blocks use the scanner's list indentation rules. It
  limits reference expansion to the larger of the input size and 100,000 bytes.
  Link titles, final reference definitions and line breaks follow comrak.
- An alert marker after a new quote emits `Alert` before scanning the
  next line, keeping the title out of tables and setext headings.
- `md.blood` marks `out_repeat` `@inline(never)` to keep the generated code small.
- `Options.strikethrough` lets `CommonMark` strike text, for comrak with that one extension: `Gfm` would make links
  of bare addresses too.
- `casefold` (`reference.blood`) lets footnote labels match with the folding references already have.
- In reader mode the GFM email pass follows comrak's literal-span rule: a candidate must be all
  literal source bytes, so entities and escapes never join one (`reader&#64;example.com` stays
  plain) and escapes split text nodes; unmatched `[` depth suppresses `@`, and local/protocol/domain
  bounds plus the final alphabetic byte match comrak. `to_html`/`github` keep upstream 0.0.26's
  decoded-email matching.
  Known difference: after an unmatched `[` with an unmatched `~~` or `**` behind it (`[a ~~me@x.org`),
  the address is a link here and plain text in comrak.

## 0.0.28 merge

Upstream 0.0.28's parser changes (BTreeMap reference bookkeeping, scan `PendingGap`, stream
handling and its new tests) are taken. The ANSI renderer stays deleted (`render_ansi.blood`,
`render_ansi_tests.blood` and the ANSI test assertions); all local patches above are kept.
`to_html`/`github` keep upstream 0.0.26's decoded-email matching (unchanged by 0.0.28).
