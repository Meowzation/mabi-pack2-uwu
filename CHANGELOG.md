# Changelog

## Unreleased

- `pack` accepts a folder that contains `data/` directly, not only a wrapper folder around it; archive paths always begin with `data/`.
- `pack --backslash-paths` stores archive paths with Windows-style `\` separators.
- Use the `/Volumes/T7` workspace for the local macOS pack helpers while keeping the official package input on Synology Drive.
