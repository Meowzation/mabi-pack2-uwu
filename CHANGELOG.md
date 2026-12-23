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
- Replaced the stale encryption tests (4 of 6 failed) with 28 tests covering pack → list → extract round trips, path styles, salt discovery, unsafe paths, truncated and forged packs, safe overwrites, official-pack matching, `verify` and `overrides`. They use a made-up salt.
- The CLI and GUI share one library crate instead of compiling the modules twice.
- New `pack --match-official <package folder>`: finds the official `data_*.it` packs holding the mod's files and copies their exact letter case and salt (the most common one when they differ). Separators still follow `--backslash-paths`.
- New `pack --salt-from <pack>`: uses an existing pack's salt and, unless `--backslash-paths` is given, its separators.
- New `verify` command: checks a finished pack's name, paths, readability and byte-for-byte match with its build folder, and exits with code 1 if any fail. With `--official` it reports how the salt and separators compare with the official packs being replaced and warns if no current official pack uses the pack's salt.
- New `overrides` command: for each custom pack in a package folder, shows which official files it replaces, how its salt and separators compare with those packs, a warning if no official pack uses its salt, and other custom packs that contain the same files (`--details` lists every file).
- New `extract --official-only`: reads only the official `data_*.it` packs.
- `list` and `extract` now process folders in file-name order, the inferred load order, so later packs overwrite earlier ones when extracting.
- `pack` prints the file count, salt label and separator style when it finishes.
- Salt discovery reads each pack's header once instead of reopening the file for every salt, which is faster on network shares.
- Use the `/Volumes/T7` workspace for the local macOS pack helpers while keeping the official package input on Synology Drive.
