# secrets

The computer's keychain, with the service, validation, limits, timeouts and errors of Rust's
`rune::credentials` store.

`secrets.Store` is the `service`: `read`, `write` and `delete` keep one credential per service,
and `read_account`, `write_account` and `delete_account` address one account under a service
without touching its siblings. Errors are `secrets.Error`: `Empty`, `Invalid`, `Unsupported`,
`Denied` and `Failed(str)`, with Rust's `to_string`. A `Credential`'s `Show` redacts its secret.
`Store.Memory` is the in-memory layer tests give, with `MemoryControl` for injecting one failure;
`Store.System` is the computer's store.

On Linux `Store.System` is `org.freedesktop.secrets` over `pkg/dbus`, using the `plain` session
(the one Rust's `secret_service/dbus.rs` opens) and the item attribute
`xdg:schema = dev.rune.Credential`. A round trip is 25 seconds and a prompt's answer 300 seconds,
as in Rust. Locked collections and items use the service's Unlock prompt, a missing default
collection is made through CreateCollection and its prompt, and an unavailable service or bus is
`Unsupported`; a service that doesn't answer is `Failed("the Secret Service didn't answer")`.
`secrets.linux.read_within` and the other `*_within` calls take the two timeouts as arguments for
tests; the public `Store` calls use Rust's constants.

On macOS `Store.System` calls `SecItemCopyMatching`, `SecItemAdd`, `SecItemUpdate` and
`SecItemDelete` through `mac/keychain_mac.m`, with the same service-wide and exact-account queries,
status mapping and duplicate-item message as Rust's `credentials/apple.rs`. The Objective-C
shim is adapted from Blood v0.0.25's `pkg/ui/desktop/darwin/keychain_darwin.m` and
`cred_darwin.blood` (`ui.desktop.CredentialHost`), extended to those Rust semantics. It has not
been built or run on a Mac in this worktree; that half is untested. The other systems link
`linux/keychain_stub.c`.

Tests run against a private `dbus-daemon` with a scratch `HOME` and XDG folders and the fake
service in `tools/fake_secret_service.py`; newer tests assert that `DBUS_SESSION_BUS_ADDRESS` is
set, and the tests never connect to the surrounding session bus. From `apps/blood`:

```sh
DBUS_SESSION_BUS_ADDRESS=unix:path=/private/bus tools/test.sh secrets
```
