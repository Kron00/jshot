# Security

Please report security problems privately, through
[GitHub's private reporting form](https://github.com/Kron00/jshot/security/advisories/new),
not in a public issue. Only the latest release gets fixes.

What jshot does, for anyone checking:

- It needs one permission, Screen Recording. It captures only when you press the
  shortcut or choose Snip from the menu.
- Captures go to your clipboard. They are never written to disk or sent anywhere.
- Its only network traffic is the update check: a request to `api.github.com` for
  this repository's latest release and, if that is newer, its download. You can
  turn this off in Settings. If GitHub hides the repository because it is private,
  jshot asks the GitHub CLI (`gh`), when installed, for the same two things.
- An update is installed only if it carries the same code signature as the copy
  that is running.
