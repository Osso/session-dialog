# Dialog process lifecycle

`DialogProcess` supervises the `session-dialog` child without turning handle loss into termination of a Wayland session-lock owner. Operational usage is documented in [README.md](../../README.md#cancellable-child-processes).

## What it must do

- [x] Dropping a running `DialogProcess` leaves the child alive to finish its own timeout and reaps it after exit.
- [x] Explicit cancellation kills and reaps the child and returns `DialogResult::Cancelled`.
- [ ] Callers recover an abandoned compositor lock after explicitly killing a lock-owning dialog.

## How it works

- [Cancellable child processes](../../README.md#cancellable-child-processes)

## Implementation inventory

- `src/lib.rs` — owns the child handle, background reaping, polling, waiting, and explicit cancellation.

## Tests asserting this spec

- `src/lib.rs::tests::dropping_dialog_process_preserves_and_reaps_child`
- `src/lib.rs::tests::dialog_process_cancellation_kills_and_reaps_child`

## Known gaps (current cycle)

- [ ] Authd must implement hard-timeout recovery before using explicit cancellation on a lock-owning dialog.

## Out of scope

- Session-lock takeover policy belongs to authd, which knows the target Wayland session and request lifecycle.
