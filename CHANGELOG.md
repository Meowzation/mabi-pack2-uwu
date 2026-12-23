# Changelog

## Unreleased

- `pack` accepts a folder that contains `data/` directly, not only a wrapper folder around it; archive paths always begin with `data/`.
- `pack --backslash-paths` stores archive paths with Windows-style `\` separators.
- `extract` refuses packs whose file paths would land outside the output folder (`..`, absolute paths or drive letters) and writes nothing from them.
- Broken or hostile packs now fail with an error instead of crashing or allocating gigabytes: entry names, entry counts, offsets and decompressed sizes are bounds-checked.
- `pack` stores names with characters outside the Basic Multilingual Plane correctly.
- The CLI and GUI no longer print raw salts. They show a label such as `salt #9 (fp 91d5add0)`: its position in `salt_keys.json` and a short fingerprint for comparing packs.
- Removed real salts from the tests, README and `--help` example; they use placeholders now.
- Use the `/Volumes/T7` workspace for the local macOS pack helpers while keeping the official package input on Synology Drive.
