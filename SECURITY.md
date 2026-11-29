# Security

Grayling reads what people type in order to suggest the next word, so it takes security reports seriously.

## Report a vulnerability

Use GitHub's private vulnerability reporting: [Report a vulnerability](https://github.com/algoprog/grayling/security/advisories/new)
(on the repository, **Security → Report a vulnerability**). Say what you found, the version (`grayling version`, or About in the app),
and the smallest steps that make it happen. Please keep it to yourself until there is a fix and we have agreed on a date.

If you cannot use that form, open an issue that says only that you have a report and how to reach you, or write through
[algoprog.com](https://algoprog.com). One person looks after Grayling, so a reply can take a few days.

## In scope

- Another user of the computer, a web page or a program without your rights reading what you typed, or what Grayling keeps.
- Text from a password field, a terminal, a program you left out or a private window being kept.
- Anything that leaves the computer other than the downloads PRIVACY.md lists.
- The local socket, the HTTP API (`grayling http`), the downloads and what they unpack, the updater.

## Not in scope

- A program that already runs with your rights: it can read your screen and your files without Grayling.
- Bugs in llama.cpp, PyTorch or the operating system: please report them to their makers.
