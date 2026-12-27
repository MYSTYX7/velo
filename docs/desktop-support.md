# Desktop troubleshooting

## Missing or delayed messages

Compare a new, uniquely named test message with the phone. Check whether one chat or every chat is affected, and whether only old history is missing. Clear search and filters and check Archived. Check the linked device on your phone. After a network change, wait for the connection to recover and check the recipient before retrying an uncertain send. Avoid deleting the database or repeatedly relinking. For [#38](https://github.com/Ruchin-Audichya/velo/issues/38), report the OS, app version, approximate delay and which direction failed. Omit names and chat contents.

## Installation and upgrades

Use the [installation instructions](../README.md#install). Keep the window and daemon from the same package. Quit Velo from the tray before switching portable builds. Verify the downloaded file against its release checksum. If a digest differs, stop and report the filename and version.

- **Windows** — Run Setup as the intended user. A missing runtime dialog should be reported with the exact DLL name and executable. Do not download individual DLLs from third-party sites.
- **macOS** — Use Apple Silicon. Builds are signed ad hoc. If local policy requires notarization, ask your administrator or wait for a notarized build.
- **Linux** — Choose a package matching your distribution and architecture. For the portable archive, keep the daemon alongside the window. Check desktop portal permissions when file selection fails.

## Media, invites and calls

Grant only the microphone and camera permissions you intend to use. Check the chosen devices in Settings → Audio & video. If a call fails, record the direction, device type, app version and whether sound or video worked on the second attempt. HD is a request and the receiver may see a lower resolution.

An invite preview asks for confirmation. If a join times out, check membership on the phone and reopen the link before trying again. Never post invite links in bug reports. If an OS routes a link elsewhere, check the default handler for the WhatsApp scheme.

For build instructions see [Building](building.md). For sensitive reports see [Security](../SECURITY.md).
