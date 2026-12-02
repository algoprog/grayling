# Code signing policy

What Grayling's downloads are signed with, and who decides that they are.

| | |
|---|---|
| macOS (`.dmg`, the app, the `grayling` program) | a Developer ID certificate; hardened runtime; notarized by Apple |
| Windows, Microsoft Store | the Store's own signature |
| Windows, the setup programs on GitHub | not signed yet. Signing through the [SignPath Foundation](https://signpath.org/) is being applied for: free code signing provided by [SignPath.io](https://about.signpath.io/), certificate by [SignPath Foundation](https://signpath.org/) |
| Linux packages, npm, PyPI, crates.io | build attestations and checksums (below) |
| The app's own updates | a minisign key: the app installs nothing that is not signed with it |

Every file of a release is built by [the release workflow](../.github/workflows/release.yml) on GitHub's computers, from the source at the
release's tag, and carries a build attestation:

```sh
gh attestation verify Grayling-windows-x64-setup.exe --repo algoprog/grayling
```

The release's `SHA256SUMS` has the checksum of each file. Nothing is packed or obfuscated.

## Who

- Committers and reviewers: [algoprog](https://github.com/algoprog). A change from anyone else comes in as a pull request that a committer
  has read.
- Approvers, who allow a release to be signed: [algoprog](https://github.com/algoprog).

## Privacy

[PRIVACY.md](../PRIVACY.md) says what the program reads, what it keeps and what it connects to. Nothing that is typed leaves the computer;
the program connects to other computers only to fetch its models and the parts it needs to learn (once), and to look for a newer version of
itself (a few times a day, and it installs a new version while you are not typing; a switch turns that off).

A file that looks tampered with, or a false alarm of a virus scanner: [SECURITY.md](../SECURITY.md) says how to report it.
