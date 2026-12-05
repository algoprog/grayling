# grayling

Word suggestions as you type, in about 200 languages, on your own computer: the rest of the word being typed, the next one, and the right
word for one typed wrong. This crate is the engine of [Grayling](https://github.com/algoprog/grayling); the apps, the
[npm package](https://www.npmjs.com/package/grayling) and the `grayling` program are built on it.

It is a library with no network and no threads of its own choosing: you give it a folder with the models and a text, and it answers.

```rust,no_run
use std::path::Path;
use grayling::{Engine, LoadOptions, Request};

fn main() -> grayling::Result<()> {
    let mut engine = Engine::new();
    // The small model's folder: https://huggingface.co/algoprog/grayling-49m (about 314 MB; 195 MB without `replay/`).
    engine.load(Path::new("grayling-49m"), None, None, &LoadOptions::default(), None, None)?;

    let request = Request { text: "Please let me know if you have any ques".into(), precision: Some(0.3), ..Request::default() };
    let answer = engine.suggest(&request, None)?;
    println!("{}{}  (sure: {:.2}, needed: {:.2}, show: {})", answer.word, answer.next, answer.conf, answer.theta, answer.show);

    // A word typed wrong.
    let request = Request { text: "I will definately ".into(), fix: true, ..Request::default() };
    if let Some(fix) = engine.suggest(&request, None)?.fix {
        println!("{} -> {}", fix.typed, fix.word);
    }
    Ok(())
}
```

- **Languages.** The model works out which one it is.
- **How sure.** `precision` is the share of shown suggestions meant to be right (0.2 shows more, 0.5 fewer and surer ones); `show` says
  whether this one is sure enough. `word` and `conf` are there either way.
- **A larger model beside it.** Give `load` a [`LargeModel`](https://docs.rs/grayling/latest/grayling/llm/trait.LargeModel.html), such as
  `LlamaClient` (llama.cpp's `llama-server` with Qwen3.5-0.8B-Base), and the two are mixed word piece by word piece.
- **A personal model**, trained on someone's own writing, loads beside the published one and answers in the languages they write in.
- **Inside a text.** `after` is what stands after the cursor; the word is chosen to fit before it.
- **Whole sentences (a preview).** With a `llama-server` that has the sentence-correction adapter in it (`--lora … --lora-init-without-apply`),
  `LlamaClient::with_adapter(true)` and an `Engine::set_corrector(Corrector::new(GateFile::parse(gate_json)?, Words::from_bytes(vocab)?))`,
  `engine.correct(&CorrectRequest { text, mode: Mode::Fix, .. }, None)` gives the sentence fixed, each change kept only when the model is
  sure of it (`Mode::Improve`: a rewrite). Its `edits` are in characters of the sentence asked about. See
  [suggestions.md](https://github.com/algoprog/grayling/blob/main/docs/suggestions.md#whole-sentences-a-preview).
- **Features.** `native` (default): files mapped into memory, threads, the `llama-server` client. `wasm`: one thread, files handed in as
  bytes (`Engine::load_bytes`).

Speed: about 4 ms for a token and 30 ms for a suggestion with the small model alone, on one or two threads of an ordinary processor.
Memory: about 150 MB of its own, and 190 MB of the file that the system can take back.

How it works: [suggestions.md](https://github.com/algoprog/grayling/blob/main/docs/suggestions.md). Results:
[results.md](https://github.com/algoprog/grayling/blob/main/docs/results.md).

Licence: AGPL-3.0-only. The small model is AGPL-3.0-only too; its tokenizer is Apache-2.0.
