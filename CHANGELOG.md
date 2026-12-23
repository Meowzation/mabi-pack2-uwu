# Changelog

## Unreleased

- `pack` accepts a folder that contains `data/` directly, not only a wrapper folder around it; archive paths always begin with `data/`.
- `pack --backslash-paths` stores archive paths with Windows-style `\` separators.
- `extract` refuses packs whose file paths would land outside the output folder (`..`, absolute paths or drive letters) and writes nothing from them.
- Broken or hostile packs now fail with an error instead of crashing or allocating gigabytes: entry names, entry counts, offsets and decompressed sizes are bounds-checked.
- `pack` stores names with characters outside the Basic Multilingual Plane correctly.
- The CLI and GUI no longer print raw salts. They show a label such as `salt #9 (fp 91d5add0)`: its position in `salt_keys.json` and a short fingerprint for comparing packs.
- Removed real salts from the tests, README and `--help` example; they use placeholders now.
- `pack` skips `.DS_Store`, `._*`, `Thumbs.db` and `desktop.ini` and says how many it skipped.
- `pack` writes to `<name>.it.partial` and renames it when finished, so a failed pack never leaves a half-written file or destroys the previous one.
- Fixed a crash in the encryptor when a write of 1–3 bytes followed a partial 4-byte word, and in the decryptor for the matching read pattern.
- Replaced the stale encryption tests (4 of 6 failed) with 20 tests covering pack → list → extract round trips, path styles, salt discovery, unsafe paths, truncated and forged packs, and safe overwrites. They use a made-up salt.
- The CLI and GUI share one library crate instead of compiling the modules twice.
- Use the `/Volumes/T7` workspace for the local macOS pack helpers while keeping the official package input on Synology Drive.
