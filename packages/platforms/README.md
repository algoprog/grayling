# grayling platform packages

The `grayling` npm package finds its program in one of six packages, one for each system (`@algoprog/grayling-linux-x64`,
`…-linux-arm64`, `…-darwin-arm64`, `…-darwin-x64`, `…-win32-x64`, `…-win32-arm64`), which npm installs as optional dependencies
where `os`, `cpu` and `libc` fit. Where none fits (musl, `--no-optional`), `installProgram()` downloads the program from the
GitHub release, checked against `program.json`. They are in a scope because nobody else can make packages there (npm also refused
`grayling-win32-x64` when it was first staged without one).

Nothing here is published by hand. The release job builds the programs (a folder per Rust target, and the release archives), then:

```sh
node scripts/platform-packages.mjs --programs ./built --version 0.1.0
for p in dist/*; do (cd "$p" && npm publish --access public); done   # then packages/grayling
```

`publish.yml` publishes them at once when its token may (one that bypasses two-factor authentication); with any other token it stages
them (`npm stage publish`) for a maintainer to approve on npmjs.com (Staged Packages).

See the comment at the top of `scripts/platform-packages.mjs` for the layout it reads, what it writes, and why the main package's
`optionalDependencies` are added there and not kept in its `package.json`.
