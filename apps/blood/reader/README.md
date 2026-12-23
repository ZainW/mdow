# reader

Mdow's document view: Rust's `reader/`, `LoadedDoc`, and the walk over pictures from `zoom.rs`. It doesn't know the
app: it draws from a `reader.Page` and answers with a `reader.Msg`.

## Drawing a document

In the pane's box, `width` by `height` points:

```blood
let page = reader.Page {
    pane: pane.id, width, height, prefs: s.prefs, style: s.read_style()
    list: pane.list, selection: s.selection, media: s.media, tips: s.tips
    matches, current        // find's, when its bar is open on this pane
    copied, zoomed          // the block just copied, the picture open large
}
v.scope("reader", |move m: reader.Msg| -> mdow.Msg { .Reader(id, move m) }) { mut v => reader.document(doc, page, p, mut v) }
```

`document` works out the column itself. A document that can't be read is `reader.error(kind, path, home, page, p, mut v)`,
and a Notion page that isn't saved here is `reader.unread(title, why, page, p, mut v)`.

The app keeps a `kit.Rows` for each pane and one `kit.Selection` for the window. After each frame it calls
`list.after_draw(mut w)` and draws again while that is true. For the rows near `list.visible()`, `reader.wanted(block, st, mut out)`
lists what to ask `media` for. A picture or formula that arrives changes its row by itself.

## Answering it

`app/pages.blood` does this:

| `reader.Msg` | What it asks for |
|---|---|
| `Link(to)` | follow a link, as the document writes it |
| `CopyCode(id, code)` | copy `code`, and set `copied` to `id` for a moment |
| `Details(id)` | flip `id` in `doc.toggled` and give `doc.version` a new number |
| `Picture(row, index)` | open the picture large |
| `Tip(act)` | `tips.apply(act)`: a linked picture's target. A text link's comes with `Rows(.Under { .. })`, and `app/pages.blood` makes its tip |
| `Menu(code, at)` | the menu at `at`; `code` is the block under it |
| `TryAgain`, `ConnectNotion`, `OpenInNotion` | the buttons of `error` and `unread` |
| `Rows(act)` | `pane.list.apply(act)` |
| `Selection(act)` | `selection.apply(pane, act)` |

`doc.version` must change with anything that changes the rows, or the list keeps its old names.

## What a screen reader is told

A part says what it is at the start of its description, as `kit`'s controls do: "document", "heading, level 2", "list",
"listitem", "table", "row", "cell", "blockquote", "note", "img", "link", and "text" for plain words, whose name is the words.
A caller names what the next text is with `pen.say(..)`. Tab stops at the links in a text (`Pen.linked`); the pointer goes
through them to the page.

## Long tables

The list keeps a table's columns and the top of each of its lines (`kit.Grid`), so that once a table has been drawn only its
lines near the view are. That holds unless a cell has a formula or a picture, which may still change width: such a table is
set whole each time.

## The rest

- `LoadedDoc.load`, `.keeping(old)`, `.title()`, `modified(path)`
- `find(mut doc, query)`, `details_around(block, text)`, `row_texts`, `kept_rows`
- `scroll_key`, `rows_key`, `row_key`: the names scripts and focus use
- `Zoomed`, `every_picture`, `image`, `label`, `edge`: for the picture preview
- `Wanted.key(palette)`: where `media` keeps it

## Names that differ from Rust's

| Rust | Here |
|---|---|
| `document(s, pane, doc, width, p)` | `document(doc, page, p, mut v)` |
| `error`, `unread` with a pane id | the same `Page` |
| `s.open_link(..)` and other calls in closures | a `reader.Msg` |
| `Ctx.texts`, `skip_text` | `kit.Pen`, which counts the texts |
| `Ctx.pictures` | `n`, passed down |
| `Flat.spans` in colours | in looks (`reader.inline.Ink`), coloured as they're drawn |
| `c.alpha(a)` | `p.wash(c, a)` |
| `prepare_find` | none: the first search reads the texts |
| `virtual_document_copy` | `document` gives the list the whole text |

## Checking it

`tools/test.sh reader` runs the tests. `reader.gallery` draws a document to a PNG with no app, and
`python3 -I reader/tools/parity.py GALLERY` scores it against Rust's pictures; both say how at their top.
