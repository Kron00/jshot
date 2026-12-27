# Security

Report security issues privately through [GitHub's private advisory form](https://github.com/Kron00/jshot/security/advisories/new) instead of opening a public issue. Only the latest release receives fixes.

## Permissions and data

- Screen Recording is the only required permission. jshot captures the screen only when you trigger a screenshot or start a recording.
- Microphone access is optional. jshot opens the mic only while a recording is running and **Record microphone** is on in Settings. Pausing closes the mic completely. While a recording runs, the menu bar always shows a live timer, even if you hid the jshot icon.
- Screenshots go straight to your clipboard. jshot never writes them to disk or sends them over the network.
- jshot saves recordings to `Movies/jshot` and copies them to your clipboard. They never leave your Mac. After 7 days, jshot moves its own recordings to the Trash. It ignores other files and any recording you renamed or moved. You can turn this off in Settings.
- Update checks are the only network traffic. jshot queries `api.github.com` for this repository's latest release and downloads it if a newer version exists. You can turn auto-updates off in Settings.
- jshot installs an update only when the downloaded app matches the running copy's code signature.
