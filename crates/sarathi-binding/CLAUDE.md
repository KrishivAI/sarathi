# sarathi-binding (S6, shared by the language bindings)
No PyO3 and no napi here: this crate is tested with plain `cargo nextest`. `sarathi-py` (and later `sarathi-node`)
only convert values. Design: `docs/design/python-bindings.md`.
- `turn.rs`: one turn's queue between the driver's task and a reader (blocking wait and async wait), its end and its
  interrupt flag. Every turn ends: a dropped `Running` ends it with an error.
- `session.rs`: `Session`, the actor that owns the `Driver`. An interrupt is only sent under the turn's lock while the
  turn has no end, so it can never reach the next turn. `run_turn` drops interrupts sent before it starts, so the
  actor sends a flagged one again at `turn_started`. A resumed session whose last turn is open refuses `run` until
  `finish`; an abandoned `finish` still runs, so its interrupt closes the turn in the log. A tool call that panics is
  an error result.
- `approve.rs`: `Approver`, who decides a tool call that needs approval, and the task that asks it. A question that is
  dropped, or whose approver panics, is a denial.
- `models.rs`: `Model` (settings) and `Caller` (the enum over the callers; forward every `ModelCaller` method).
- `rules.rs`: tool names, modes, the length an error is cut to, and a turn read only for its reply (`ask`).
- `event.rs`: the wire form, `{"type": name, ...}`. `schema.rs`: tool parameters to JSON Schema, and the argument check.
