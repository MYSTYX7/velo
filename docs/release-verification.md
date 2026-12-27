# Desktop release verification

The manual `Release` workflow builds generic archives and a web bundle. It does
not assemble the desktop installers. It requires an existing version tag and
refuses to replace a release. For a desktop release use the dedicated package
runs below. Keep the verified artifacts together outside the checkout.

1. Resolve the candidate to a full commit. Require the same commit for CI, Windows package, Linux packages and macOS package. For manual package runs set both the workflow ref and the source ref to the reviewed candidate. Supply the version without a leading v. Never use the historical Windows payload reuse option for a new release.
2. Check the actual job results, including web tests. Verify the executable versions, archive contents and SHA-256 of every file against each workflow's manifest. Inspect signing separately. Keep the original Linux and macOS checksum lists. The updater expects SHA256SUMS.txt for Windows and SHA256SUMS-linux.txt for Linux.
3. Test a fresh Windows VM without the VC++ runtime, an upgrade with a disposable profile, startup preferences, silent removal and relaunch. A hosted runner can test quiet registration and marker retention, but comes with developer runtimes. On Linux verify install, desktop launch and removal. On macOS verify architecture, signature, launch policy and URL delivery.
4. With consenting testers check message delivery, retry after a lost connection, image captions and quality, forwarding destinations, archive sync, group and channel membership, microphone and camera permissions, call cancellation and received video resolution. Record failures and retest fixes before tagging. Never attach session files or private chat screenshots.
5. Tag the exact verified commit. Attach the complete set to the stable release and verify public downloads and checksums. Only then switch README links, update distribution manifests and verify package manager installation. Keep user data and release artifacts out of Git.
