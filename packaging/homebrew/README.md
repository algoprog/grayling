# Homebrew

`grayling.rb.in` is the cask as a template. `tools/release/fill-templates.mjs` fills the version and the checksums of the two `.dmg` files; the
publish workflow commits the result to the tap, `algoprog/homebrew-grayling` (`Casks/grayling.rb`), when the secret `HOMEBREW_TAP_KEY` (the
private half of a deploy key that may write to that repository, and to nothing else) exists.
