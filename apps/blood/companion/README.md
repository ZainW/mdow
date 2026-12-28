# companion

The panel where someone talks to an AI agent about the open document, less its views: the conversation, the four
agents, and the service that runs them. Ported from `apps/rune/src/companion/`.

| Namespace | From Rust | What it has |
|---|---|---|
| `companion` (`mod.blood`) | `mod.rs` | `Companion`, one window's side; `Job`, `Landed`; the sample transcript |
| `companion.service` | `service.rs` | `serve`: the server, a task for each window, turns and reviews |
| `companion.conversation`, `companion.types` | the same | Messages, tool rows, edits, models |
| `companion.events`, `companion.client`, `companion.process` | the same | OpenCode's events, its HTTP API, its server |
| `companion.logic`, `companion.agents` | the same | Instructions, permissions, folders; which agents there are |
| `companion.acp`, `companion.claude`, `companion.codex` | the same | The agents that talk over pipes |

## How the app drives it

A `Companion` starts nothing. It leaves `jobs`, and shows what's given to `land`.

1. Make each window's with `Companion.new(prefs)`.
2. For as long as the app runs, one task runs `companion.service.serve(orders, pages)`. Provide a `Teller`: its
   `tell(window, landed)` is called from that task and gets `landed` to the window's `land`.
3. Each turn of the loop, for each window: call `poll(now)` (true means draw), send every one of `jobs` to `orders` as
   `Order { window, job }`, have a screen reader say what's in `said`, and wake again at `due(now)`.
4. Handlers call `toggle`, `send`, `stop`, `review`, `new_chat`, `escape` and so on. `choose_agent`, `select_model`,
   `select_effort` and `set_default_model` also change settings: call them inside `g.prefs.update { mut p => … }`.

`pages` is the folder Notion's pages are saved in, where no agent may change anything. **While it's empty, nothing may be
changed anywhere.**

`now` is the window's clock in seconds. For a picture, `demo()` fills the panel; set `sample` first
(`Sample.from_env()` reads `MDOW_COMPANION_AGENT`, `MDOW_COMPANION_STATE` and `MDOW_COMPANION_PICKER`).

## What lasts, and what ends it

No job is short work for a worker: send them all to `orders`, in order. `serve` runs them, in tasks of its own:

| Lasts for | What | Ended by |
|---|---|---|
| The app | `serve`, with `companion.acp.serve` inside it | Closing `orders`. Then wait for its task |
| A window | An actor (`act`), which does the window's jobs one after another | `Job.Close` |
| A chat with OpenCode | Its event stream | `Close`, `NewChat`, another folder, or the server's end |
| A chat with Claude | Its own `claude` process | `Close` or `NewChat` |
| From the first chat with Cursor or Codex | One process each, for all their chats | The last window's `Close`, or the app's end |
| While a panel is in use | `opencode serve`, for all windows | The last window's `Close`, ten minutes with no panel open and no reply, or the app's end |

**`Companion.shutdown()` only leaves jobs in `jobs`**: a `Stop` when a reply is on its way, a `NewChat` and a `Close`. Take the jobs of a window that's closing before dropping it, as
`Desk.close` does. To quit, closing `orders` is enough. `serve` then ends every agent and the server, which has a
second to go. TERM, INT and HUP have to become an ordinary quit (`app/run.blood` watches for them): the server is in a
session of its own, so it outlives an app that is just killed. The next one to start a server stops it.

## Differences from Rust

- **Names.** `setup(waker)` is `serve` and `Teller`; `Cmd` is `Job` and `Shared`'s updates are `Landed`. Settings are passed in,
  as `prefs`, and what the window shows as `Context`. `attach_for_test` has no counterpart: use `conversation.add_tag`.
- The composer's text and the copied mark belong to the view (`app/companion_view.blood`), and the picker's query to
  `app/companion_picker.blood`.
- `poll` returns only whether to draw; Rust's also announced and asked for wake-ups (`said`, `due`).
- Conversation times are the window's clock in ms, not the time of day.
- The pid file and settings are in `mdow-blood` folders, so this app and the Rust one leave each other's servers alone.
- A signal ends the app by an ordinary quit with code 128 + its number. Rust stops the server in the signal handler and
  lets the signal kill it, which works even if the window hangs.
- `companion.client` only talks to `127.*` and `[::1]`, and refuses even the name `localhost`. Rust trusts the address
  OpenCode printed.
- Wording of connection and JSON errors is Blood's. A 204 with a `Content-Length` is refused by Blood's `http`.
- Rust sleeps until something happens. Here a running server is looked at 4 times a second, `companion.acp.serve` looks 10
  times a second with no agent and up to 500 with one.
- `process.output` drains all of a program's output and then keeps `limit` bytes; Rust stops reading at `limit`.
  A server that takes longer than 20 seconds reports `Failed` and then still reports `Exited` when it ends.
  `MDOW_COMPANION_DEMO` doesn't start the sample on its own: scenes and `Sample` do. `connect` doesn't check for a
  headless run itself; the app doesn't call it there. A failure to make a password reports one sentence rather than
  the OS entropy error.
- `select_model` checks the model list this window displays (the same options the shared runtime has); a caller
  passes `Context.name` for a Notion page; `shutdown` takes the saved agent from the last `follow_default`.
- Message and turn ids count from one per conversation or actor, where Rust has one counter for the process.
- Not on Windows: `process/windows.rs` and the Windows folders in `logic.rs` aren't ported.

## Tests

`tools/test.sh companion`, from `apps/blood`. Agents are shell scripts and servers are fakes on loopback, both written by the
test; nothing here starts a real agent.
