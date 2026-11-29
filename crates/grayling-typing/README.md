# grayling-typing

One text box's word suggestions, the rules of [Grayling](https://github.com/algoprog/grayling)'s desktop app: when to ask the engine, what
shows (the rest of the word and the next one in grey, a word inside a text, the marks of words typed wrong with their chip), and what
Tab, → and Esc do while something shows. A port of Hydor's `suggest/logic.ts` and `suggest/suggester.ts`.

No threads, no I/O and no clock: a `Suggester` is told what happened (the box changed, a key was pressed, an answer came, a time it asked
for came) and says what to do (`Effect`s: draw, ask, cancel, insert, replace, count, judge, keep, wake me at…). The program that owns it
does the waiting, the reading of the box and the sending. The module docs of `controller` say how, and in what order.

```rust
use grayling_typing::{Effect, Field, Gate, Key, Place, Suggester};

let mut s = Suggester::new(Place::Other, "my-box");
s.set_gate(Gate::ON);
let effects = s.sync(0, Some(Field::new("Hello w", "")));
// → [Show(..), WakeAt(30)]; at 30 ms: s.tick(30, field) → [Ask { request_id, request }];
// when the engine answers: s.answered(now, request_id, Some(answer), field) → [Show(grey word)];
// when Tab was pressed meanwhile: s.key(now, Key::Tab, field) → (true, [.., Insert("orld")]), then s.applied(now, field).
```

Offsets are bytes into UTF-8 (the TypeScript's are UTF-16 units). `tests/differential.rs` replays random scenarios that the TypeScript
`Suggester` ran (`tests/golden/gen_traces.ts` makes them) and demands the same, event for event.
