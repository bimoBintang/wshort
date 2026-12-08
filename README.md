# WShort

WShort makes Microsoft Word faster for people who prefer the keyboard. It adds
custom shortcuts, small automations, and safe plugins without relying on VBA or
manual ribbon hunting.

![WShort hero](docs/assets/wshort-hero.svg)

## What you can do

- Create shortcuts for formatting, navigation, and document actions.
- Combine keys into chords and sequences for complex workflows.
- Run trusted plugins that extend Word without changing your documents by hand.
- Keep settings in one place and move them between machines.
- Check your setup with `wshort doctor` when something does not work.

![WShort shortcut panel](docs/assets/wshort-panel.svg)

## Who it is for

- Students and researchers writing long documents.
- Editors and lawyers working with structured text.
- Anyone who wants repeatable Word actions without macros.

## Status

WShort is in active development. The core configuration and safety systems are
implemented and tested. The plugin runtime has local tests for lifecycle, host-op
draining, permissions, quotas, quarantine/recovery, and path-handle checks. Windows
verification for runtime termination and path jail is still pending. Word integration
and the desktop app are being built in milestones, so some features are not available yet.

## Getting started

For developers:

```bash
cargo test --workspace
cargo run -p wshort-app -- --doctor
```

For end users, installation packages will be published when the desktop app
milestone is complete.

## Learn more

- `STATUS.md` for the current implementation boundary.
- `CHANGELOG.md` for completed and unreleased project work.
- `docs/VERSIONING.md` for Git release-tag format and descriptions.
- `docs/ROADMAP.md` for milestones and planned features.
- `docs/SECURITY.md` for plugin and permission rules.
