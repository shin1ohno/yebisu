# P11 F19 A/B0 reproducers: removed

These two ignored tests held an input after the Herdr 2 worker had accepted it, opened
Settings, and required that it never reached the terminal. docs/input-core.md asks for the
opposite: what was typed for a terminal arrives there once, whatever opened since. The queue
epoch they armed (`Session::invalidate_input`) no longer cancels anything, so the tests and
their fixture (`core/publication_probe`) were removed with the change that sends input by
name.

What stays of F19 is that input never reaches another connection, boot or terminal
(`core/typed_tests.rs`, `input_target/tests.rs`).
