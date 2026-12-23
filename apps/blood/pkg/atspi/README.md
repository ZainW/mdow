# atspi

What a screen reader on Linux asks of an app, over D-Bus.

The app hands over a `Tree` for each window, as often as it changes. `Server` checks it, answers
calls from the newest one, and tells what's different as AT-SPI's events. What a reader wants done
(a press, the focus, a caret) comes back as an `Ask`.

Nothing here waits, knows of a socket or of a window: messages go in and come out, so each question
can be tried in a test. `app/speak.blood` has the connection.

| file | |
| --- | --- |
| `numbers.blood` | AT-SPI's roles, states and interfaces |
| `tree.blood` | a window's objects, checked and counted |
| `passage.blood` | an object's text in letters, words, lines and places |
| `server.blood` | the answers |
| `collection.blood` | "the next heading", asked for as a rule |
| `events.blood` | what changed between two trees |

Left out, as in Rune: sentences, editing by pieces (`InsertText` and its like), a document's pages
and language, selecting everything, and `Introspectable`, which libatspi never asks for.
