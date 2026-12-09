# Typed selection prompts

Selection prompts let a caller request typed decisions or a network destination
and grant lifetime without changing the legacy confirmation API. See
[README.md](../../README.md#typed-selection-prompts) for usage.

## What it must do

- [x] Choice prompts default to the deny ID; arrows and number keys change the
  selection; Enter returns the chosen ID and Escape returns the deny ID.
- [x] Network pickers default to the first destination step and caller-selected
  lifetime. Keyboard navigation changes either row independently, without
  wrapping at the ends. Enter returns both IDs; Escape returns `Denied`.
- [ ] Show process and Pi session context, current destination label/value and
  lifetime; visibly identify the active row and retain the countdown.
- [x] Timeouts return `Timeout`, never a selected grant, even if Enter arrives
  after the deadline.
- [x] Both new kinds round-trip through MessagePack configuration. Invalid
  defaults and empty lifetime lists are rejected before display.
- [x] The new binary accepts legacy configuration bytes as well as both new
  kind tags; legacy configuration serialization does not change.
- [x] Legacy exit codes retain their meaning. Typed outcomes round-trip through
  the new subprocess encoding, and the old result decoder cannot read a typed
  selection as confirmation. Unknown IDs and malformed payloads fail closed.
- [x] Waiting for the child consumes the typed result once; subsequent polls and
  waits report the same result.
- [ ] Explicit cancellation and dropping a running selection process follow
  the existing [dialog lifecycle](dialog-process-lifecycle.md).

## How it works

- [Selection API and subprocess protocol](../../README.md#typed-selection-prompts)

## Implementation inventory

- `src/selection.rs` — caller-supplied types, validation and pure keyboard state.
- `src/ui.rs` — prompt rendering, countdown and keyboard event mapping.
- `src/selection_process.rs` — process transport and typed APIs.
- `src/lib.rs`, `src/bin/dialog.rs` — shared legacy/new config dispatch and process setup.

## Tests asserting this spec

- `src/selection.rs::tests::choice_keys_select_ids_and_escape_denies`
- `src/selection.rs::tests::picker_navigation_preserves_independent_rows_and_defaults`
- `src/selection.rs::tests::selection_configs_round_trip_through_msgpack`
- `src/selection.rs::tests::invalid_choice_and_picker_defaults_are_rejected`
- `src/ui.rs::tests::actual_keyboard_keys_map_to_selection_actions`
- `src/ui.rs::tests::selection_timeout_takes_precedence_over_enter`
- `src/lib.rs::tests::new_binary_dispatch_accepts_legacy_and_selection_kind_tags`
- `src/selection_process.rs::tests::selection_result_codes_round_trip`
- `src/selection_process.rs::tests::legacy_exit_codes_remain_unchanged`
- `src/selection_process.rs::tests::unmapped_or_malformed_selections_fail_closed`
- `src/selection_process.rs::tests::subprocess_wait_reads_piped_selection_and_caches_it`

## Known gaps (current cycle)

- [ ] Visual session-lock behavior is not exercised by display-free tests.

## Out of scope

- Computing destination scope values or interpreting grant lifetimes.
- Enforcing grants or changing callers.
