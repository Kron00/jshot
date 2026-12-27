# Security

Please report security problems privately, through
[GitHub's private reporting form](https://github.com/Kron00/jshot/security/advisories/new),
not in a public issue. Only the latest release gets fixes.

What jshot does, for anyone checking:

- It needs one permission, Screen Recording. It captures only when you press the
  shortcut or choose Snip or Record Screen from the menu.
- The microphone is optional. It is on only during a recording, and only if the
  voice switch in Settings is on. In a pause it is off, not just muted. While a
  recording runs, the menu bar shows it, even if the jshot icon is hidden.
- Screenshots go to your clipboard. They are never written to disk or sent anywhere.
- Videos go to `Movies/jshot` and your clipboard, and are never sent anywhere. After
  7 days jshot moves them to the Trash. It touches no other file, and none that you
  renamed or moved. You can turn this off in Settings.
- Its only network traffic is the update check: a request to `api.github.com` for
  this repository's latest release and, if that is newer, its download. You can
  turn this off in Settings.
- An update is installed only if it carries the same code signature as the copy
  that is running.
