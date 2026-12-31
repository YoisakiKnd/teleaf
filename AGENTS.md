# Teleaf release requirements

For every stable Teleaf release, push the fixes to `YoisakiKnd/teleaf` and
update the verified manifests in `YoisakiKnd/scoop-bucket`:
`bucket/teleaf.json` (native desktop `teleaf`) and `bucket/teleaf-tui.json`
(terminal TUI `teleaf-tui`, split out starting with `v0.5.0` on 2026-12-31).
The bucket was renamed from `YoisakiKnd/scoop-teleaf`; the old URL redirects.

Since 2026-10-10, Homebrew distribution uses `YoisakiKnd/homebrew-tap` (tap
name `YoisakiKnd/tap`). Starting with `v0.5.0` on 2026-12-31, sync and verify
both `teleaf` (`Formula/teleaf.rb` and `Casks/teleaf.rb` for native desktop)
and `teleaf-tui` (`Formula/teleaf-tui.rb` for terminal TUI) against the actual
macOS/Linux release assets. The main repository only publishes `teleaf.rb`,
`teleaf-cask.rb` and `teleaf-tui.rb` as Release assets; do not recreate live
`Formula/` files here. Keep `tap_migrations.json` so existing users of the old
tap can migrate. Record Homebrew synchronization alongside the main release and
Scoop results.

On 2026-10-04 the user explicitly replaced the previous two-bucket policy:
do not create or update release PRs in `Mythos-404/eimer` unless separately
requested. Existing eimer PRs are left unchanged.

Verify the release assets and use the actual version, Windows release URLs,
SHA-256 and manifest metadata in the Scoop bucket (`teleaf.json` and
`teleaf-tui.json`). Record the main release and Scoop synchronization results
in the release report.

The project uses MIT, selected by the user. Set Scoop and Homebrew license
metadata to `MIT`. Preserve the separate licenses of bundled third-party
runtimes.
