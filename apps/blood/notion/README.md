# Notion reader

Each `mdow.Shared` owns one `g.notion = notion.Notion.new(headless)`. On a normal
launch call `start(prefs.experimental_notion)` once. Each turn, `tick(now, unix)`
sets monotonic seconds and Unix seconds; `follow(on)` tracks the preference.
Turning the feature off keeps saved pages. `disconnect()` removes them and
`sync_recents` drops their paths from preferences. Headless demos use temporary
storage and skip startup and CLI discovery.

Drain `jobs` in order. For each job a worker calls `notion.run(move job, mut out)`
and sends each `notion.Landed` back to the owner. Call `land(move reply)` there,
then drain any follow-up jobs. The owner checks the connection epoch before
writing files. A late search can teach the library a title without replacing a
newer answer. A page's text arrives before its pictures, in batches of six.
Watch `revision()` for changes. Call `cancel()` on shutdown to stop login polling.
Quitting drops answers that haven't landed: the saved page stays as it was, and
pictures still missing are fetched the next time the page is read. Nothing is ever
written to Notion, and a saved copy changed by hand is replaced on the next read.

Rust's free functions are methods on `Notion`, except `notion.page_url(id)` and
`notion.Link.parse(url)`. `account()` and `status()` describe the connection;
`connect(token)` and `connect_ntn()` start it. Use `list()` and `titles()` for
local search. Only call `search(query)` for an explicit Notion search, then
read `found(query)`. `read(id, force)` refreshes `page_path(id)`; `page_id(path)`
reverses it. `Reading.Failed` carries the display string. `library()` lends the
library; `titles()` returns a snapshot. `markdown.Context.title_of` borrows a
library in place of a Rust closure.

On Linux the root is `$XDG_DATA_HOME/mdow-blood/notion` (default
`~/.local/share/mdow-blood/notion`), mode `0700`. A pasted token is kept in the
system keychain (`pkg/secrets`) under `com.zain.mdow-blood.notion`, with the
workspace name as its account, and never in a file. At start an old `token` file
is moved into the keychain and deleted once it reads back; if it can't be kept
there, it is used for this run and deleted too, and Settings says so. The `ntn`
path keeps no token. `api.Transport.Live` gives `/usr/bin/curl`
the authenticated request on stdin; pictures use `http.Client` without credentials.
`ntn.Program.Live` runs the CLI. Tests use isolated files, fake services and a
loopback server for curl. From `apps/blood` run `tools/test.sh notion` and
`tools/test.sh app/notion_tests.blood`.
