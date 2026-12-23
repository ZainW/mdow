# doc

`doc.parse(text, path) -> doc.Doc` chooses HTML for `.html` and `.htm`
(case insensitive). `doc.parse_markdown` and `doc.parse_html` take the same
two `str` arguments. The path sets the base for pictures. Parsing has no
capabilities: it reads no files, fetches no images and runs no scripts.

`Doc.blocks` holds display rows. `headings` and `anchors` index those rows
after splitting top-level code every 60 lines and lists every 24 items.
`title` is optional; `details` counts disclosures. Use `doc.inline_text`,
`doc.slugify`, `doc.gaps`, `doc.resolve_image(src, base_dir)`, `doc.file_name`,
`doc.percent_decode` and `doc.decode_entities` as in `doc.rs`.

## Differences for callers

- Paths and owned strings are `str`. Indexes are `u64`, and `Range` has
  exclusive `end`. `Block.children`, `Block.inlines` and `Inline.children`
  lend each slice to a callback: `block.inlines { xs => ... }`. A leaf has
  no child calls.
- `chunk.text()` borrows just that row. Use `document.code_source(chunk)
  { source => ... }` for the full text and language. Only the first row
  owns the whole fence. Later rows own their slice and a copy of the language's
  name, or none when that is longer than 256 bytes. Ranges always refer to the full text. Source IDs hash
  language, ordinal and text; they can repeat across parses.
- `pkg/md` supplies Markdown events (see its `PATCHES.md`). `doc.html`
  converts pages and fragments with a bounded stack. Malformed HTML and
  unusual combinations of tags can differ from htmd's HTML5 tree repair.

## Reproduce the comparison

From `apps/blood`, run `python3 doc/parity/compare.py`. It builds two
standalone dumpers in `~/.cache/mdow-blood-parity/scratch/doc/`, compares
canonical JSON excluding opaque code IDs, and writes failing inputs and
both results to `differences.jsonl`. The Rust dumper uses the original
parser with local substitutes for file, percent-decoding and fence helpers.
Place CommonMark's `0.31.2` spec JSON there as `commonmark-spec.json` and
the published GFM spec page as `gfm.html` to include those examples.
`--no-bench` skips timing. `--bench-only` checks the large documents and
reports seven parse times per side as median and range, excluding file I/O.
